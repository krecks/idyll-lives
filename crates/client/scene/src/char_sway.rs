//! Hair and hem sway: a port of web/src/render/shared/characters/sway.ts (W0-084).
//!
//! Hair and hems move after the body (secondary motion), with no bones of their own: per resident two lag vectors,
//! one for the hair and one for the hems, each a point on a damped spring towed by the head or by the hips. The
//! model is closed-form per frame (the towing point moves in straight lines between frames), so the motion is the
//! same at any frame rate. At rest the offset decays to nothing and what is drawn has a dead band (`SWAY.dead`).

use std::f64::consts::PI;

/// A point's spring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwaySpring {
    /// Its own swing, per second.
    pub hz: f64,
    /// Its damping, of critical (under 1: it swings past and back).
    pub damping: f64,
    /// How far it trails per m/s of the towing point's speed (s).
    pub drag: f64,
    /// The furthest it is drawn from rest at looseness 1 (m, on a grown body).
    pub max: f64,
    /// How much of the vertical lag is kept (hair bounces less than it swings).
    pub lift: f64,
    /// The furthest down (m).
    pub down: f64,
}

/// The sway constants.
pub struct SwayConsts {
    /// Long hair's tips: a slow swing that takes a second and a half to settle.
    pub hair: SwaySpring,
    /// A skirt's hem: quicker and sooner at rest (cloth on the legs).
    pub hem: SwaySpring,
    /// A towing point faster than this (m/s) was not moved but put somewhere else: the point starts again at rest.
    pub snap: f64,
    /// Offsets under `dead[0]` (m) draw nothing, from `dead[1]` in full.
    pub dead: [f64; 2],
    /// With the towing point still, an offset and a speed under these (m, m/s) are none: the spring is at rest.
    pub rest: [f64; 2],
    /// Where the hair is towed from, in the head's frame from its joint (m on a grown body: behind the neck).
    pub hair_at: [f64; 3],
    /// Where the hems are towed from, in the pelvis' frame from its joint (between the thighs).
    pub hem_at: [f64; 3],
    /// How upright the head or the hips must be for any (their up axis' y: none under the first, all from the second).
    pub upright: [f64; 2],
    /// Where on a shell hems are loose: below the pelvis joint plus this (m, at rest on a grown body).
    pub hem_below: f64,
}

pub const SWAY: SwayConsts = SwayConsts {
    hair: SwaySpring {
        hz: 1.9,
        damping: 0.3,
        drag: 0.02,
        max: 0.13,
        lift: 0.6,
        down: 0.012,
    },
    hem: SwaySpring {
        hz: 2.4,
        damping: 0.42,
        drag: 0.012,
        max: 0.07,
        lift: 0.3,
        down: 0.004,
    },
    snap: 15.0,
    dead: [0.0015, 0.005],
    rest: [0.0002, 0.002],
    hair_at: [0.0, -0.1, -0.1],
    hem_at: [0.0, -0.3, 0.0],
    upright: [0.5, 0.85],
    hem_below: 0.08,
};

/// Floats of a point's state: the offset, its velocity, the towing point, the towing point's velocity, and what of
/// them is known (0 nothing, 1 the towing point, 2 its velocity too).
pub const SWAY_FLOATS: usize = 13;

/// The point at `o` forgets where it was: at rest wherever it is towed from next.
pub fn sway_reset(state: &mut [f32], o: usize) {
    state[o..o + SWAY_FLOATS].fill(0.0);
}

