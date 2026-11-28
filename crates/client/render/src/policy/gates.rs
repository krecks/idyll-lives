//! Gates swinging (`render/pc/fences.ts` `swingGate`, `regroundGates`). Today a leaf's vertices are written into
//! the town's one fence mesh; here each leaf and each gate post is an instance (RUST-PLAN.md 6.5 row 14: the gate's
//! angle per instance), so a swing writes the leaf's one row and nothing else. The fences' bounds are made once round
//! every leaf standing open either way; a land stroke under the gates lifts each leaf and post by the ground's
//! change, in place (a post two gates share once), an open leaf still as far open, the bounds grown to hold them.
//!
//! The leaf's mesh is its vertices shut, in game space as built (`shared/fences.ts` `GateLeaf.rest`, S-06's port);
//! its row turns them about the hinge and lifts them: the same positions `swungGate` writes.

use super::Aabb;

/// How far a leaf's corner swinging may stand past its box shut and open (m).
pub const SWING_PAD: f64 = 0.05;

/// A gate's leaf (`GateLeaf`): along x (`h`) or z, its gateway's middle and its hinge (x, z), the way from hinge to
/// latch (unit x, z), its box shut as built, the ground under it now (m), its posts (in `Gates::posts`) and its row.
#[derive(Clone, Debug)]
pub struct Leaf {
    pub h: bool,
    pub centre: [f64; 2],
    pub hinge: [f64; 2],
    pub along: [f64; 2],
    pub rest: Aabb,
    pub y: f64,
    pub posts: Vec<usize>,
    pub row: u32,
    /// How far open (0 shut, 1 a quarter turn), and towards which side (+1: +z of a fence along x, +x along z).
    pub open: f64,
    pub towards: f64,
    /// The ground under it when built (its rest's), so `y - built` is how far it was lifted.
    built: f64,
}

/// A gate's post (`GatePost`): its corner, the ground under it now, its box as built, its row; lifted by `y - built`.
#[derive(Clone, Copy, Debug)]
pub struct Post {
    pub x: f64,
    pub z: f64,
    pub y: f64,
    pub rest: Aabb,
    pub row: u32,
    built: f64,
}

impl Post {
    pub fn new(x: f64, z: f64, y: f64, rest: Aabb, row: u32) -> Post {
        Post {
            x,
            z,
            y,
            rest,
            row,
            built: y,
        }
    }

    /// Its row's transform: lifted as the ground moved.
    pub fn rows(&self) -> [[f32; 4]; 3] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, (self.y - self.built) as f32],
            [0.0, 0.0, 1.0, 0.0],
        ]
    }
}

impl Leaf {
    pub fn new(
        h: bool,
        centre: [f64; 2],
        hinge: [f64; 2],
        along: [f64; 2],
        rest: Aabb,
        y: f64,
        row: u32,
    ) -> Leaf {
        Leaf {
            h,
            centre,
            hinge,
            along,
            rest,
            y,
            posts: Vec::new(),
            row,
            open: 0.0,
            towards: 1.0,
            built: y,
        }
    }

    /// The leaf's turn (rad about y) `open` of the way towards `towards`.
    fn turn(&self, open: f64, towards: f64) -> f64 {
        let across = if self.h {
            [0.0, towards]
        } else {
            [towards, 0.0]
        };
        // A turn of +90 degrees takes `along` to (z, -x).
        let sign = if self.along[1] * across[0] - self.along[0] * across[1] >= 0.0 {
            1.0
        } else {
            -1.0
        };
        sign * std::f64::consts::FRAC_PI_2 * open
    }

    /// Its row's transform `open` of the way towards `towards`: turned about the hinge, lifted as the ground moved.
    pub fn rows(&self, open: f64, towards: f64) -> [[f32; 4]; 3] {
        let (s, c) = self.turn(open, towards).sin_cos();
        let [hx, hz] = self.hinge;
        // x' = hx + (x - hx) c + (z - hz) s, z' = hz - (x - hx) s + (z - hz) c.
        [
            [c as f32, 0.0, s as f32, (hx - hx * c - hz * s) as f32],
            [0.0, 1.0, 0.0, (self.y - self.built) as f32],
            [-s as f32, 0.0, c as f32, (hz + hx * s - hz * c) as f32],
        ]
    }
}

pub struct Gates {
    pub leaves: Vec<Leaf>,
    pub posts: Vec<Post>,
    /// The fences' box: the fixed fences' and every leaf open either way's.
    pub bounds: Aabb,
    /// Rows written since the renderer last took them (`take_dirty`), each with its transform.
    dirty: Vec<(u32, [[f32; 4]; 3])>,
}

