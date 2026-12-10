//! Ambient living-world particle effects (steam, hearth smoke/embers, splashes, fireflies, sunlit pollen).
//!
//! Built on [`ParticleSim`] so every effect lives in small fixed-capacity pools and costs nothing when idle or
//! when reduced motion is enabled.

use client_base::render_types::{BuildEffect, BuildEffectKind};

use crate::build_fx::{Blend, ParticleSettings, ParticleSim, animation_ratio};

/// Kind of living-world emitter active in the lot view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldEmitterKind {
    Steam,
    Smoke,
    Embers,
    Splash,
    Fireflies,
    Pollen,
}

impl WorldEmitterKind {
    const fn index(self) -> usize {
        match self {
            Self::Steam => 0,
            Self::Smoke => 1,
            Self::Embers => 2,
            Self::Splash => 3,
            Self::Fireflies => 4,
            Self::Pollen => 5,
        }
    }
}

/// One active world-space particle emitter for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldEmitter {
    pub kind: WorldEmitterKind,
    /// Centre X in world metres.
    pub x: f64,
    /// Base height Y in world metres.
    pub y: f64,
    /// Centre Z in world metres.
    pub z: f64,
    /// Horizontal spawn half-extent / box size (m).
    pub spread: f64,
    /// Emission rate in particles per second.
    pub rate: f64,
}

impl WorldEmitter {
    pub const fn new(
        kind: WorldEmitterKind,
        x: f64,
        y: f64,
        z: f64,
        spread: f64,
        rate: f64,
    ) -> Self {
        Self {
            kind,
            x,
            y,
            z,
            spread,
            rate,
        }
    }
}

pub const STEAM: ParticleSettings = ParticleSettings {
    name: "worldSteam",
    capacity: 96,
    blend: Blend::Standard,
    color1: [0.95, 0.97, 1.0, 0.28],
    color2: [0.90, 0.94, 0.98, 0.18],
    color_dead: [0.95, 0.97, 1.0, 0.0],
    min_size: 0.12,
    max_size: 0.26,
    size_gradients: Some(&[[0.0, 0.45], [0.5, 1.0], [1.0, 1.55]]),
    min_life_time: 1.1,
    max_life_time: 2.0,
    direction1: [-0.14, 0.55, -0.14],
    direction2: [0.14, 0.95, 0.14],
    min_emit_power: 0.6,
    max_emit_power: 1.0,
    gravity: [0.04, 0.18, 0.02],
    min_angular_speed: -0.6,
    max_angular_speed: 0.6,
    update_speed: 1.0 / 60.0,
};

pub const SMOKE: ParticleSettings = ParticleSettings {
    name: "worldSmoke",
    capacity: 96,
    blend: Blend::Standard,
    color1: [0.58, 0.57, 0.58, 0.26],
    color2: [0.46, 0.46, 0.49, 0.18],
    color_dead: [0.52, 0.52, 0.55, 0.0],
    min_size: 0.22,
    max_size: 0.46,
    size_gradients: Some(&[[0.0, 0.4], [0.6, 1.15], [1.0, 1.8]]),
    min_life_time: 2.0,
    max_life_time: 3.6,
    direction1: [-0.18, 0.45, -0.18],
    direction2: [0.22, 0.85, 0.18],
    min_emit_power: 0.65,
    max_emit_power: 1.1,
    gravity: [0.10, 0.12, 0.05],
    min_angular_speed: -0.5,
    max_angular_speed: 0.5,
    update_speed: 1.0 / 60.0,
};

pub const EMBERS: ParticleSettings = ParticleSettings {
    name: "worldEmbers",
    capacity: 96,
    blend: Blend::Add,
    color1: [1.0, 0.58, 0.18, 0.95],
    color2: [1.0, 0.82, 0.34, 0.85],
    color_dead: [0.95, 0.28, 0.06, 0.0],
    min_size: 0.045,
    max_size: 0.095,
    size_gradients: Some(&[[0.0, 0.8], [0.7, 0.7], [1.0, 0.15]]),
    min_life_time: 0.7,
    max_life_time: 1.45,
    direction1: [-0.28, 0.8, -0.28],
    direction2: [0.28, 1.65, 0.28],
    min_emit_power: 0.6,
    max_emit_power: 1.15,
    gravity: [0.05, 0.25, -0.02],
    min_angular_speed: -1.5,
    max_angular_speed: 1.5,
    update_speed: 1.0 / 60.0,
};