/// Steps the point at `state[o..]` by `dt` seconds, towed from (ax, ay, az) now, and writes what is drawn of it,
/// times `k`, to `out[at..at + 2]` (m, world axes). `dt` 0 (paused) leaves everything as it is. Returns whether
/// anything is drawn.
#[allow(clippy::too_many_arguments)]
pub fn sway_step(
    state: &mut [f32],
    o: usize,
    ax: f64,
    ay: f64,
    az: f64,
    dt: f64,
    s: &SwaySpring,
    k: f64,
    out: &mut [f32],
    at: usize,
) -> bool {
    let g = |state: &[f32], i: usize| state[o + i] as f64;
    if dt <= 0.0 && state[o + 12] != 0.0 {
        return out[at] != 0.0 || out[at + 1] != 0.0 || out[at + 2] != 0.0;
    }
    if state[o + 12] == 0.0 || dt <= 0.0 {
        sway_reset(state, o);
        state[o + 12] = 1.0;
    } else {
        let vx = (ax - g(state, 6)) / dt;
        let vy = (ay - g(state, 7)) / dt;
        let vz = (az - g(state, 8)) / dt;
        if vx * vx + vy * vy + vz * vz > SWAY.snap * SWAY.snap {
            sway_reset(state, o);
            state[o + 12] = 1.0;
        } else if state[o + 12] < 2.0 {
            // (Its first velocity: come into view walking, the hair is not flung back.)
            state[o + 9] = vx as f32;
            state[o + 10] = vy as f32;
            state[o + 11] = vz as f32;
            state[o + 12] = 2.0;
        } else {
            let w = 2.0 * PI * s.hz;
            let sigma = s.damping * w;
            let wd = w * (1.0 - s.damping * s.damping).sqrt();
            let decay = libm::exp(-sigma * dt);
            let cos = libm::cos(wd * dt);
            let sin = libm::sin(wd * dt);
            for c in 0..3 {
                let v = if c == 0 {
                    vx
                } else if c == 1 {
                    vy
                } else {
                    vz
                };
                // The towing point's change of velocity, as an impulse; then the free swing about where the air holds it.
                let e0 = -s.drag * v;
                let u0 = g(state, c) - e0;
                let du0 = g(state, 3 + c) - (v - g(state, 9 + c));
                let b = (du0 + sigma * u0) / wd;
                state[o + c] = (decay * (u0 * cos + b * sin) + e0) as f32;
                state[o + 3 + c] = (decay * (du0 * cos - (sigma * b + wd * u0) * sin)) as f32;
                state[o + 9 + c] = v as f32;
            }
            if vx == 0.0 && vy == 0.0 && vz == 0.0 {
                let e2 = g(state, 0) * g(state, 0)
                    + g(state, 1) * g(state, 1)
                    + g(state, 2) * g(state, 2);
                let v2 = g(state, 3) * g(state, 3)
                    + g(state, 4) * g(state, 4)
                    + g(state, 5) * g(state, 5);
                if e2 < SWAY.rest[0] * SWAY.rest[0] && v2 < SWAY.rest[1] * SWAY.rest[1] {
                    state[o..o + 6].fill(0.0);
                }
            }
        }
    }
    state[o + 6] = ax as f32;
    state[o + 7] = ay as f32;
    state[o + 8] = az as f32;
    // What is drawn: the vertical lag in part and hardly any down, no further than `max`, nothing inside the dead band.
    let x = g(state, 0);
    let y = (g(state, 1) * s.lift).max(-s.down);
    let z = g(state, 2);
    let len = libm::hypot(libm::hypot(x, y), z);
    let t = ((len - SWAY.dead[0]) / (SWAY.dead[1] - SWAY.dead[0]))
        .max(0.0)
        .min(1.0);
    let f = if len > 0.0 {
        (k * t * t * (3.0 - 2.0 * t) * len.min(s.max)) / len
    } else {
        0.0
    };
    out[at] = if f > 0.0 { (x * f) as f32 } else { 0.0 };
    out[at + 1] = if f > 0.0 { (y * f) as f32 } else { 0.0 };
    out[at + 2] = if f > 0.0 { (z * f) as f32 } else { 0.0 };
    f > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk: off at 1.3 m/s along z with a step's bob and sway, a stop after 2 s.
    fn towed(t: f64) -> [f64; 3] {
        let walking = t.min(2.0);
        let stride = if t < 2.0 { 1.0 } else { 0.0 };
        [
            0.015 * libm::sin(2.0 * PI * 0.9 * walking) * stride,
            1.5 + 0.02 * libm::sin(2.0 * PI * 1.8 * walking) * stride,
            1.3 * walking,
        ]
    }

    /// The offsets drawn at every tenth of a second over `seconds`, stepped at `fps`.
    fn run(fps: usize, seconds: usize) -> Vec<[f64; 3]> {
        let mut state = [0f32; SWAY_FLOATS];
        let mut out = [0f32; 3];
        let mut seen = vec![];
        let per = fps / 10;
        for f in 0..=seconds * fps {
            let [x, y, z] = towed(f as f64 / fps as f64);
            let dt = if f > 0 { 1.0 / fps as f64 } else { 0.0 };
            sway_step(&mut state, 0, x, y, z, dt, &SWAY.hair, 1.0, &mut out, 0);
            if f % per == 0 {
                seen.push([out[0] as f64, out[1] as f64, out[2] as f64]);
            }
        }
        seen
    }

    #[test]
    fn the_same_swing_at_30_60_and_120_frames_a_second() {
        let (a, b, c) = (run(30, 4), run(60, 4), run(120, 4));
        let (mut most, mut far) = (0f64, 0f64);
        for k in 5..a.len() {
            for n in 0..3 {
                most = most
                    .max((a[k][n] - c[k][n]).abs())
                    .max((b[k][n] - c[k][n]).abs());
                far = far.max(c[k][n].abs());
            }
        }
        assert!(far > 0.02);
        assert!(most < 0.002);
    }

    #[test]
    fn trails_a_walker_swings_on_past_a_stop_and_comes_to_rest() {
        let seen = run(60, 6);
        for k in 10..20 {
            assert!(seen[k][2] < -0.005);
        }
        assert!(
            seen[20..25]
                .iter()
                .map(|s| s[2])
                .fold(f64::NEG_INFINITY, f64::max)
                > 0.02
        );
        assert_eq!(seen[60], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_resident_standing_still_breathing_draws_none() {
        let mut state = [0f32; SWAY_FLOATS];
        let mut out = [0f32; 3];
        for f in 0..600 {
            let t = f as f64 / 60.0;
            let drawn = sway_step(
                &mut state,
                0,
                0.0,
                1.5 + 0.003 * libm::sin(2.0 * PI * 0.4 * t),
                0.002 * libm::sin(2.0 * PI * 0.25 * t),
                if f > 0 { 1.0 / 60.0 } else { 0.0 },
                &SWAY.hair,
                1.0,
                &mut out,
                0,
            );
            assert!(!drawn);
            assert_eq!(out, [0.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn a_pause_holds_it_and_a_jump_starts_it_again_at_rest() {
        let mut state = [0f32; SWAY_FLOATS];
        let mut out = [0f32; 3];
        for f in 0..=90 {
            let dt = if f > 0 { 1.0 / 60.0 } else { 0.0 };
            sway_step(
                &mut state,
                0,
                0.0,
                1.5,
                1.3 * (f as f64 / 60.0),
                dt,
                &SWAY.hair,
                1.0,
                &mut out,
                0,
            );
        }
        let held = out;
        assert!(held[2] < -0.005);
        sway_step(
            &mut state,
            0,
            0.0,
            1.5,
            1.3 * 1.5,
            0.0,
            &SWAY.hair,
            1.0,
            &mut out,
            0,
        );
        assert_eq!(out, held);
        sway_step(
            &mut state,
            0,
            5.0,
            1.5,
            0.0,
            1.0 / 60.0,
            &SWAY.hair,
            1.0,
            &mut out,
            0,
        );
        assert_eq!(out, [0.0, 0.0, 0.0]);
        sway_step(
            &mut state,
            0,
            5.0,
            1.5,
            0.0,
            1.0 / 60.0,
            &SWAY.hair,
            1.0,
            &mut out,
            0,
        );
        assert_eq!(out, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn no_further_than_its_reach() {
        let mut state = [0f32; SWAY_FLOATS];
        let mut out = [0f32; 3];
        for f in 0..=60 {
            let dt = if f > 0 { 1.0 / 60.0 } else { 0.0 };
            sway_step(
                &mut state,
                0,
                0.0,
                1.5,
                10.0 * (f as f64 / 60.0),
                dt,
                &SWAY.hair,
                1.0,
                &mut out,
                0,
            );
        }
        for _ in 0..30 {
            sway_step(
                &mut state,
                0,
                0.0,
                1.5,
                10.0,
                1.0 / 60.0,
                &SWAY.hair,
                1.0,
                &mut out,
                0,
            );
            let len = libm::hypot(libm::hypot(out[0] as f64, out[1] as f64), out[2] as f64);
            assert!(len <= SWAY.hair.max + 1e-6);
        }
    }
}
