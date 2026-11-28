//! An instanced draw's world box (`render/pc/instancing.ts` `Instances`): round every copy, following its parent
//! when it moves and the copies when they change, and not worked out again in a frame where neither did (PlayCanvas
//! did it every frame for a custom box: 0.19 ms a frame on Low with its woods in squares). The region spheres and
//! the CPU's bundle test (`gpu::cull::View::touches`) take it.

use super::{Aabb, transform};

pub struct InstanceBox {
    /// The mesh's own box.
    mesh: Aabb,
    /// The copies' transforms (under the parent), how many are drawn, which are hidden.
    rows: Vec<[[f32; 4]; 3]>,
    hidden: Vec<bool>,
    count: usize,
    /// The parent's transform (game space) and its version (bumped when it moves).
    parent: [[f32; 4]; 3],
    parent_ver: u64,
    /// Round the copies under the parent (worked out at `update`), and the world box with the version it is for.
    local: Aabb,
    world: Aabb,
    world_ver: Option<u64>,
    /// World boxes worked out (what the TS test spies on).
    pub computed: u32,
}

const IDENTITY: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

impl InstanceBox {
    pub fn new(mesh: Aabb, capacity: usize) -> InstanceBox {
        InstanceBox {
            mesh,
            rows: vec![IDENTITY; capacity],
            hidden: vec![false; capacity],
            count: 0,
            parent: IDENTITY,
            parent_ver: 0,
            local: Aabb {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            world: Aabb {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            world_ver: None,
            computed: 0,
        }
    }

    pub fn set_count(&mut self, n: usize) {
        if n > self.rows.len() {
            self.rows.resize(n, IDENTITY);
            self.hidden.resize(n, false);
        }
        self.count = n;
    }

    pub fn set_rows(&mut self, i: usize, rows: [[f32; 4]; 3]) {
        self.rows[i] = rows;
    }

    pub fn set_hidden(&mut self, i: usize, hidden: bool) {
        self.hidden[i] = hidden;
    }

    /// The parent moved.
    pub fn set_parent(&mut self, rows: [[f32; 4]; 3]) {
        if rows != self.parent {
            self.parent = rows;
            self.parent_ver += 1;
        }
    }

    /// The copies were written: their box again (unless `bounds` is false: copies that stay about where they were).
    pub fn update(&mut self, bounds: bool) {
        if !bounds || self.count == 0 {
            return;
        }
        let mut b = Aabb::EMPTY;
        for i in (0..self.count).filter(|&i| !self.hidden[i]) {
            for p in self.mesh.corners() {
                b.add(transform(&self.rows[i], p));
            }
        }
        // (Every copy hidden: nothing to see, nowhere.)
        if b.min[0] > b.max[0] {
            b = Aabb {
                min: [0.0; 3],
                max: [0.0; 3],
            };
        }
        self.local = b;
        self.world_ver = None;
    }

    /// The box round every copy in game space: worked out again only when the copies' box or the parent changed.
    pub fn aabb(&mut self) -> Aabb {
        if self.world_ver != Some(self.parent_ver) {
            let mut w = Aabb::EMPTY;
            for p in self.local.corners() {
                w.add(transform(&self.parent, p));
            }
            self.world = w;
            self.world_ver = Some(self.parent_ver);
            self.computed += 1;
        }
        self.world
    }
}

#[cfg(test)]
mod tests {
    // `instancesBox.test.ts`: a unit box (−0.5..0.5).
    use super::*;

    const UNIT: Aabb = Aabb {
        min: [-0.5; 3],
        max: [0.5; 3],
    };

    fn at(x: f32, z: f32) -> [[f32; 4]; 3] {
        [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, z]]
    }

    fn pair(b: Aabb) -> [[f64; 3]; 2] {
        [b.min, b.max]
    }

    #[test]
    fn round_every_copy_and_after_the_parent_or_a_copy_moves() {
        let mut d = InstanceBox::new(UNIT, 2);
        d.set_count(2);
        d.set_rows(0, at(0.0, 0.0));
        d.set_rows(1, at(10.0, 4.0));
        d.update(true);
        assert_eq!(pair(d.aabb()), [[-0.5, -0.5, -0.5], [10.5, 0.5, 4.5]]);
        d.set_parent(at(100.0, 0.0));
        assert_eq!(pair(d.aabb()), [[99.5, -0.5, -0.5], [110.5, 0.5, 4.5]]);
        d.set_rows(1, at(2.0, 0.0));
        d.update(true);
        assert_eq!(pair(d.aabb()), [[99.5, -0.5, -0.5], [102.5, 0.5, 0.5]]);
    }

    #[test]
    fn not_worked_out_again_while_nothing_moves() {
        let mut d = InstanceBox::new(UNIT, 1);
        d.set_count(1);
        d.set_rows(0, at(3.0, 3.0));
        d.update(true);
        let before = d.computed;
        for _ in 0..10 {
            d.aabb();
        }
        assert_eq!(d.computed - before, 1);
        d.set_parent(at(1.0, 0.0));
        d.aabb();
        d.aabb();
        assert_eq!(d.computed - before, 2);
    }
}
