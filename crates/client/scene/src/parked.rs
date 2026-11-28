//! Cast keys of parked rides: a port of web/src/render/shared/parked.ts (W0-075).

use std::collections::{HashMap, HashSet};

/// Where a bike left out by a place stands (its middle) and which way it faces (rad, a placement's turn).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Away {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// A parked ride as `placements` reads it (the TS's `P extends { id, x, z, home }`).
pub trait Parked {
    fn id(&self) -> i64;
    fn x(&self) -> f64;
    fn z(&self) -> f64;
    fn home(&self) -> bool;
}

/// Where each of `parked` is drawn now (its placement's x, z and turn; `home` its own): left out by a place
/// (`away`) there, wherever it's from; else at home when it's off the viewed lot and not ridden (`hidden`); else
/// not at all. For `ParkedRides.write`, and its test.
pub fn placements<'a, P: Parked>(
    parked: &'a [P],
    away: &HashMap<i64, Away>,
    hidden: &HashSet<i64>,
) -> Vec<(&'a P, Option<Away>)> {
    let mut out = Vec::new();
    for p in parked {
        if let Some(at) = away.get(&p.id()) {
            out.push((p, Some(*at)));
        } else if p.home() && !hidden.contains(&p.id()) {
            out.push((p, None));
        }
    }
    out
}

/// What a draw keyed by its copies answers (`Instances.castKey`: `castKeyOf` of its copies, kept while they are).
pub trait CastKeyed {
    fn cast_key(&self, reaches: &dyn Fn(f64, f64) -> bool, ground: f64) -> u32;
}

// TODO(port): `keyedDraws` (a WeakMap from a mesh instance to its `CastKeyed`) has no engine-free equivalent; the
// owner of the draws holds the `CastKeyed` itself when the renderer is ported.

/// The elements of a copy's matrix that say where it stands and which way (`castKeyOf`).
const KEYED: [usize; 5] = [0, 2, 12, 13, 14];

/// The copies of a draw that stand where `reaches` says (the sun's map), where they stand and which way, as a number:
/// the same while those are, however many copies there are elsewhere; 0 when none is there. The `count` copies are laid
/// out `stride` floats apart in `data`, each starting with its matrix (game space; an instanced draw's buffer:
/// `Instances.castKey`). A copy hidden (an all-zero matrix) stands nowhere.
pub fn cast_key_of(
    data: &[f32],
    count: usize,
    stride: usize,
    reaches: impl Fn(f64, f64) -> bool,
) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    let mut any = false;
    for i in 0..count {
        let o = i * stride;
        if data[o + 15] == 0.0 || !reaches(data[o + 12] as f64, data[o + 14] as f64) {
            continue;
        }
        any = true;
        for k in KEYED {
            h = (h ^ data[o + k].to_bits()).wrapping_mul(0x01000193);
        }
    }
    // (0 is kept for none there; a hash that came out 0 is 1.)
    if !any {
        0
    } else if h == 0 {
        1
    } else {
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `castKeyOf` of copies given as matrices, one after the other.
    fn cast_key(copies: &[[f32; 16]], reaches: impl Fn(f64, f64) -> bool) -> u32 {
        let data: Vec<f32> = copies.iter().flatten().copied().collect();
        cast_key_of(&data, copies.len(), 16, reaches)
    }

    #[test]
    fn only_the_copies_standing_where_they_reach_the_map_count() {
        let at = |x: f32, yaw: f32| -> [f32; 16] {
            [
                yaw.cos(),
                0.0,
                -yaw.sin(),
                0.0,
                0.0,
                1.0,
                0.0,
                0.0,
                yaw.sin(),
                0.0,
                yaw.cos(),
                0.0,
                x,
                0.0,
                5.0,
                1.0,
            ]
        };
        let reaches = |x: f64, _z: f64| x < 50.0;
        let here = cast_key(&[at(10.0, 0.0), at(200.0, 0.0)], reaches);
        assert_eq!(cast_key(&[at(10.0, 0.0)], reaches), here);
        assert_eq!(
            cast_key(&[at(10.0, 0.0), at(300.0, 0.0), at(400.0, 0.0)], reaches),
            here
        );
        assert_ne!(cast_key(&[at(200.0, 0.0)], reaches), here);
        assert_ne!(cast_key(&[at(11.0, 0.0), at(200.0, 0.0)], reaches), here);
        assert_ne!(cast_key(&[at(10.0, 1.0), at(200.0, 0.0)], reaches), here);
        assert_eq!(cast_key(&[at(200.0, 0.0)], |x, _| x < 0.0), 0);
    }

    #[test]
    fn a_stream_beside_the_matrix_counts_as_without_it_and_a_hidden_copy_stands_nowhere() {
        let at = |x: f32| -> [f32; 16] {
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, 0.0, 5.0, 1.0,
            ]
        };
        let reaches = |x: f64, _z: f64| x < 50.0;
        let strided = |copies: &[[f32; 16]]| -> Vec<f32> {
            copies
                .iter()
                .flat_map(|m| m.iter().copied().chain([0.2, 0.4, 0.6, 1.0]))
                .collect()
        };
        let want = cast_key(&[at(10.0)], reaches);
        assert_eq!(
            cast_key_of(&strided(&[at(10.0), at(200.0)]), 2, 20, reaches),
            want
        );
        assert_eq!(
            cast_key_of(&strided(&[at(10.0), [0.0; 16]]), 2, 20, |_, _| true),
            want
        );
    }

    struct P {
        id: i64,
        x: f64,
        z: f64,
        home: bool,
    }
    impl Parked for P {
        fn id(&self) -> i64 {
            self.id
        }
        fn x(&self) -> f64 {
            self.x
        }
        fn z(&self) -> f64 {
            self.z
        }
        fn home(&self) -> bool {
            self.home
        }
    }

    #[test]
    fn placements_left_out_drawn_there_else_at_home_when_not_hidden() {
        let list = [
            P {
                id: 1,
                x: 0.0,
                z: 0.0,
                home: true,
            },
            P {
                id: 2,
                x: 5.0,
                z: 5.0,
                home: false,
            },
            P {
                id: 3,
                x: 9.0,
                z: 9.0,
                home: true,
            },
        ];
        let away = HashMap::from([(
            2,
            Away {
                x: 40.0,
                z: 40.0,
                yaw: 1.0,
            },
        )]);
        let hidden = HashSet::from([2, 3]);
        let drawn: Vec<(i64, Option<f64>)> = placements(&list, &away, &hidden)
            .into_iter()
            .map(|(p, at)| (p.id, at.map(|a| a.x)))
            .collect();
        assert_eq!(drawn, vec![(1, None), (2, Some(40.0))]);
        assert_eq!((list[0].x(), list[0].z()), (0.0, 0.0));
    }
}