impl Gates {
    /// The gates of fences whose box (shut, posts too) is `fixed`; each leaf's `posts` index `posts`.
    pub fn new(fixed: Aabb, leaves: Vec<Leaf>, posts: Vec<Post>) -> Gates {
        let mut bounds = fixed;
        for leaf in &leaves {
            for towards in [1.0, -1.0] {
                let rows = leaf.rows(1.0, towards);
                for p in leaf.rest.corners() {
                    bounds.add(super::transform(&rows, p));
                }
            }
        }
        for k in 0..3 {
            bounds.min[k] -= SWING_PAD;
            bounds.max[k] += SWING_PAD;
        }
        Gates {
            leaves,
            posts,
            bounds,
            dirty: Vec::new(),
        }
    }

    /// Turns leaf `i` `open` of the way about its hinge towards `towards`: its row alone is written.
    pub fn swing(&mut self, i: usize, open: f64, towards: f64) {
        let leaf = &mut self.leaves[i];
        leaf.open = open;
        leaf.towards = towards;
        self.dirty.push((leaf.row, leaf.rows(open, towards)));
    }

    /// The gates on the ground as it is now (`ground`, game space): each leaf and post that moved lifted, its row
    /// written, the bounds grown in y to hold them.
    pub fn reground(&mut self, ground: impl Fn(f64, f64) -> f64) {
        let (mut lo, mut hi) = (self.bounds.min[1], self.bounds.max[1]);
        for leaf in &mut self.leaves {
            let dy = ground(leaf.centre[0], leaf.centre[1]) - leaf.y;
            if dy != 0.0 {
                leaf.y += dy;
                let lift = leaf.y - leaf.built;
                lo = lo.min(leaf.rest.min[1] + lift);
                hi = hi.max(leaf.rest.max[1] + lift);
                self.dirty
                    .push((leaf.row, leaf.rows(leaf.open, leaf.towards)));
            }
            // (A post two gates share moves once: its `y` is the ground's after the first.)
            for &p in &leaf.posts {
                let post = &mut self.posts[p];
                let dp = ground(post.x, post.z) - post.y;
                if dp == 0.0 {
                    continue;
                }
                post.y += dp;
                lo = lo.min(post.rest.min[1] + post.y - post.built);
                hi = hi.max(post.rest.max[1] + post.y - post.built);
                self.dirty.push((post.row, post.rows()));
            }
        }
        self.bounds.min[1] = lo;
        self.bounds.max[1] = hi;
    }

    /// The rows written since last asked (the instance rows to send up), in order.
    pub fn take_dirty(&mut self) -> std::vec::Drain<'_, (u32, [[f32; 4]; 3])> {
        self.dirty.drain(..)
    }
}

#[cfg(test)]
mod tests {
    // `gateSwing.test.ts`: picket gates along x, their leaves, posts and boxes as `shared/fences.ts` plans them (the
    // TS's numbers, `bun -e` on `planFences`).
    use super::*;
    use crate::policy::transform;

    const fn aabb(min: [f64; 3], max: [f64; 3]) -> Aabb {
        Aabb { min, max }
    }

    /// The fences of picket gates at x = `at` (z 0) on flat ground: a leaf a gate, its two posts shared where two meet.
    fn fences(at: &[f64]) -> Gates {
        let mut posts: Vec<Post> = Vec::new();
        let mut leaves = Vec::new();
        let rows = at.len() as u32;
        for (i, &x) in at.iter().enumerate() {
            let rest = aabb([x + 0.09, 0.06, -0.04], [x + 0.91, 0.96, 0.04]);
            let mut leaf = Leaf::new(
                true,
                [x + 0.5, 0.0],
                [x + 0.08, 0.0],
                [1.0, 0.0],
                rest,
                0.0,
                i as u32,
            );
            for px in [x, x + 1.0] {
                let p = posts.iter().position(|p| p.x == px).unwrap_or_else(|| {
                    let rest = aabb([px - 0.085, 0.0, -0.085], [px + 0.085, 1.115, 0.085]);
                    posts.push(Post::new(px, 0.0, 0.0, rest, rows + posts.len() as u32));
                    posts.len() - 1
                });
                leaf.posts.push(p);
            }
            leaves.push(leaf);
        }
        let last = at[at.len() - 1];
        Gates::new(
            aabb([-0.085, 0.0, -0.085], [last + 1.085, 1.115, 0.085]),
            leaves,
            posts,
        )
    }

