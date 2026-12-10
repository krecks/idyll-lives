//! What the plan says at a point: rooms, runs, diagonals, edges' looks and heights.

use super::*;

impl<'w> Build<'w> {
    pub(super) fn room(&self, x: f64, z: f64) -> f64 {
        if x >= 0.0 && z >= 0.0 && x < self.w && z < self.d {
            self.world
                .rooms
                .get((z * self.w + x) as usize)
                .copied()
                .unwrap_or(0) as f64
        } else {
            0.0
        }
    }

    pub(super) fn in_view(&self, x: f64, z: f64) -> bool {
        self.view
            .is_none_or(|v| x >= v.x && z >= v.z && x < v.x + v.w && z < v.z + v.d)
    }

    pub(super) fn diagonal(&self, x: f64, z: f64) -> Option<&'w DiagonalWall> {
        if !(x >= 0.0 && z >= 0.0 && x < self.w && z < self.d) {
            return None;
        }
        let k = (z * self.w + x) as i64;
        self.diag_at
            .get(&k)
            .copied()
            .or_else(|| self.standing_at.as_ref().and_then(|m| m.get(&k).copied()))
    }

    /// Room at a world point (the half of a split tile it lies in).
    pub(super) fn room_p(&self, px: f64, pz: f64) -> f64 {
        let (x, z) = (px.floor(), pz.floor());
        match self.diagonal(x, z) {
            Some(d) => d.rooms[half_at(d.axis, px - x, pz - z)],
            None => self.room(x, z),
        }
    }

    /// Diagonal walls ending at grid corner (x, z), with their unit direction away from it.
    pub(super) fn diagonals_at(&self, x: f64, z: f64) -> Vec<(&'w DiagonalWall, P2)> {
        let mut out = Vec::new();
        let mut add = |tx: f64, tz: f64, axis: DiagDir, dx: f64, dz: f64| {
            if let Some(d) = self.diagonal(tx, tz)
                && d.axis == axis
            {
                out.push((d, [dx * SQRT1_2, dz * SQRT1_2]));
            }
        };
        add(x, z, DiagDir::Dp, 1.0, 1.0);
        add(x - 1.0, z - 1.0, DiagDir::Dp, -1.0, -1.0);
        add(x - 1.0, z, DiagDir::Dn, -1.0, 1.0);
        add(x, z - 1.0, DiagDir::Dn, 1.0, -1.0);
        out
    }

    pub(super) fn diagonal_at_node(&self, x: f64, z: f64) -> bool {
        !self.diagonals_at(x, z).is_empty()
    }

    /// Whether a wall stands on an edge and is drawn here (a preview's own, not one standing round it).
    pub(super) fn drawn(&self, axis: Axis, x: f64, z: f64) -> bool {
        self.own
            .as_ref()
            .unwrap_or(&self.edges)
            .get(axis, x, z)
            .is_some()
            && self.edges.get(axis, x, z).is_some()
    }

    pub(super) fn look_of(&self, axis: Axis, x: f64, z: f64) -> Look {
        self.looks
            .get(&key3(axis, x, z))
            .copied()
            .unwrap_or_default()
    }

    /// A door's top on an edge (m): the player's, else the usual.
    pub(super) fn door_head(&self, axis: Axis, x: f64, z: f64) -> f64 {
        self.look_of(axis, x, z)
            .head
            .map_or(DOOR_HEIGHT, |h| h / 100.0)
    }

    /// A window on an edge: its style, with the player's sill and top.
    pub(super) fn window_of(&self, axis: Axis, x: f64, z: f64) -> WindowSpec {
        let l = self.look_of(axis, x, z);
        let mut spec = self.planner.window_spec(l.style);
        if let Some(s) = l.sill {
            spec.sill = s / 100.0;
        }
        if let Some(h) = l.head {
            spec.head = h / 100.0;
        }
        spec
    }

    /// The next edge along the line, and whether the node between is clear.
    fn along(&self, axis: Axis, x: f64, z: f64, step: f64) -> (f64, f64, bool) {
        let (nx, nz) = if axis == Axis::H {
            (x + step, z)
        } else {
            (x, z + step)
        };
        let (px, pz) = if axis == Axis::H {
            (if step > 0.0 { x + 1.0 } else { x }, z)
        } else {
            (x, if step > 0.0 { z + 1.0 } else { z })
        };
        let crossed = if axis == Axis::H {
            self.edges
                .get(Axis::V, px, pz)
                .or(self.edges.get(Axis::V, px, pz - 1.0))
        } else {
            self.edges
                .get(Axis::H, px, pz)
                .or(self.edges.get(Axis::H, px - 1.0, pz))
        };
        (nx, nz, crossed.is_none() && !self.diagonal_at_node(px, pz))
    }

    /// Two edges make one opening: the same kind, style and size, nothing crossing between.
    fn joins(&self, axis: Axis, x: f64, z: f64, step: f64) -> bool {
        let kind = self.edges.get(axis, x, z);
        if kind != Some(EdgeKind::Door) && kind != Some(EdgeKind::Window) {
            return false;
        }
        let (nx, nz, open) = self.along(axis, x, z, step);
        if !open || self.edges.get(axis, nx, nz) != kind {
            return false;
        }
        let (a, b) = (self.look_of(axis, x, z), self.look_of(axis, nx, nz));
        a.style.unwrap_or(0.0) == b.style.unwrap_or(0.0) && a.sill == b.sill && a.head == b.head
    }

    /// The run an opening belongs to (windows: as long as they go; doors: in pairs).
    pub(super) fn run_of(&self, axis: Axis, x: f64, z: f64) -> Run {
        let pos = if axis == Axis::H { x } else { z };
        let mut start = pos;
        let (mut cx, mut cz) = (x, z);
        while self.joins(axis, cx, cz, -1.0) {
            start -= 1.0;
            (cx, cz) = if axis == Axis::H {
                (cx - 1.0, cz)
            } else {
                (cx, cz - 1.0)
            };
        }
        let mut len = 1.0;
        (cx, cz) = if axis == Axis::H {
            (start, z)
        } else {
            (x, start)
        };
        while self.joins(axis, cx, cz, 1.0) {
            len += 1.0;
            (cx, cz) = if axis == Axis::H {
                (cx + 1.0, cz)
            } else {
                (cx, cz + 1.0)
            };
        }
        if self.edges.get(axis, x, z) == Some(EdgeKind::Door) {
            let pair = ((pos - start) / 2.0).floor() * 2.0;
            return Run {
                start: start + pair,
                len: 2f64.min(len - pair),
                index: pos - start - pair,
            };
        }
        Run {
            start,
            len,
            index: pos - start,
        }
    }

    /// Whether the grid node lies inside a wide window or a double door (no post there).
    pub(super) fn in_run(&self, x: f64, z: f64) -> bool {
        for axis in [Axis::H, Axis::V] {
            let (ex, ez) = if axis == Axis::H {
                (x - 1.0, z)
            } else {
                (x, z - 1.0)
            };
            if !self.joins(axis, ex, ez, 1.0) {
                continue;
            }
            let r = self.run_of(axis, ex, ez);
            if r.index < r.len - 1.0 {
                return true;
            }
        }
        false
    }

    /// The covering of one face of the wall on an edge; None where there's no wall.
    pub(super) fn face_at(&self, axis: Axis, x: f64, z: f64, side: usize) -> Option<f64> {
        self.edges.get(axis, x, z)?;
        Some(self.look_of(axis, x, z).faces.map_or(0.0, |f| f[side]))
    }

    /// How tall the wall on an edge stands (0 where there's none).
    pub(super) fn height_of(&self, axis: Axis, x: f64, z: f64) -> f64 {
        match self.edges.get(axis, x, z) {
            None => 0.0,
            Some(EdgeKind::Wall) if self.look_of(axis, x, z).form.is_some_and(|f| f != 0.0) => {
                HALF_WALL_HEIGHT
            }
            Some(_) => WALL_HEIGHT,
        }
    }

    pub(super) fn room_wall(&self, r: f64) -> &'static str {
        let kind = self
            .kinds
            .get(&(r as i64))
            .copied()
            .unwrap_or(RoomKind::Living);
        pick(
            room_walls(kind),
            self.scheme.seed_x + r,
            self.scheme.seed_z,
            11.0 + r,
        )
    }

    /// Looking along which directions this edge hides the room behind it.
    pub(super) fn edge_mask(&self, axis: Axis, x: f64, z: f64) -> u32 {
        let bit = |r: f64, b: u32| if r != 0.0 { b } else { 0 };
        if axis == Axis::H {
            bit(self.room_p(x + 0.5, z + 0.25), LOOK::PosZ)
                | bit(self.room_p(x + 0.5, z - 0.25), LOOK::NegZ)
        } else {
            bit(self.room_p(x + 0.25, z + 0.5), LOOK::PosX)
                | bit(self.room_p(x - 0.25, z + 0.5), LOOK::NegX)
        }
    }
}