pub const SPLASH: ParticleSettings = ParticleSettings {
    name: "worldSplash",
    capacity: 96,
    blend: Blend::Standard,
    color1: [0.82, 0.92, 0.99, 0.45],
    color2: [0.92, 0.97, 1.0, 0.35],
    color_dead: [0.88, 0.95, 1.0, 0.0],
    min_size: 0.08,
    max_size: 0.18,
    size_gradients: Some(&[[0.0, 0.55], [0.5, 1.0], [1.0, 0.35]]),
    min_life_time: 0.45,
    max_life_time: 0.85,
    direction1: [-0.55, 0.85, -0.55],
    direction2: [0.55, 1.55, 0.55],
    min_emit_power: 0.55,
    max_emit_power: 1.0,
    gravity: [0.0, -3.4, 0.0],
    min_angular_speed: -1.5,
    max_angular_speed: 1.5,
    update_speed: 1.0 / 60.0,
};

pub const FIREFLIES: ParticleSettings = ParticleSettings {
    name: "worldFireflies",
    capacity: 64,
    blend: Blend::Add,
    color1: [0.85, 1.0, 0.38, 0.78],
    color2: [1.0, 0.92, 0.45, 0.62],
    color_dead: [0.75, 0.95, 0.30, 0.0],
    min_size: 0.06,
    max_size: 0.12,
    size_gradients: Some(&[[0.0, 0.2], [0.45, 1.0], [1.0, 0.15]]),
    min_life_time: 1.8,
    max_life_time: 3.4,
    direction1: [-0.35, -0.10, -0.35],
    direction2: [0.35, 0.25, 0.35],
    min_emit_power: 0.35,
    max_emit_power: 0.75,
    gravity: [0.0, 0.04, 0.0],
    min_angular_speed: -0.6,
    max_angular_speed: 0.6,
    update_speed: 1.0 / 60.0,
};

pub const POLLEN: ParticleSettings = ParticleSettings {
    name: "worldPollen",
    capacity: 64,
    blend: Blend::Add,
    color1: [1.0, 0.96, 0.78, 0.32],
    color2: [0.96, 0.92, 0.74, 0.22],
    color_dead: [1.0, 0.95, 0.78, 0.0],
    min_size: 0.045,
    max_size: 0.085,
    size_gradients: Some(&[[0.0, 0.3], [0.5, 1.0], [1.0, 0.25]]),
    min_life_time: 2.2,
    max_life_time: 3.8,
    direction1: [-0.30, -0.05, -0.30],
    direction2: [0.30, 0.16, 0.30],
    min_emit_power: 0.25,
    max_emit_power: 0.55,
    gravity: [0.06, -0.02, 0.02],
    min_angular_speed: -0.4,
    max_angular_speed: 0.4,
    update_speed: 1.0 / 60.0,
};

pub const RAIN: ParticleSettings = ParticleSettings {
    name: "worldRain",
    capacity: 180,
    blend: Blend::Standard,
    color1: [0.80, 0.88, 0.98, 0.42],
    color2: [0.88, 0.93, 1.0, 0.30],
    color_dead: [0.84, 0.90, 0.98, 0.0],
    min_size: 0.16,
    max_size: 0.24,
    size_gradients: None,
    min_life_time: 0.36,
    max_life_time: 0.56,
    direction1: [-1.4, -14.5, -0.5],
    direction2: [-0.8, -17.5, -0.1],
    min_emit_power: 0.9,
    max_emit_power: 1.15,
    gravity: [0.0, -4.0, 0.0],
    min_angular_speed: 0.0,
    max_angular_speed: 0.0,
    update_speed: 1.0 / 60.0,
};

/// Pooled living-world particle simulations (all soft puffs, rain streaks, or glowing motes).
pub struct WorldFx {
    pub steam: ParticleSim,
    pub smoke: ParticleSim,
    pub embers: ParticleSim,
    pub splash: ParticleSim,
    pub fireflies: ParticleSim,
    pub pollen: ParticleSim,
    pub rain: ParticleSim,
    accum: [f64; 7],
}

