//! Which lamps cast shadows: a port of web/src/render/shared/lampShadows.ts (W0-055).

/// Which lamps cast shadows (engine-neutral; `pc/lampShadows.ts` draws them): the few nearest what the camera
/// looks at, each keeping its place until another is clearly nearer, so the choice doesn't flip while the camera
/// rests between two lamps.
///
/// Marks in `want` the `count` lamps nearest the camera's target: `distance[i]` is lamp i's (m; `INFINITY` for one
/// that can't cast now), counted as `keep` of itself (under 1) for a lamp that casts already (`casting[i]`).
/// Returns whether any is wanted. No allocations (once `want` has the room).
pub fn pick_casters(
    distance: &[f64],
    casting: &[bool],
    count: usize,
    keep: f64,
    want: &mut Vec<bool>,
) -> bool {
    let n = distance.len();
    if want.len() < n {
        want.resize(n, false);
    }
    for w in want.iter_mut().take(n) {
        *w = false;
    }
    let reach = |i: usize| {
        if casting[i] {
            distance[i] * keep
        } else {
            distance[i]
        }
    };
    let mut any = false;
    for _ in 0..count {
        let mut best: Option<usize> = None;
        for i in 0..n {
            if want[i] || !(distance[i] < f64::INFINITY) {
                continue;
            }
            if best.is_none_or(|b| reach(i) < reach(b)) {
                best = Some(i);
            }
        }
        let Some(best) = best else { break };
        want[best] = true;
        any = true;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    const INF: f64 = f64::INFINITY;

    fn pick(distance: &[f64], casting: &[bool], count: usize, keep: f64) -> (bool, Vec<bool>) {
        let mut want = Vec::new();
        let any = pick_casters(distance, casting, count, keep, &mut want);
        (any, want)
    }

    #[test]
    fn the_nearest_the_camera_looks_at_as_many_as_the_preset_has() {
        let f = [false; 4];
        let d = [5.0, 1.0, 3.0, 9.0];
        assert_eq!(pick(&d, &f, 2, 0.7), (true, vec![false, true, true, false]));
        assert_eq!(pick(&d, &f, 4, 0.7).1, vec![true, true, true, true]);
        assert_eq!(
            pick(&d, &f, 0, 0.7),
            (false, vec![false, false, false, false])
        );
    }

    #[test]
    fn a_lamp_that_cannot_cast_now_is_never_chosen_however_few_there_are() {
        assert_eq!(
            pick(&[INF, 4.0, INF], &[false; 3], 2, 0.7),
            (true, vec![false, true, false])
        );
        assert_eq!(
            pick(&[INF, INF], &[true, false], 2, 0.7),
            (false, vec![false, false])
        );
    }

    #[test]
    fn a_lamp_that_casts_keeps_its_place_until_another_is_clearly_nearer() {
        assert_eq!(
            pick(&[3.0, 2.5], &[true, false], 1, 0.7).1,
            vec![true, false]
        );
        assert_eq!(
            pick(&[3.0, 2.0], &[true, false], 1, 0.7).1,
            vec![false, true]
        );
        assert_eq!(
            pick(&[3.0, 2.5], &[true, false], 1, 1.0).1,
            vec![false, true]
        );
    }

    // not ported: lampShadows.test.ts "lamps that light the room cast; ..." needs `lampCasts` (shared/house.ts).
}
