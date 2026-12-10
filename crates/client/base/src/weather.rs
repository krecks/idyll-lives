//! Deterministic shared weather state (Clear, Overcast, Rain) derived from the game clock.
//!
//! Day 0 stays clear so openings, still menus, and deterministic single-frame benchmarks remain unchanged. From Day 1
//! onward, weather transitions smoothly across 6-hour epochs using a deterministic hash shared by visual lighting,
//! sky clouds, particle rain streaks, and procedural rain audio.

use crate::noise::{hash, smoothstep};

/// High-level weather regime for display and ambience logic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeatherKind {
    #[default]
    Clear,
    Overcast,
    Rain,
}

/// Instantaneous weather blend weights (each `0.0..=1.0`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherState {
    pub overcast: f64,
    pub rain: f64,
    pub kind: WeatherKind,
}

const EPOCH_HOURS: f64 = 6.0;
const BLEND_HOURS: f64 = 0.75;

fn epoch_target(epoch: i64) -> (f64, f64) {
    if epoch < 4 {
        return (0.0, 0.0);
    }
    let u = hash(epoch as f64, 17.0, 91.0).clamp(0.0, 0.999_999);
    if u < 0.62 {
        (0.0, 0.0)
    } else if u < 0.85 {
        let t = (u - 0.62) / 0.23;
        (0.65 + t * 0.20, 0.0)
    } else {
        let t = (u - 0.85) / 0.15;
        (0.92 + t * 0.08, 0.55 + t * 0.45)
    }
}

/// Deterministic weather state at simulation `day` (integer or fractional day count) and `minute` of day (`0..1440`).
pub fn weather_at(day: f64, minute: f64) -> WeatherState {
    if !day.is_finite() || !minute.is_finite() || day < 1.0 {
        return WeatherState::default();
    }
    let day_num = day.floor();
    let t_hours = day_num * 24.0 + minute.rem_euclid(1440.0) / 60.0;
    let epoch = (t_hours / EPOCH_HOURS).floor() as i64;
    let into_epoch = t_hours - (epoch as f64) * EPOCH_HOURS;

    let (prev_oc, prev_rain) = if epoch <= 4 {
        (0.0, 0.0)
    } else {
        epoch_target(epoch - 1)
    };
    let (next_oc, next_rain) = epoch_target(epoch);

    let b = smoothstep(0.0, BLEND_HOURS, into_epoch);
    let overcast = (prev_oc + (next_oc - prev_oc) * b).clamp(0.0, 1.0);
    let rain = (prev_rain + (next_rain - prev_rain) * b).clamp(0.0, 1.0);
    let kind = if rain > 0.15 {
        WeatherKind::Rain
    } else if overcast > 0.30 {
        WeatherKind::Overcast
    } else {
        WeatherKind::Clear
    };

    WeatherState {
        overcast,
        rain,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_zero_and_non_finite_inputs_stay_clear() {
        for m in [0.0, 480.0, 900.0, 1439.0] {
            assert_eq!(weather_at(0.0, m), WeatherState::default());
        }
        assert_eq!(weather_at(f64::NAN, 400.0), WeatherState::default());
        assert_eq!(weather_at(2.0, f64::INFINITY), WeatherState::default());
    }

    #[test]
    fn weather_is_deterministic_smooth_and_covers_all_regimes() {
        let mut saw_clear = false;
        let mut saw_overcast = false;
        let mut saw_rain = false;
        let mut prev: Option<WeatherState> = None;

        for step in 0..(14 * 48) {
            let day = f64::from(step / 48) + 1.0;
            let minute = f64::from((step % 48) * 30);
            let w = weather_at(day, minute);
            assert_eq!(w, weather_at(day, minute));
            assert!((0.0..=1.0).contains(&w.overcast));
            assert!((0.0..=1.0).contains(&w.rain));
            if let Some(p) = prev {
                // Smooth 30-minute step transition: blend runs over 45 minutes so jump is bounded.
                assert!((w.overcast - p.overcast).abs() <= 0.85);
                assert!((w.rain - p.rain).abs() <= 0.85);
            }
            prev = Some(w);
            match w.kind {
                WeatherKind::Clear => saw_clear = true,
                WeatherKind::Overcast => saw_overcast = true,
                WeatherKind::Rain => saw_rain = true,
            }
        }

        assert!(saw_clear, "expected Clear epochs over 14 days");
        assert!(saw_overcast, "expected Overcast epochs over 14 days");
        assert!(saw_rain, "expected Rain epochs over 14 days");
    }
}