impl Default for WorldFx {
    fn default() -> Self {
        Self {
            steam: ParticleSim::new(STEAM),
            smoke: ParticleSim::new(SMOKE),
            embers: ParticleSim::new(EMBERS),
            splash: ParticleSim::new(SPLASH),
            fireflies: ParticleSim::new(FIREFLIES),
            pollen: ParticleSim::new(POLLEN),
            rain: ParticleSim::new(RAIN),
            accum: [0.0; 7],
        }
    }
}

impl WorldFx {
    pub fn alive(&self) -> bool {
        self.steam.alive()
            || self.smoke.alive()
            || self.embers.alive()
            || self.splash.alive()
            || self.fireflies.alive()
            || self.pollen.alive()
            || self.rain.alive()
    }

    pub fn clear(&mut self) {
        self.steam.clear();
        self.smoke.clear();
        self.embers.clear();
        self.splash.clear();
        self.fireflies.clear();
        self.pollen.clear();
        self.rain.clear();
        self.accum = [0.0; 7];
    }

    fn sim_mut(&mut self, kind: WorldEmitterKind) -> &mut ParticleSim {
        match kind {
            WorldEmitterKind::Steam => &mut self.steam,
            WorldEmitterKind::Smoke => &mut self.smoke,
            WorldEmitterKind::Embers => &mut self.embers,
            WorldEmitterKind::Splash => &mut self.splash,
            WorldEmitterKind::Fireflies => &mut self.fireflies,
            WorldEmitterKind::Pollen => &mut self.pollen,
        }
    }

    fn queue_emitter(&mut self, e: WorldEmitter, dt_s: f64) {
        if e.rate <= 0.0 || dt_s <= 0.0 {
            return;
        }
        let idx = e.kind.index();
        self.accum[idx] = (self.accum[idx] + e.rate * dt_s).min(8.0);
        let emit_n = self.accum[idx].floor() as usize;
        if emit_n == 0 {
            return;
        }
        self.accum[idx] -= emit_n as f64;
        let sim = self.sim_mut(e.kind);
        let headroom = sim.settings.capacity.saturating_sub(sim.count);
        let count = emit_n.min(headroom).min(6);
        if count == 0 {
            return;
        }
        let spread = e.spread.max(0.08);
        let y_span = if matches!(
            e.kind,
            WorldEmitterKind::Fireflies | WorldEmitterKind::Pollen
        ) {
            1.6
        } else {
            0.12
        };
        let fx = BuildEffect {
            kind: BuildEffectKind::Place,
            x: e.x - spread * 0.5,
            z: e.z - spread * 0.5,
            w: spread,
            d: spread,
            object_id: None,
            y: Some(e.y),
        };
        sim.emit(&fx, count, 0.0, y_span);
    }

    fn queue_rain(&mut self, fx: f64, fy: f64, fz: f64, rain: f64, dt_s: f64) {
        if rain <= 0.05 || dt_s <= 0.0 {
            return;
        }
        self.accum[6] = (self.accum[6] + rain * 140.0 * dt_s).min(16.0);
        let emit_n = self.accum[6].floor() as usize;
        if emit_n == 0 {
            return;
        }
        self.accum[6] -= emit_n as f64;
        let headroom = self.rain.settings.capacity.saturating_sub(self.rain.count);
        let count = emit_n.min(headroom).min(12);
        if count == 0 {
            return;
        }
        let spread = 16.0;
        let bfx = BuildEffect {
            kind: BuildEffectKind::Place,
            x: fx - spread * 0.5,
            z: fz - spread * 0.5,
            w: spread,
            d: spread,
            object_id: None,
            y: Some(fy + 5.5),
        };
        self.rain.emit(&bfx, count, 0.0, 2.0);
    }

