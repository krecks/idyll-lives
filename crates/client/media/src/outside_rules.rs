//! Street and weather levels: a port of web/src/audio/outside.ts:27-60 (W0-093).

use crate::audio_catalog::OUTSIDE;
use client_base::lens::town_blend;

/// How near a car `d` m from where the camera looks counts as, with the camera `radius` m out: 1 right there, a half at the camera's reach, on down.
pub fn nearness(d: f64, radius: f64) -> f64 {
    let reach = OUTSIDE.car.least.max(OUTSIDE.car.reach * radius);
    1.0 / (1.0 + libm::pow(d / reach, 2.0))
}

/// What `car_sound` gives: a car's engine and tyres levels and the rate each loop plays at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarSound {
    pub engine: f64,
    pub tyres: f64,
    pub engine_rate: f64,
    pub tyres_rate: f64,
}

/// A car going `speed` m/s on screen, `near` (0..1) the middle of the picture: its engine's and its tyres' level
/// and how fast each loop plays (the engine's hum and the tyres' hiss rise with the speed).
pub fn car_sound(speed: f64, near: f64) -> CarSound {
    let c = &OUTSIDE.car;
    let u = 0.0_f64.max(1.0_f64.min(speed / c.full));
    CarSound {
        engine: c.engine * (c.idle + (1.0 - c.idle) * u) * near,
        tyres: c.tyres * libm::pow(u, 1.5) * near,
        engine_rate: 0.75 + 0.55 * u,
        tyres_rate: 0.8 + 0.35 * u,
    }
}

/// The town bed's level with the camera `radius` m out, by `day` (0 night .. 1 day): nothing from the play camera, full from the full town view.
pub fn town_level(radius: f64, day: f64) -> f64 {
    let t = &OUTSIDE.town;
    t.level * town_blend(radius) * (t.night + (1.0 - t.night) * 0.0_f64.max(1.0_f64.min(day)))
}

/// The leaves' level in a gust of `gust` (0 calm .. 1), with the camera `radius` m out and `inside` (0..1) in on a
/// room indoors.
pub fn leaves_level(gust: f64, radius: f64, inside: f64) -> f64 {
    let l = &OUTSIDE.leaves;
    let g = 0.0_f64.max(1.0_f64.min(gust));
    l.level
        * (l.calm + (1.0 - l.calm) * g)
        * (1.0 - (1.0 - l.indoors) * inside)
        * (1.0 - (1.0 - l.far) * town_blend(radius))
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::lens::{DEFAULT_ORBIT, RADIUS_LIMITS, TOWN_FROM, TOWN_FULL, TOWN_MAX};

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 0.5e-9, "{a} vs {b}");
    }

    #[test]
    fn stood_at_a_light_it_idles_the_faster_the_louder_and_higher() {
        let still = car_sound(0.0, 1.0);
        assert_eq!(still.tyres, 0.0);
        close(still.engine, OUTSIDE.car.engine * OUTSIDE.car.idle);
        let mut last = still;
        let mut v = 2.0;
        while v <= OUTSIDE.car.full {
            let s = car_sound(v, 1.0);
            assert!(s.engine > last.engine);
            assert!(s.tyres > last.tyres);
            assert!(s.engine_rate > last.engine_rate);
            assert!(s.tyres_rate > last.tyres_rate);
            last = s;
            v += 2.0;
        }
        assert_eq!(car_sound(60.0, 1.0), car_sound(OUTSIDE.car.full, 1.0));
        close(last.engine, OUTSIDE.car.engine);
        close(last.tyres, OUTSIDE.car.tyres);
        assert!(last.engine_rate < 1.5);
        close(
            car_sound(20.0, 0.5).engine,
            car_sound(20.0, 1.0).engine / 2.0,
        );
        assert_eq!(
            car_sound(20.0, 0.5).engine_rate,
            car_sound(20.0, 1.0).engine_rate
        );
    }

    #[test]
    fn nearest_in_the_middle_half_at_reach_and_reach_grows_with_zoom() {
        let r = DEFAULT_ORBIT.radius;
        assert_eq!(nearness(0.0, r), 1.0);
        close(nearness(OUTSIDE.car.reach * r, r), 0.5);
        let mut d = 5.0;
        while d < 300.0 {
            assert!(nearness(d, r) < nearness(d - 5.0, r));
            d += 5.0;
        }
        assert!(nearness(4.0 * OUTSIDE.car.reach * r, r) < OUTSIDE.car.drop);
        assert!(nearness(40.0, RADIUS_LIMITS[1]) > nearness(40.0, r));
        close(nearness(OUTSIDE.car.least, RADIUS_LIMITS[0]), 0.5);
    }

    #[test]
    fn the_towns_bed_comes_with_the_town_view_and_is_lower_at_night() {
        for r in [
            RADIUS_LIMITS[0],
            DEFAULT_ORBIT.radius,
            RADIUS_LIMITS[1],
            TOWN_FROM,
        ] {
            assert_eq!(town_level(r, 1.0), 0.0);
        }
        let mut last = 0.0;
        let mut r = TOWN_FROM + 10.0;
        while r <= TOWN_FULL {
            assert!(town_level(r, 1.0) > last);
            last = town_level(r, 1.0);
            r += 10.0;
        }
        close(town_level(TOWN_FULL, 1.0), OUTSIDE.town.level);
        close(town_level(TOWN_MAX, 1.0), OUTSIDE.town.level);
        close(
            town_level(TOWN_FULL, 0.0),
            OUTSIDE.town.level * OUTSIDE.town.night,
        );
    }

    #[test]
    fn the_leaves_follow_the_gust_lower_indoors_and_high_up_never_gone() {
        let r = DEFAULT_ORBIT.radius;
        close(leaves_level(1.0, r, 0.0), OUTSIDE.leaves.level);
        close(
            leaves_level(0.0, r, 0.0),
            OUTSIDE.leaves.level * OUTSIDE.leaves.calm,
        );
        let mut g = 0.1;
        while g <= 1.0 {
            assert!(leaves_level(g, r, 0.0) > leaves_level(g - 0.1, r, 0.0));
            g += 0.1;
        }
        close(
            leaves_level(1.0, r, 1.0),
            OUTSIDE.leaves.level * OUTSIDE.leaves.indoors,
        );
        close(
            leaves_level(1.0, TOWN_FULL, 0.0),
            OUTSIDE.leaves.level * OUTSIDE.leaves.far,
        );
        assert!(leaves_level(0.0, TOWN_MAX, 1.0) > 0.0);
        assert_eq!(leaves_level(7.0, r, 0.0), leaves_level(1.0, r, 0.0));
        assert_eq!(leaves_level(-1.0, r, 0.0), leaves_level(0.0, r, 0.0));
    }
}
