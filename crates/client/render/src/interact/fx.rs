//! Buy mode's feedback in the world: what plays
//! when, the rings' spread, the pops' spring and the particles' simulation are `client_scene::build_fx`'s
//! (and its tests); here they are drawn: the rings flat over the footprint, the sparkles and
//! dust as camera-facing quads turned by their angle, all in the `veil` list (sparkles added, the rest blended over),
//! the shapes the shader's (`unlit.wgsl`). A pop scales the placed thing's
//! instances (`Lot::set_matrix`, the caller's). Idle, nothing runs.

use super::marker::Axes;
use super::mesh::{Mesh, hex, rgba, shape};
use client_base::render_types::{BuildEffect, BuildEffectKind};
use client_scene::build_fx::{
    BuildEffectsCore, BuildEffectsHost, DUST, PARTICLE, ParticleKind, ParticleSim, PopInstance,
    RING_COLORS, RingState, SPARKLES, animation_ratio,
};
use client_scene::world_fx::{WorldEmitter, WorldFx};

/// A placed thing popping: its matrix (column-major) and its instances in the lot.
pub struct PopTarget {
    pub matrix: [f32; 16],
    pub instances: Vec<u32>,
}

impl PopInstance for PopTarget {
    fn matrices(&mut self) -> &mut [f32] {
        &mut self.matrix
    }
    fn index(&self) -> usize {
        0
    }
}

/// The particles, and the pops written this frame (for the lot).
pub struct Host {
    sparkles: ParticleSim,
    dust: ParticleSim,
    pub written: Vec<(Vec<u32>, [f32; 16])>,
}

impl BuildEffectsHost<PopTarget> for Host {
    fn place_ring(&mut self, _: usize, _: &mut RingState) {}
    fn draw_ring(&mut self, _: usize, _: &mut RingState) {}
    fn emit(&mut self, kind: ParticleKind, fx: &BuildEffect, count: usize, y0: f64, y1: f64) {
        let sim = if kind == ParticleKind::Sparkle {
            &mut self.sparkles
        } else {
            &mut self.dust
        };
        sim.emit(fx, count, y0, y1);
    }
    fn pop_written(&mut self, t: &mut PopTarget) {
        self.written.push((t.instances.clone(), t.matrix));
    }
}