    /// Advance all world particle simulations by `dt_ms` using active emitters, weather rain intensity, and focus.
    pub fn step(
        &mut self,
        dt_ms: f64,
        emitters: &[WorldEmitter],
        night: f64,
        rain: f64,
        outdoor_focus: Option<[f64; 3]>,
        reduced_motion: bool,
        rng: &mut dyn FnMut() -> f64,
    ) {
        if reduced_motion {
            if self.alive() {
                self.clear();
            }
            return;
        }
        let dt_s = (dt_ms * 0.001).clamp(0.0, 0.1);
        for &e in emitters {
            self.queue_emitter(e, dt_s);
        }
        if let Some([fx, fy, fz]) = outdoor_focus {
            self.queue_rain(fx, fy, fz, rain, dt_s);
            if rain <= 0.15 {
                if night > 0.35 {
                    let weight = ((night - 0.35) / 0.65).clamp(0.0, 1.0);
                    self.queue_emitter(
                        WorldEmitter::new(
                            WorldEmitterKind::Fireflies,
                            fx,
                            fy + 0.35,
                            fz,
                            10.0,
                            4.5 * weight,
                        ),
                        dt_s,
                    );
                } else if night < 0.45 {
                    let weight = ((0.45 - night) / 0.45).clamp(0.0, 1.0);
                    self.queue_emitter(
                        WorldEmitter::new(
                            WorldEmitterKind::Pollen,
                            fx,
                            fy + 0.5,
                            fz,
                            11.0,
                            3.5 * weight,
                        ),
                        dt_s,
                    );
                }
            }
        }
        let ratio = animation_ratio(dt_ms);
        for sim in [
            &mut self.steam,
            &mut self.smoke,
            &mut self.embers,
            &mut self.splash,
            &mut self.fireflies,
            &mut self.pollen,
            &mut self.rain,
        ] {
            if sim.alive() {
                sim.step(ratio, rng);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_rng() -> impl FnMut() -> f64 {
        let mut s = 0x9E37_79B9_7F4A_7C15_u64;
        move || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            (s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[test]
    fn world_fx_emits_from_active_sources_and_clears_under_reduced_motion() {
        let mut fx = WorldFx::default();
        let mut rng = test_rng();
        let emitters = [
            WorldEmitter::new(WorldEmitterKind::Embers, 2.0, 0.5, 3.0, 0.3, 18.0),
            WorldEmitter::new(WorldEmitterKind::Steam, 4.0, 1.0, 1.0, 0.4, 15.0),
        ];
        for _ in 0..10 {
            fx.step(
                60.0,
                &emitters,
                0.0,
                0.0,
                Some([5.0, 0.0, 5.0]),
                false,
                &mut rng,
            );
        }
        assert!(fx.embers.count > 0);
        assert!(fx.steam.count > 0);
        assert!(fx.pollen.count > 0);
        assert_eq!(fx.fireflies.count, 0);

        fx.step(
            60.0,
            &emitters,
            0.9,
            0.0,
            Some([5.0, 0.0, 5.0]),
            true,
            &mut rng,
        );
        assert!(!fx.alive());
    }

    #[test]
    fn world_fx_decays_to_rest_after_emitters_stop() {
        let mut fx = WorldFx::default();
        let mut rng = test_rng();
        let emitters = [WorldEmitter::new(
            WorldEmitterKind::Splash,
            1.0,
            0.2,
            1.0,
            0.2,
            30.0,
        )];
        for _ in 0..4 {
            fx.step(50.0, &emitters, 0.5, 0.0, None, false, &mut rng);
        }
        assert!(fx.splash.alive());
        for _ in 0..80 {
            fx.step(50.0, &[], 0.5, 0.0, None, false, &mut rng);
        }
        assert!(!fx.alive());
    }

    #[test]
    fn world_fx_emits_rain_and_suppresses_pollen_and_fireflies() {
        let mut fx = WorldFx::default();
        let mut rng = test_rng();
        for _ in 0..10 {
            fx.step(50.0, &[], 0.0, 0.9, Some([4.0, 0.0, 4.0]), false, &mut rng);
        }
        assert!(fx.rain.count > 0);
        assert_eq!(fx.pollen.count, 0);
        assert_eq!(fx.fireflies.count, 0);

        fx.step(50.0, &[], 0.9, 0.9, Some([4.0, 0.0, 4.0]), true, &mut rng);
        assert!(!fx.alive());
    }
}
