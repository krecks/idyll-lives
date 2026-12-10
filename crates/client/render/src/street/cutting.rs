//! Meshes drawn whole or a square at a time, and which squares are in view.

use super::*;

/// Meshes drawn whole or a square at a time (`cut`): the instances of each, the squares' spheres as drawn, and which
/// is shown now. Out of whole, a column of a mesh's squares (the same x, one run of its indices) is drawn as one where
/// every square of it is in view: the same triangles in the same order, a draw where there were up to four.
#[derive(Default)]
pub(super) struct Cut {
    pub(super) wholes: Vec<u32>,
    pub(super) squares: Vec<u32>,
    pub(super) spheres: Vec<[f32; 4]>,
    pub(super) joined: bool,
    /// Each column's instance and its squares (a range of `squares`), and which are drawn now.
    pub(super) columns: Vec<(u32, std::ops::Range<usize>)>,
    pub(super) col_on: Vec<bool>,
}

/// Whether sphere `s` is in the view with `planes` (None: none drawn yet), or less than `slack` out of it.
fn in_view(planes: Option<&[[f32; 4]; 6]>, slack: f32, s: &[f32; 4]) -> bool {
    let at = |p: &[f32; 4]| p[0] * s[0] + p[1] * s[1] + p[2] * s[2] + p[3] + s[3];
    planes.is_some_and(|planes| planes.iter().all(|p| at(p) >= -slack))
}

impl Cut {
    /// Whether to draw whole in the view with `planes` (None: none drawn yet): `share` of the squares (1: every one)
    /// are in it, counting, once whole, those less than `JOIN_SLACK` out of it too.
    pub(super) fn whole(&self, planes: Option<&[[f32; 4]; 6]>, share: f32) -> bool {
        let slack = if self.joined { JOIN_SLACK } else { 0.0 };
        let seen = self
            .spheres
            .iter()
            .filter(|s| in_view(planes, slack, s))
            .count();
        seen > 0 && seen as f32 >= self.spheres.len() as f32 * share
    }

    /// Whole, or column by column and square by square, for the view with `planes`. Whether that changed.
    pub(super) fn choose(&mut self, planes: Option<&[[f32; 4]; 6]>, share: f32) -> bool {
        let joined = self.whole(planes, share);
        let cols: Vec<bool> = if joined {
            self.col_on.clone()
        } else {
            (self.columns.iter().zip(&self.col_on))
                .map(|((_, r), on)| {
                    let slack = if *on { JOIN_SLACK } else { 0.0 };
                    self.spheres[r.clone()]
                        .iter()
                        .all(|s| in_view(planes, slack, s))
                })
                .collect()
        };
        let changed = joined != self.joined || cols != self.col_on;
        (self.joined, self.col_on) = (joined, cols);
        changed
    }

    /// The instances hidden and those shown as chosen, and each square's `flags::IN_RUN` (its column drawn for the
    /// cameras: the square, shown, only casts, and the column casts nothing).
    pub(super) fn split(&self) -> (Vec<u32>, Vec<u32>, Vec<(u32, bool)>) {
        let mut runs: Vec<(u32, bool)> = self.squares.iter().map(|id| (*id, false)).collect();
        if self.joined {
            let cols = self.columns.iter().map(|c| c.0);
            let hidden = self.squares.iter().copied().chain(cols).collect();
            return (hidden, self.wholes.clone(), runs);
        }
        let (mut hidden, mut shown) = (self.wholes.clone(), self.squares.clone());
        for ((id, r), on) in self.columns.iter().zip(&self.col_on) {
            if *on {
                shown.push(*id);
                runs[r.clone()].iter_mut().for_each(|s| s.1 = true);
            } else {
                hidden.push(*id);
            }
        }
        (hidden, shown, runs)
    }

    /// As chosen (the same triangles: `Lot::side_swap`).
    pub(super) fn set(&self, lot: &mut Lot) {
        let (hidden, shown, runs) = self.split();
        lot.side_swap(&hidden, &shown);
        lot.side_flags(runs, flags::IN_RUN);
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &u32> {
        self.wholes
            .iter()
            .chain(&self.squares)
            .chain(self.columns.iter().map(|c| &c.0))
    }
}
