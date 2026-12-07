//! Lens, angles, wall sizes, game speed: a port of web/src/render/shared/lens.ts, web/src/render/shared/angles.ts, web/src/render/shared/walls.ts, web/src/render/shared/gameSpeed.ts (W0-025).

use crate::js;
use crate::noise::smoothstep;
use std::f64::consts::PI;

// --- lens.ts ---

/// The game camera's zoom and tilt limits.
pub const RADIUS_LIMITS: [f64; 2] = [6.0, 95.0];
pub const BETA_LIMITS: [f64; 2] = [0.3, 1.35];

/// The lens: vertical field of view, near and far (m), and the near plane's share of the camera's distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub fov: f64,
    pub near: f64,
    pub far: f64,
    pub near_share: f64,
}

/// Its lens: vertical field of view (a slightly long lens flattens the perspective: the dollhouse look), near and far (m).
// (The near plane a fiftieth of the camera's distance, never under 0.3 m.)
pub const LENS: Lens = Lens {
    fov: 0.7,
    near: 0.3,
    far: 1600.0,
    near_share: 1.0 / 50.0,
};

/// Walk mode's lens (`set_walk_view`): a wider view (~63 degrees vertical) and a near plane close enough that a head
/// leaning to a wall doesn't see through it.
pub const WALK_LENS: Lens = Lens {
    fov: 1.1,
    near: 0.05,
    ..LENS
};

/// The game camera's pose when a game opens (`OrbitControls`: azimuth, tilt and distance, m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub alpha: f64,
    pub beta: f64,
    pub radius: f64,
}

/// The game camera's pose when a game opens.
pub const DEFAULT_ORBIT: Orbit = Orbit {
    alpha: -PI * 0.62,
    beta: 0.86,
    radius: 24.0,
};

/// The town view: past `TOWN_FROM` m of orbit radius the play camera eases into a bird's-eye view of the town.
pub const TOWN_FROM: f64 = 120.0;
/// Fully in the town view at `TOWN_FULL`.
pub const TOWN_FULL: f64 = 400.0;
/// It zooms out no farther than `TOWN_MAX`.
pub const TOWN_MAX: f64 = 900.0;

/// How far into the town view a camera this far out is: 0 at or below `TOWN_FROM`, 1 at `TOWN_FULL` (smoothstep).
pub fn town_blend(radius: f64) -> f64 {
    smoothstep(TOWN_FROM, TOWN_FULL, radius)
}

// --- angles.ts ---

/// Ease in and out (cubic): 0 at 0, 1 at 1, slow at both ends.
pub fn ease(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - libm::pow(-2.0 * t + 2.0, 3.0) / 2.0
    }
}

/// Shortest signed angle from a to b.
pub fn angle_delta(a: f64, b: f64) -> f64 {
    let mut d = (b - a) % (PI * 2.0);
    if d > PI {
        d -= PI * 2.0;
    }
    if d < -PI {
        d += PI * 2.0;
    }
    d
}

// --- walls.ts ---

/// A storey's wall height (m).
pub const WALL_HEIGHT: f64 = 2.8;
/// Half a wall's thickness (m; sim-core WALL_THICKNESS / 2).
pub const WALL_HALF: f64 = 0.07;

// --- gameSpeed.ts ---

/// Seconds of the sim's real time a real second at each game speed: the ticks a step runs (sim-core
/// `clock::TICKS_PER_STEP`). Super speed's is its most; the snapshot says what it ran (`playbackRate`).
pub const PLAYBACK_RATE: [f64; 5] = [0.0, 1.0, 3.0, 10.0, 60.0];
/// Super speed (`clock::SUPER_SPEED`): up to 30×, up to 60× while everyone at home sleeps or is out.
pub const SUPER_SPEED: f64 = 4.0;

/// The snapshot header's fields `playback_rate` reads: where the speed is, and where the ticks a step ran, if the layout has it.
#[derive(Clone, Copy, Debug)]
pub struct RateHeader {
    pub speed: usize,
    pub rate: Option<usize>,
}

/// The real rate a snapshot plays at: the ticks its step ran (the header's `rate`; at super speed
/// what the machine had time for), or for a layout without it the speed's `PLAYBACK_RATE`.
pub fn playback_rate(snap: &[f64], header: RateHeader) -> f64 {
    if let Some(r) = header.rate {
        return snap.get(r).copied().unwrap_or(0.0);
    }
    let speed = snap.get(header.speed).copied().unwrap_or(0.0);
    let i = js::to_int32(speed);
    if i < 0 {
        1.0
    } else {
        PLAYBACK_RATE.get(i as usize).copied().unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_plays_at_the_ticks_its_step_ran_else_at_its_speeds() {
        let h = RateHeader {
            speed: 3,
            rate: Some(6),
        };
        assert_eq!(
            playback_rate(&[0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 17.0], h),
            17.0
        );
        assert_eq!(playback_rate(&[0.0; 7], h), 0.0);
        assert_eq!(
            playback_rate(
                &[0.0, 0.0, 0.0, 3.0],
                RateHeader {
                    speed: 3,
                    rate: None
                }
            ),
            10.0
        );
    }

    #[test]
    fn up_to_town_from_nothing_differs_and_at_town_full_the_blend_is_one() {
        assert_eq!(town_blend(TOWN_FROM), 0.0);
        assert_eq!(town_blend(TOWN_FULL), 1.0);
        assert_eq!(town_blend(TOWN_MAX), 1.0);
        assert_eq!(LENS.near.max(300.0 * LENS.near_share), 6.0);
    }

    #[test]
    fn angles() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((angle_delta(3.0, -3.0) - (2.0 * PI - 6.0)).abs() < 1e-12);
    }

    // tickRates "the playback rate is the ticks a step runs at each speed, super speed sim-core's"
    #[test]
    fn the_playback_rate_is_sim_cores_ticks_per_step() {
        assert_eq!(
            PLAYBACK_RATE,
            sim_core::clock::TICKS_PER_STEP.map(f64::from)
        );
        assert_eq!(SUPER_SPEED, f64::from(sim_core::clock::SUPER_SPEED));
        assert_eq!(SUPER_SPEED, f64::from(sim_core::clock::MAX_SPEED));
    }

    // not ported: tickRates "SUPER_SPEED vs game/speed" (game/speed is not this crate's), townCamera (the other
    // cases) need OrbitControls and townCamera.
}