pub struct Effects {
    pub core: BuildEffectsCore<PopTarget, Host>,
    pub world: WorldFx,
    pub emitters: Vec<WorldEmitter>,
    pub world_night: f64,
    pub world_rain: f64,
    pub world_focus: Option<[f64; 3]>,
    /// The particles' random numbers.
    seed: u64,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects {
            core: BuildEffectsCore::new(Host {
                sparkles: ParticleSim::new(SPARKLES),
                dust: ParticleSim::new(DUST),
                written: Vec::new(),
            }),
            world: WorldFx::default(),
            emitters: Vec::new(),
            world_night: 0.0,
            world_rain: 0.0,
            world_focus: None,
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

fn ring_rgb(kind: BuildEffectKind) -> [f64; 3] {
    hex(RING_COLORS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("#FFFFFF", |(_, c)| c))
}

impl Effects {
    /// Whether anything plays (a ring spreading, a pop, build or world particles in the air).
    pub fn playing(&self) -> bool {
        let h = &self.core.host;
        self.core.busy()
            || h.sparkles.alive()
            || h.dust.alive()
            || self.world.alive()
            || (!self.core.reduced_motion
                && (!self.emitters.is_empty()
                    || self.world_focus.is_some()
                    || self.world_rain > 0.05))
    }

    /// Each frame (`dt_ms`): the rings and pops, the particles a step on.
    pub fn frame(&mut self, dt_ms: f64) {
        if !self.playing() {
            return;
        }
        self.core.update(dt_ms);
        let ratio = animation_ratio(dt_ms);
        let mut s = self.seed;
        let mut rng = move || {
            // (xorshift64*: any uniform numbers do.)
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            (s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        };
        let h = &mut self.core.host;
        h.sparkles.step(ratio, &mut rng);
        h.dust.step(ratio, &mut rng);
        self.world.step(
            dt_ms,
            &self.emitters,
            self.world_night,
            self.world_rain,
            self.world_focus,
            self.core.reduced_motion,
            &mut rng,
        );
        self.seed = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    }

    /// The rings shown, then the sparkles, then the dust, into `out`; `axes`: the camera's (the particles face it).
    pub fn write(&self, out: &mut Mesh, axes: &Axes) {
        for r in self.core.rings.iter().filter(|r| r.on) {
            let h = r.scale / 2.0;
            out.ground(
                [r.x - h, r.z - h, r.x + h, r.z + h],
                r.y,
                [1.0, 1.0],
                rgba(ring_rgb(r.kind), r.alpha),
                shape::RING,
            );
        }
        let h = &self.core.host;
        for (sim, slot) in [
            (&h.sparkles, shape::SPARKLE | shape::ADD),
            (&h.dust, shape::PUFF),
            (&self.world.steam, shape::PUFF),
            (&self.world.smoke, shape::PUFF),
            (&self.world.splash, shape::PUFF),
            (&self.world.embers, shape::GLOW | shape::ADD),
            (&self.world.fireflies, shape::GLOW | shape::ADD),
            (&self.world.pollen, shape::GLOW | shape::ADD),
        ] {
            let d = &sim.data;
            let [right, up, _] = axes;
            for p in 0..sim.count {
                let o = p * PARTICLE.stride;
                let at = [0, 1, 2].map(|k| f64::from(d[o + PARTICLE.x + k]));
                let size = f64::from(d[o + PARTICLE.size]);
                let c = [0, 1, 2, 3].map(|k| f64::from(d[o + PARTICLE.color + k]));
                let (ca, sa) = (
                    f64::from(d[o + PARTICLE.angle]).cos(),
                    f64::from(d[o + PARTICLE.angle]).sin(),
                );
                let corner = |u: f64, v: f64| {
                    let (cx, cy) = ((u - 0.5) * size, (v - 0.5) * size);
                    let (x, y) = (cx * ca - cy * sa, cx * sa + cy * ca);
                    std::array::from_fn(|k| at[k] + right[k] * x + up[k] * y)
                };
                out.quad(
                    [
                        corner(0.0, 0.0),
                        corner(1.0, 0.0),
                        corner(1.0, 1.0),
                        corner(0.0, 1.0),
                    ],
                    rgba([c[0], c[1], c[2]], c[3]),
                    slot,
                );
            }
        }
        let rain = &self.world.rain;
        if rain.count > 0 {
            let d = &rain.data;
            let [right, up, _] = axes;
            for p in 0..rain.count {
                let o = p * PARTICLE.stride;
                let at = [0, 1, 2].map(|k| f64::from(d[o + PARTICLE.x + k]));
                let size = f64::from(d[o + PARTICLE.size]);
                let c = [0, 1, 2, 3].map(|k| f64::from(d[o + PARTICLE.color + k]));
                let (w, h) = (size * 0.16, size * 2.8);
                let corner = |u: f64, v: f64| {
                    let (cx, cy) = ((u - 0.5) * w + (v - 0.5) * h * 0.12, (v - 0.5) * h);
                    std::array::from_fn(|k| at[k] + right[k] * cx + up[k] * cy)
                };
                out.quad(
                    [
                        corner(0.0, 0.0),
                        corner(1.0, 0.0),
                        corner(1.0, 1.0),
                        corner(0.0, 1.0),
                    ],
                    rgba([c[0], c[1], c[2]], c[3]),
                    shape::PUFF,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_thing_rings_sparkles_and_pops_then_rests() {
        let mut fx = Effects::default();
        let place = BuildEffect {
            kind: BuildEffectKind::Place,
            x: 2.0,
            z: 3.0,
            w: 2.0,
            d: 1.0,
            object_id: Some(7.0),
            y: None,
        };
        fx.core.play(&place);
        fx.core.pop(PopTarget {
            matrix: std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 }),
            instances: vec![4, 5],
        });
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        fx.frame(16.0);
        let mut m = Mesh::default();
        fx.write(&mut m, &axes);
        // A ring and 40 sparkles.
        assert_eq!(m.vertices.len(), 4 * 41);
        assert!(
            m.vertices[4..]
                .iter()
                .all(|v| v.slot == shape::SPARKLE | shape::ADD)
        );
        assert_eq!(fx.core.host.written.last().unwrap().0, vec![4, 5]);
        for _ in 0..400 {
            fx.frame(16.0);
        }
        assert!(!fx.playing());
        // (The pop ends at the thing's own matrix.)
        assert_eq!(fx.core.host.written.last().unwrap().1[0], 1.0);
    }

    #[test]
    fn world_emitters_draw_quads_and_stop_under_reduced_motion() {
        use client_scene::world_fx::WorldEmitterKind;

        let mut fx = Effects::default();
        fx.emitters.push(WorldEmitter::new(
            WorldEmitterKind::Embers,
            3.0,
            0.5,
            3.0,
            0.3,
            30.0,
        ));
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for _ in 0..4 {
            fx.frame(50.0);
        }
        let mut m = Mesh::default();
        fx.write(&mut m, &axes);
        assert!(!m.vertices.is_empty());
        assert!(
            m.vertices
                .iter()
                .all(|v| v.slot == shape::GLOW | shape::ADD)
        );

        fx.emitters.clear();
        fx.core.reduced_motion = true;
        fx.frame(50.0);
        assert!(!fx.playing());
    }

    #[test]
    fn rain_streaks_draw_vertical_quads_when_raining() {
        let mut fx = Effects {
            world_rain: 0.85,
            world_focus: Some([0.0, 0.0, 0.0]),
            ..Default::default()
        };
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for _ in 0..4 {
            fx.frame(50.0);
        }
        let mut m = Mesh::default();
        fx.write(&mut m, &axes);
        assert!(!m.vertices.is_empty());
        assert!(m.vertices.iter().all(|v| v.slot == shape::PUFF));
    }
}
