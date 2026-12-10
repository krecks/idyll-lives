//! The posts where walls meet, square and mitred.

use super::*;

impl<'w> Build<'w> {
    /// The post at grid node (x, z), where walls meet or end: it fills the corner and shows the wall ends.
    pub(super) fn post(&mut self, x: f64, z: f64) {
        let hl = self.edges.get(Axis::H, x - 1.0, z);
        let hr = self.edges.get(Axis::H, x, z);
        let vd = self.edges.get(Axis::V, x, z - 1.0);
        let vu = self.edges.get(Axis::V, x, z);
        if hl.is_none() && hr.is_none() && vd.is_none() && vu.is_none() {
            return;
        }
        if self.own.is_some()
            && !self.drawn(Axis::H, x - 1.0, z)
            && !self.drawn(Axis::H, x, z)
            && !self.drawn(Axis::V, x, z - 1.0)
            && !self.drawn(Axis::V, x, z)
        {
            return;
        }
        if self.diagonal_at_node(x, z) || self.in_run(x, z) {
            return;
        }
        let (mut mask_h, mut mask_v) = (LOOK::All, LOOK::All);
        if hl.is_some() {
            mask_h &= self.edge_mask(Axis::H, x - 1.0, z);
        }
        if hr.is_some() {
            mask_h &= self.edge_mask(Axis::H, x, z);
        }
        if vd.is_some() {
            mask_v &= self.edge_mask(Axis::V, x, z - 1.0);
        }
        if vu.is_some() {
            mask_v &= self.edge_mask(Axis::V, x, z);
        }
        self.wall_geos(|g| {
            g.cutting(Cut::Clamp, mask_h, mask_v);
        });
        let top = self
            .height_of(Axis::H, x - 1.0, z)
            .max(self.height_of(Axis::H, x, z))
            .max(self.height_of(Axis::V, x, z - 1.0))
            .max(self.height_of(Axis::V, x, z));
        self.wall_geos(|g| {
            g.sink_under(Some(top), CHAMFER);
        });
        let joined = format!(
            "{} {} {} {}",
            if hr.is_some() { "px" } else { "" },
            if hl.is_some() { "nx" } else { "" },
            if vu.is_some() { "pz" } else { "" },
            if vd.is_some() { "nz" } else { "" }
        );
        let q = |b: &Self, dx: f64, dz: f64| b.room_p(x + dx * 0.25, z + dz * 0.25);
        // Its sides round from -z, and the quadrants either side of each.
        let sides: [(&str, Option<EdgeKind>, [f64; 2]); 4] = [
            ("nz", vd, [q(self, -1.0, -1.0), q(self, 1.0, -1.0)]),
            ("px", hr, [q(self, 1.0, -1.0), q(self, 1.0, 1.0)]),
            ("pz", vu, [q(self, 1.0, 1.0), q(self, -1.0, 1.0)]),
            ("nx", hl, [q(self, -1.0, 1.0), q(self, -1.0, -1.0)]),
        ];
        let open = |k: usize| sides[k & 3].1.is_none() && sides[k & 3].2.iter().all(|r| *r != 0.0);
        let eased: [bool; 4] = std::array::from_fn(|k| open(k + 3) && open(k));
        let corner_at = [
            [x - T, z - T],
            [x + T, z - T],
            [x + T, z + T],
            [x - T, z + T],
        ];
        if eased.iter().any(|e| *e) {
            let mut outline: Vec<[f64; 2]> = Vec::new();
            let mut free: Vec<bool> = Vec::new();
            for k in 0..4 {
                let [cx, cz] = corner_at[k];
                if eased[k] {
                    let [px, pz] = corner_at[(k + 3) & 3];
                    let [nx, nz] = corner_at[(k + 1) & 3];
                    outline.push([cx + sign(px - cx) * CHAMFER, cz + sign(pz - cz) * CHAMFER]);
                    outline.push([cx + sign(nx - cx) * CHAMFER, cz + sign(nz - cz) * CHAMFER]);
                    free.push(true);
                    free.push(sides[k].1.is_none());
                } else {
                    outline.push([cx, cz]);
                    free.push(sides[k].1.is_none());
                }
            }
            self.capped(top, |t| eased_outline_top(t, &outline, [x, z], top, &free));
        } else {
            self.capped(top, |t| {
                eased_top(t, x - T, z - T, x + T, z + T, top, &joined, None)
            });
        }
        let cut_of = |dir: &str| -> [f64; 2] {
            let k = sides.iter().position(|s| s.0 == dir).expect("a side");
            let (first, second) = (
                if eased[k] { CHAMFER } else { 0.0 },
                if eased[(k + 1) & 3] { CHAMFER } else { 0.0 },
            );
            if dir == "pz" || dir == "nx" {
                [second, first]
            } else {
                [first, second]
            }
        };
        for (dir, e, n, ra, rb) in [
            (
                "px",
                hr,
                [1.0, 0.0, 0.0],
                q(self, 1.0, -1.0),
                q(self, 1.0, 1.0),
            ),
            (
                "nx",
                hl,
                [-1.0, 0.0, 0.0],
                q(self, -1.0, -1.0),
                q(self, -1.0, 1.0),
            ),
            (
                "pz",
                vu,
                [0.0, 0.0, 1.0],
                q(self, -1.0, 1.0),
                q(self, 1.0, 1.0),
            ),
            (
                "nz",
                vd,
                [0.0, 0.0, -1.0],
                q(self, -1.0, -1.0),
                q(self, 1.0, -1.0),
            ),
        ] {
            let axis = if dir.ends_with('x') { Axis::V } else { Axis::H };
            let plane = match dir {
                "px" => x + T,
                "nx" => x - T,
                "pz" => z + T,
                _ => z - T,
            };
            let a0 = if axis == Axis::V { z - T } else { x - T };
            let a1 = if axis == Axis::V { z + T } else { x + T };
            if e == Some(EdgeKind::Door) {
                let top = match dir {
                    "px" => self.door_head(Axis::H, x, z),
                    "nx" => self.door_head(Axis::H, x - 1.0, z),
                    "pz" => self.door_head(Axis::V, x, z),
                    _ => self.door_head(Axis::V, x, z - 1.0),
                };
                let pts = if axis == Axis::V {
                    [
                        [plane, 0.0, a0],
                        [plane, 0.0, a1],
                        [plane, top, a1],
                        [plane, top, a0],
                    ]
                } else {
                    [
                        [a0, 0.0, plane],
                        [a1, 0.0, plane],
                        [a1, top, plane],
                        [a0, top, plane],
                    ]
                };
                self.trim.poly(&pts, n, None, None, None);
                continue;
            }
            let faces: [(Axis, f64, f64, usize); 3] = match dir {
                "px" => [
                    (Axis::V, x, z - 1.0, 1),
                    (Axis::V, x, z, 1),
                    (Axis::H, x - 1.0, z, 0),
                ],
                "nx" => [
                    (Axis::V, x, z - 1.0, 0),
                    (Axis::V, x, z, 0),
                    (Axis::H, x, z, 0),
                ],
                "pz" => [
                    (Axis::H, x - 1.0, z, 1),
                    (Axis::H, x, z, 1),
                    (Axis::V, x, z - 1.0, 0),
                ],
                _ => [
                    (Axis::H, x - 1.0, z, 0),
                    (Axis::H, x, z, 0),
                    (Axis::V, x, z, 0),
                ],
            };
            let from = faces
                .iter()
                .find(|(a, ex, ez, _)| self.edges.get(*a, *ex, *ez).is_some())
                .copied();
            let cover = from
                .and_then(|(a, ex, ez, s)| self.face_at(a, ex, ez, s))
                .unwrap_or(0.0);
            let e0 = if e.is_some() { INSIDE } else { 0.0 };
            let (before, after) = if axis == Axis::H { (hl, hr) } else { (vd, vu) };
            let butt = format!(
                "{} {}",
                if before.is_some() { "a0" } else { "" },
                if after.is_some() { "a1" } else { "" }
            );
            let key =
                from.map(|(a, ex, ez, s)| format!("{}:{}:{}:{s}", axis_name(a), n2s(ex), n2s(ez)));
            let r = if ra == 0.0 || rb == 0.0 { 0.0 } else { ra };
            let (eased_top_by, cut) = if e.is_some() {
                (0.0, [0.0, 0.0])
            } else {
                (CHAMFER, cut_of(dir))
            };
            self.face(
                axis,
                plane,
                a0 + e0,
                a1 - e0,
                0.0,
                top - e0,
                n,
                r,
                cover,
                key,
                &butt,
                eased_top_by,
                cut,
            );
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
        self.corner_boards(x, z, hl, hr, vd, vu, mask_h, mask_v);
    }

    /// The mitred post where diagonals meet other walls (or end) at (x, z): each side dressed as the face it continues.
    pub(super) fn mitred_post(&mut self, x: f64, z: f64) {
        let h = WALL_HEIGHT;
        let diags: Vec<(&DiagonalWall, P2)> = self
            .diagonals_at(x, z)
            .into_iter()
            .filter(|(d, _)| self.in_view(d.x, d.z))
            .collect();
        if diags.is_empty() {
            return;
        }
        let ours = diags
            .iter()
            .any(|(d, _)| self.diag_at.contains_key(&((d.z * self.w + d.x) as i64)))
            || self.drawn(Axis::H, x - 1.0, z)
            || self.drawn(Axis::H, x, z)
            || self.drawn(Axis::V, x, z - 1.0)
            || self.drawn(Axis::V, x, z);
        if self.standing_at.is_some() && !ours {
            return;
        }
        struct W {
            dir: P2,
            kind: EdgeKind,
            mask: u32,
            group: u8,
            height: f64,
        }
        let mut walls: Vec<W> = diags
            .iter()
            .map(|(d, dir)| W {
                dir: *dir,
                kind: match d.kind {
                    OpeningKind::Window => EdgeKind::Window,
                    _ => EdgeKind::Wall,
                },
                mask: Self::diag_mask(d),
                group: if d.axis == DiagDir::Dp { 0 } else { 1 },
                height: if d.kind == OpeningKind::Wall && d.form.is_some_and(|f| f != 0.0) {
                    HALF_WALL_HEIGHT
                } else {
                    h
                },
            })
            .collect();
        for (dir, axis, ex, ez) in [
            ([-1.0, 0.0], Axis::H, x - 1.0, z),
            ([1.0, 0.0], Axis::H, x, z),
            ([0.0, -1.0], Axis::V, x, z - 1.0),
            ([0.0, 1.0], Axis::V, x, z),
        ] {
            if let Some(kind) = self.edges.get(axis, ex, ez) {
                walls.push(W {
                    dir,
                    kind,
                    mask: self.edge_mask(axis, ex, ez),
                    group: if axis == Axis::H { 0 } else { 1 },
                    height: self.height_of(axis, ex, ez),
                });
            }
        }
        walls.sort_by(|a, b| {
            by(
                pmath::atan2(a.dir[1], a.dir[0]),
                pmath::atan2(b.dir[1], b.dir[0]),
            )
        });
        let (mut mask_a, mut mask_b) = (LOOK::All, LOOK::All);
        for w in &walls {
            if w.group == 0 {
                mask_a &= w.mask;
            } else {
                mask_b &= w.mask;
            }
        }
        self.wall_geos(|g| {
            g.cutting(Cut::Clamp, mask_a, mask_b);
        });
        let dirs: Vec<P2> = walls.iter().map(|w| w.dir).collect();
        let mut outline: Vec<P2> = Vec::new();
        for p in post_outline([x, z], &dirs, T) {
            if outline
                .last()
                .is_none_or(|l| pmath::hypot(p[0] - l[0], p[1] - l[1]) > 1e-5)
            {
                outline.push(p);
            }
        }
        while outline.len() > 1
            && pmath::hypot(
                outline[0][0] - outline[outline.len() - 1][0],
                outline[0][1] - outline[outline.len() - 1][1],
            ) < 1e-5
        {
            outline.pop();
        }
        let top = walls
            .iter()
            .map(|w| w.height)
            .fold(f64::NEG_INFINITY, f64::max);
        let side_end = |outline: &[P2], k: usize| -> Option<usize> {
            let (p0, p1) = (outline[k], outline[(k + 1) % outline.len()]);
            let (mx, mz) = ((p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0);
            walls
                .iter()
                .position(|w| pmath::hypot(mx - x - w.dir[0] * T, mz - z - w.dir[1] * T) < 1e-4)
        };
        let mut free: Vec<bool> = (0..outline.len())
            .map(|k| side_end(&outline, k).is_none())
            .collect();
        {
            let m = outline.len();
            let twice: f64 = (0..m)
                .map(|k| {
                    outline[k][0] * outline[(k + 1) % m][1]
                        - outline[(k + 1) % m][0] * outline[k][1]
                })
                .sum();
            let mut cut: Vec<P2> = Vec::new();
            let mut cut_free: Vec<bool> = Vec::new();
            for k in 0..m {
                let (prev, at, next) = (outline[(k + m - 1) % m], outline[k], outline[(k + 1) % m]);
                let (lu, lv) = (
                    pmath::hypot(at[0] - prev[0], at[1] - prev[1]),
                    pmath::hypot(next[0] - at[0], next[1] - at[1]),
                );
                let u = [(at[0] - prev[0]) / lu, (at[1] - prev[1]) / lu];
                let v = [(next[0] - at[0]) / lv, (next[1] - at[1]) / lv];
                let convex = (u[0] * v[1] - u[1] * v[0]) * twice > 0.0;
                if free[(k + m - 1) % m]
                    && free[k]
                    && convex
                    && u[0] * v[0] + u[1] * v[1] <= 0.5
                    && lu > 3.0 * CHAMFER
                    && lv > 3.0 * CHAMFER
                {
                    cut.push([at[0] - u[0] * CHAMFER, at[1] - u[1] * CHAMFER]);
                    cut.push([at[0] + v[0] * CHAMFER, at[1] + v[1] * CHAMFER]);
                    cut_free.push(true);
                    cut_free.push(free[k]);
                } else {
                    cut.push(at);
                    cut_free.push(free[k]);
                }
            }
            outline = cut;
            free = cut_free;
        }
        self.wall_geos(|g| {
            g.sink_under(Some(top), CHAMFER);
        });
        self.capped(top, |t| eased_outline_top(t, &outline, [x, z], top, &free));
        for k in 0..outline.len() {
            let p0 = outline[k];
            let p1 = outline[(k + 1) % outline.len()];
            let flip = p1[0] < p0[0] - 1e-9 || ((p1[0] - p0[0]).abs() <= 1e-9 && p1[1] < p0[1]);
            let f = if flip {
                WallFrame::new(p1[0], p1[1], p0[0], p0[1])
            } else {
                WallFrame::new(p0[0], p0[1], p1[0], p1[1])
            };
            let ox = p1[1] - p0[1];
            let oz = -(p1[0] - p0[0]);
            let sign = if f.nx * ox + f.nz * oz > 0.0 {
                1.0
            } else {
                -1.0
            };
            let mx = (p0[0] + p1[0]) / 2.0;
            let mz = (p0[1] + p1[1]) / 2.0;
            let end = walls
                .iter()
                .find(|w| pmath::hypot(mx - x - w.dir[0] * T, mz - z - w.dir[1] * T) < 1e-4);
            if end.is_some_and(|e| e.kind == EdgeKind::Door) {
                f.face(
                    &mut self.trim,
                    0.0,
                    f.length,
                    0.0,
                    DOOR_HEIGHT,
                    0.0,
                    sign,
                    None,
                );
                continue;
            }
            let olh = pmath::hypot(ox, oz);
            let ol = if olh == 0.0 { 1.0 } else { olh };
            let r = match end {
                Some(e) => {
                    let [ux, uz] = e.dir;
                    let ra = self.room_p(
                        x + ux * (T + 0.15) - uz * 0.2,
                        z + uz * (T + 0.15) + ux * 0.2,
                    );
                    let rb = self.room_p(
                        x + ux * (T + 0.15) + uz * 0.2,
                        z + uz * (T + 0.15) - ux * 0.2,
                    );
                    if ra == 0.0 || rb == 0.0 { 0.0 } else { ra }
                }
                None => self.room_p(mx + (ox / ol) * 0.2, mz + (oz / ol) * 0.2),
            };
            self.face_g(
                &f,
                0.0,
                f.length,
                0.0,
                top,
                0.0,
                sign,
                r,
                0.0,
                None,
                if free[k] { CHAMFER } else { 0.0 },
            );
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }
}