    /// `rows` round `b`'s corners.
    fn moved(rows: &[[f32; 4]; 3], b: &Aabb) -> Aabb {
        let mut out = Aabb::EMPTY;
        for p in b.corners() {
            out.add(transform(rows, p));
        }
        out
    }

    fn close(a: &Aabb, b: &Aabb, eps: f64) -> bool {
        (0..3).all(|k| (a.min[k] - b.min[k]).abs() < eps && (a.max[k] - b.max[k]).abs() < eps)
    }

    #[test]
    fn writes_its_leaf_alone_and_stays_in_the_fences_box() {
        let mut f = fences(&[0.0, 10.0]);
        let box_ = f.bounds;
        f.swing(1, 0.5, 1.0);
        let sent: Vec<_> = f.take_dirty().collect();
        // One row, the leaf's: nothing else moved.
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, f.leaves[1].row);
        // Where `swungGate` puts its vertices: half open round them, open either way exactly as they stand (TS).
        let leaf = &f.leaves[1];
        let half = moved(&sent[0].1, &leaf.rest);
        for p in [
            [10.068686485290527, 0.06, -0.011313805356621742],
            [10.685283660888672, 0.96, 0.6052834987640381],
        ] {
            assert!(half.contains(p), "{p:?} in {half:?}");
        }
        let open = aabb(
            [10.04, 0.06, 0.010000152513384819],
            [10.12, 0.96, 0.8299998641014099],
        );
        assert!(close(&moved(&leaf.rows(1.0, 1.0), &leaf.rest), &open, 1e-6));
        let open = aabb(
            [10.04, 0.06, -0.8299998641014099],
            [10.12, 0.96, -0.010000152513384819],
        );
        assert!(close(
            &moved(&leaf.rows(1.0, -1.0), &leaf.rest),
            &open,
            1e-6
        ));
        // The box as it was, round both leaves standing open either way.
        assert_eq!(f.bounds, box_);
        for leaf in &f.leaves {
            for towards in [1.0, -1.0] {
                for p in leaf.rest.corners() {
                    assert!(box_.contains(transform(&leaf.rows(1.0, towards), p)));
                }
            }
        }
    }

    #[test]
    fn the_land_moved_under_them_every_gate_and_post_lifted_once_an_open_one_still_open() {
        // Two gates side by side (a post between them) and one apart.
        let mut f = fences(&[0.0, 1.0, 10.0]);
        f.swing(1, 0.5, 1.0);
        f.take_dirty().for_each(drop);
        let top = f.bounds.max[1];
        let turned = f.leaves[1].rows(0.5, 1.0);
        // The land raised 1.5 m under the pair, not under the one apart.
        f.reground(|x, _| if x < 5.0 { 1.5 } else { 0.0 });
        let sent: Vec<u32> = f.take_dirty().map(|(row, _)| row).collect();
        let near_leaves = [f.leaves[0].row, f.leaves[1].row];
        let near_posts: Vec<u32> = f
            .posts
            .iter()
            .filter(|p| p.x < 5.0)
            .map(|p| p.row)
            .collect();
        let mut want: Vec<u32> = near_leaves
            .iter()
            .copied()
            .chain(near_posts.iter().copied())
            .collect();
        let mut got = sent.clone();
        want.sort();
        got.sort();
        // Each moved one sent once (the post the pair share too), the one apart not at all.
        assert_eq!(got, want);
        for leaf in &f.leaves {
            let dy = if leaf.centre[0] < 5.0 { 1.5 } else { 0.0 };
            assert_eq!(leaf.y, dy);
            assert_eq!(leaf.rows(leaf.open, leaf.towards)[1][3], dy as f32);
        }
        for p in &f.posts {
            assert_eq!(p.rows()[1][3], if p.x < 5.0 { 1.5 } else { 0.0 });
        }
        // The open leaf swings on from its new rest; the box holds the lifted ones.
        let now = f.leaves[1].rows(f.leaves[1].open, f.leaves[1].towards);
        for r in 0..3 {
            for c in 0..3 {
                assert_eq!(now[r][c], turned[r][c]);
            }
        }
        assert!(f.bounds.max[1] > top + 1.4);
        for p in f.posts.iter() {
            assert!(f.bounds.max[1] >= p.rest.max[1] + p.y);
        }
        // The same ground again: nothing to move, nothing sent.
        f.reground(|x, _| if x < 5.0 { 1.5 } else { 0.0 });
        assert_eq!(f.take_dirty().count(), 0);
    }
}
