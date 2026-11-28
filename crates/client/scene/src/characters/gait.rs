//! Which gait a walker plays and how fast (`residents.ts` `choose`): a port of characters/gait.ts (S-03). The walk,
//! jog and run cycles matched to the ground speed, each up to its most strides a second (`GAIT_MAX_RATE`, the run's
//! `run_max_rate`), the slowest gait that needn't go faster than that, a slower one than now only well within it
//! (`JOG_BACK`).

use super::actions::{GAIT_MAX_RATE, GEARS, JOG_BACK, RUN_MAX_RATE};

/// The run's most strides a second for legs `legs` long (the body's `pelvisScale` times its height factor; 1 is the
/// reference young man's): `RUN_MAX_RATE`, faster on shorter legs as the square root of their length.
pub fn run_max_rate(legs: f64) -> f64 {
    RUN_MAX_RATE / legs.max(0.25).min(1.0).sqrt()
}

/// The gait (an index into `GEARS`) and its rate for a walker at `speed` m/s on legs `legs` long, playing gear
/// `now` (-1: none of them); `speed_of` is each gait clip's ground speed at rate 1 on the reference legs
/// (`Clip.speed`), None for one the set doesn't have.
pub fn gait_for(
    speed: f64,
    legs: f64,
    now: i32,
    speed_of: &dyn Fn(&str) -> Option<f64>,
) -> (usize, f64) {
    let mut gear = 0usize;
    while gear < GEARS.len() - 1 {
        let up = speed_of(GEARS[gear + 1]);
        let back = if (gear as i32) < now { JOG_BACK } else { 1.0 };
        if up.is_none() || speed / (speed_of(GEARS[gear]).unwrap() * legs) <= GAIT_MAX_RATE * back {
            break;
        }
        gear += 1;
    }
    let cap = if gear == GEARS.len() - 1 {
        run_max_rate(legs)
    } else {
        GAIT_MAX_RATE
    };
    (
        gear,
        (speed / (speed_of(GEARS[gear]).unwrap() * legs))
            .max(0.35)
            .min(cap),
    )
}

/// How much of the way the feet slide (0..1) at `speed` m/s for the gait `gait_for` picks: what its cap leaves short.
pub fn gait_slide(speed: f64, legs: f64, speed_of: &dyn Fn(&str) -> Option<f64>) -> f64 {
    let (gear, rate) = gait_for(speed, legs, -1, speed_of);
    (1.0 - (rate * speed_of(GEARS[gear]).unwrap() * legs) / speed).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::clips::locomotion::locomotion_clips;
    use client_base::lens::PLAYBACK_RATE;

    // Written for A-residents-03 (web/tests/gait.test.ts): at game speed 3 the run kept grown-ups' and teens' feet on
    // the ground but children's slid 11-14 %; the run's beat now quickens on shorter legs.
    const FASTEST: f64 = 1.38;

    fn speeds() -> std::collections::HashMap<String, f64> {
        locomotion_clips()
            .into_iter()
            .map(|c| (c.name.clone(), c.options.speed.unwrap_or(0.0)))
            .collect()
    }

    /// (who, legs) of every body at every life stage but the baby (a body's own stage, the young adult, is the body itself).
    fn legs() -> Vec<(String, f64)> {
        let rig: serde_json::Value = serde_json::from_str(&client_base::testing::public_file(
            "assets/characters/rig.json",
        ))
        .unwrap();
        let mut out = Vec::new();
        for (body, b) in rig["bodies"].as_object().unwrap() {
            let mut stages: Vec<(String, f64)> = vec![(
                b["stage"].as_str().unwrap_or("").to_string(),
                b["pelvisScale"].as_f64().unwrap(),
            )];
            for (st, s) in b["stages"].as_object().unwrap() {
                stages.push((st.clone(), s["pelvisScale"].as_f64().unwrap()));
            }
            for (st, l) in stages {
                if st != "baby" {
                    out.push((format!("{body} {st}"), l));
                }
            }
        }
        out
    }

    #[test]
    fn every_stage_keeps_its_feet_on_the_ground_up_to_game_speed_3() {
        let sp = speeds();
        let speed_of = |k: &str| sp.get(k).copied();
        let walk = crate::doors::PACE;
        let mut worst = 0.0f64;
        for (who, l) in legs() {
            let row: Vec<f64> = (1..=4)
                .map(|s| gait_slide(walk * PLAYBACK_RATE[s], l, &speed_of))
                .collect();
            let _ = (&who, FASTEST);
            for x in &row[..3] {
                worst = worst.max(*x);
            }
        }
        assert!(worst < 1e-6, "foot slide: {worst}");
    }

    #[test]
    fn a_childs_run_takes_more_strides_a_second_than_a_grown_ups_and_no_more_than_it_needs_at_speed_3()
     {
        let sp = speeds();
        let speed_of = |k: &str| sp.get(k).copied();
        let child = legs()
            .into_iter()
            .filter(|(w, _)| w.ends_with("child"))
            .map(|(_, l)| l)
            .fold(f64::INFINITY, f64::min);
        let (gear, rate) = gait_for(crate::doors::PACE * PLAYBACK_RATE[3], child, -1, &speed_of);
        assert_eq!(gear, 2);
        assert!(rate > RUN_MAX_RATE);
        // (The cap scales as the square root of the legs: under 5.5 strides a second on the shortest.)
        assert!(gait_for(1000.0, child, 2, &speed_of).1 < 5.5);
        assert_eq!(gait_for(1000.0, 1.1, 2, &speed_of).1, RUN_MAX_RATE);
    }
}
