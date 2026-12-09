//! The tests' shared fixtures: a cypress family to write and read back, and whether a mesh is closed.

use artkit::mesh::{Mesh, edge};
use std::collections::BTreeMap;

pub mod cypress;

/// Whether every edge of the mesh has two faces that run it opposite ways: a closed surface, wound one way.
pub fn closed(mesh: &Mesh) -> bool {
    let mut runs: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for f in 0..mesh.faces.len() {
        let c = mesh.corners(f);
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let e = runs.entry(edge(a, b)).or_default();
            if a < b {
                e.0 += 1;
            } else {
                e.1 += 1;
            }
        }
    }
    !runs.is_empty() && runs.values().all(|&r| r == (1, 1))
}
