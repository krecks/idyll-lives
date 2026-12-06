//! Heel strike timing: a port of web/src/audio/footsteps.ts:29-63 (W0-094).

use crate::audio_catalog::STEPS;

/// A walker: when its last step was started for (the frames' clock, s), and on which look it was last seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walker {
    pub stepped: f64,
    pub seen: f64,
}

/// The next heel strike: in how many seconds, and which foot (0 left, 1 right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    pub r#in: f64,
    pub foot: u8,
}

/// A step to start: when (the frames' clock, s) and which foot (0 left, 1 right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepDue {
    pub when: f64,
    pub foot: u8,
}

/// Seconds until the next heel strike of a stride at `phase` (0..1) going `rate` cycles a second, and which foot
/// (0 left, 1 right), if it comes within `horizon` s; None if not (or the stride stands still).
#[allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_range_contains)]
pub fn next_strike(phase: f64, rate: f64, horizon: f64) -> Option<Strike> {
    // Written as negated comparisons so that NaN falls out, as in the TS.
    if !(rate > 0.0) || !(phase >= 0.0 && phase < 1.0) {
        return None;
    }
    let right = phase < 0.5;
    let wait = ((if right { 0.5 } else { 1.0 }) - phase) / rate;
    if wait <= horizon {
        Some(Strike {
            r#in: wait,
            foot: if right { 1 } else { 0 },
        })
    } else {
        None
    }
}

/// A look at a walker, `phase` through its stride at time `t` (s) and going `rate` cycles a second: the step to
/// start now, if a heel strikes within `horizon` s (before the next look: when, and which foot). One step a strike
/// (the same strike can be due on two looks), and never two of a walker's closer than `STEPS.apart` (a sprint in a
/// sped-up game is not a rattle). `horizon` defaults to `STEPS.ahead` in the TS.
pub fn step_due(
    w: &mut Walker,
    phase: f64,
    rate: f64,
    t: f64,
    horizon: Option<f64>,
) -> Option<StepDue> {
    let horizon = horizon.unwrap_or(STEPS.ahead);
    let due = next_strike(phase, rate, horizon)?;
    if t + due.r#in - w.stepped < STEPS.apart {
        return None;
    }
    w.stepped = t + due.r#in;
    Some(StepDue {
        when: w.stepped,
        foot: due.foot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // not ported: footsteps "what is underfoot" cases need audio/surfaces.ts (`Ground`), not in wave 0.

    #[test]
    fn levels_tiles_in_shoes_the_loudest_bare_feet_under_shoes() {
        for s in crate::audio_kinds::SURFACES {
            assert!(STEPS.level_of(s, "bare") < STEPS.level_of(s, "shoe"));
            assert!(STEPS.level_of(s, "shoe") <= STEPS.level_of("tile", "shoe"));
        }
    }

    #[test]
    fn the_next_heel_strike() {
        let a = next_strike(0.4, 2.0, 0.18).unwrap();
        assert!((a.r#in - 0.05).abs() < 0.5e-9 && a.foot == 1);
        let b = next_strike(0.9, 2.0, 0.18).unwrap();
        assert!((b.r#in - 0.05).abs() < 0.5e-9 && b.foot == 0);
        assert_eq!(next_strike(0.1, 2.0, 0.18), None);
        assert_eq!(next_strike(0.4, 0.0, 0.18), None);
        assert_eq!(next_strike(f64::NAN, 2.0, 0.18), None);
    }

    fn walk(seconds: f64, span: f64) -> Vec<StepDue> {
        let start = 0.13;
        let mut steps = Vec::new();
        let mut seed = 7.0_f64;
        let mut r = || {
            seed = (seed * 16807.0) % 2147483647.0;
            seed / 2147483647.0
        };
        let mut w = Walker {
            stepped: -1.0,
            seen: 0.0,
        };
        let mut t = 0.1;
        while t < span {
            let phase = (start + t / seconds) % 1.0;
            if let Some(d) = step_due(&mut w, phase, 1.0 / seconds, t, None) {
                steps.push(d);
            }
            t += 0.1 + 0.035 * r();
        }
        steps
    }

    #[test]
    fn at_a_walk_one_step_a_heel_strike() {
        let seconds = 1.1;
        let steps = walk(seconds, 11.0);
        assert!(steps.len() >= 19 && steps.len() <= 20);
        for (i, s) in steps.iter().enumerate() {
            let at = (0.13 + s.when / seconds) % 1.0;
            let off = (at - 0.5).abs().min(at).min(1.0 - at) * seconds;
            assert!(off < 0.001);
            assert_eq!(s.foot, if (at - 0.5).abs() < 0.01 { 1 } else { 0 });
            if i > 0 {
                assert!((s.when - steps[i - 1].when - seconds / 2.0).abs() < 0.5e-3);
                assert_ne!(s.foot, steps[i - 1].foot);
            }
        }
    }

    #[test]
    fn at_a_run_every_strike_never_closer_than_a_rattle() {
        let steps = walk(0.5, 6.0);
        assert!(steps.len() >= 21);
        for i in 1..steps.len() {
            assert!(steps[i].when - steps[i - 1].when >= STEPS.apart);
        }
        let sprint = walk(0.2, 4.0);
        for i in 1..sprint.len() {
            assert!(sprint[i].when - sprint[i - 1].when >= STEPS.apart);
        }
        assert!(sprint.len() as f64 <= (4.0 / STEPS.apart).ceil());
    }
}
