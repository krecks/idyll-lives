//! The edges of a storey (walls, doors, windows) by kind, and what each is.

use super::*;

/// What stands on a grid edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EdgeKind {
    Wall,
    Door,
    Window,
}

pub(super) fn kind_of(k: DoorOrWindow) -> EdgeKind {
    match k {
        DoorOrWindow::Door => EdgeKind::Door,
        DoorOrWindow::Window => EdgeKind::Window,
    }
}

/// Wall edges of the lot: `h` edges run along x at a grid line z, `v` edges along z (in the order first set).
pub(super) struct Edges {
    stride: i64,
    h: Ordered<i64, (f64, f64, EdgeKind)>,
    v: Ordered<i64, (f64, f64, EdgeKind)>,
}

impl Edges {
    pub(super) fn new(stride: f64) -> Edges {
        Edges {
            stride: stride as i64,
            h: Ordered::default(),
            v: Ordered::default(),
        }
    }
    fn key(&self, x: f64, z: f64) -> i64 {
        (z as i64 + 2) * self.stride + x as i64 + 2
    }
    pub(super) fn set(&mut self, axis: Axis, x: f64, z: f64, kind: EdgeKind) {
        let k = self.key(x, z);
        match axis {
            Axis::H => self.h.set(k, (x, z, kind)),
            Axis::V => self.v.set(k, (x, z, kind)),
        }
    }
    pub(super) fn get(&self, axis: Axis, x: f64, z: f64) -> Option<EdgeKind> {
        let k = self.key(x, z);
        match axis {
            Axis::H => self.h.get(&k),
            Axis::V => self.v.get(&k),
        }
        .map(|e| e.2)
    }
    pub(super) fn all(&self, axis: Axis) -> Vec<(f64, f64, EdgeKind)> {
        match axis {
            Axis::H => &self.h,
            Axis::V => &self.v,
        }
        .items
        .iter()
        .map(|(_, e)| *e)
        .collect()
    }
}
