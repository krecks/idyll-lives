//! Walls with windows in them, and the boards that cover their corners.

use super::*;

impl<'w> Build<'w> {
    /// A wall with a window: solid below the sill and above the head, piers either side (in a wide window, at its ends).
    pub(super) fn window_wall(&mut self, axis: Axis, x: f64, z: f64, win: &WindowSpec, run: Run) {
        let (sill, head) = (win.sill, win.head);
        let h = WALL_HEIGHT;
        let base = if axis == Axis::H { x } else { z };
        let (first, last) = (run.index == 0.0, run.index == run.len - 1.0);
        let g0 = if first { base + win.inset } else { base };
        let g1 = if last {
            base + 1.0 - win.inset
        } else {
            base + 1.0
        };
        let (s0, s1) = (
            if first { None } else { Some(base) },
            if last { None } else { Some(base + 1.0) },
        );
        self.segment(axis, x, z, 0.0, sill, Cut::Clamp, s0, s1, true);
        self.segment(axis, x, z, head, h, Cut::Hide, s0, s1, true);
        if first {
            self.segment(axis, x, z, sill, head, Cut::Hide, None, Some(g0), false);
        }
        if last {
            self.segment(axis, x, z, sill, head, Cut::Hide, Some(g1), None, false);
        }
        let p = |a: f64, y: f64, d: f64| -> V3 {
            if axis == Axis::H {
                [a, y, z + d]
            } else {
                [x + d, y, a]
            }
        };
        let na: V3 = if axis == Axis::H {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        if first {
            self.trim.poly(
                &[
                    p(g0, sill, -T),
                    p(g0, sill, T),
                    p(g0, head, T),
                    p(g0, head, -T),
                ],
                na,
                None,
                None,
                None,
            );
        }
        if last {
            self.trim.poly(
                &[
                    p(g1, sill, -T),
                    p(g1, head, -T),
                    p(g1, head, T),
                    p(g1, sill, T),
                ],
                [-na[0], 0.0, -na[2]],
                None,
                None,
                None,
            );
        }
        self.trim.poly(
            &[
                p(g0, head, -T),
                p(g0, head, T),
                p(g1, head, T),
                p(g1, head, -T),
            ],
            [0.0, -1.0, 0.0],
            None,
            None,
            None,
        );
        self.trim.poly(
            &[
                p(g0, sill + 0.002, -T),
                p(g1, sill + 0.002, -T),
                p(g1, sill + 0.002, T),
                p(g0, sill + 0.002, T),
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
    }

    /// Whether the wall continues plainly past one end of an edge (room for a shutter).
    pub(super) fn plain_end(&self, axis: Axis, x: f64, z: f64, end: f64) -> bool {
        let step = if end != 0.0 { 1.0 } else { -1.0 };
        let next = if axis == Axis::H {
            self.edges.get(Axis::H, x + step, z)
        } else {
            self.edges.get(Axis::V, x, z + step)
        };
        let nx = if axis == Axis::H { x + end } else { x };
        let nz = if axis == Axis::H { z } else { z + end };
        let cross = if axis == Axis::H {
            self.edges
                .get(Axis::V, nx, nz)
                .or(self.edges.get(Axis::V, nx, nz - 1.0))
        } else {
            self.edges
                .get(Axis::H, nx, nz)
                .or(self.edges.get(Axis::H, nx - 1.0, nz))
        };
        next == Some(EdgeKind::Wall) && cross.is_none() && !self.diagonal_at_node(nx, nz)
    }

    /// Frames, sill and shutters on both faces around a window's opening, a pane set into it from each side, glazing
    /// bars (a wide window: each metre's, and a mullion between).
    pub(super) fn window(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        mask: u32,
        shutters: [bool; 2],
        win: &WindowSpec,
        len: f64,
    ) {
        let (sill, head) = (win.sill, win.head);
        let base = if axis == Axis::H { x } else { z };
        let a0 = base + win.inset;
        let a1 = base + len - win.inset;
        let recess = 0.03;
        self.trim
            .cutting(Cut::Hide, mask, LOOK::All)
            .color(TRIM, 1.0);
        let mid = move |a: f64, y: f64, d: f64| -> V3 {
            if axis == Axis::H {
                [a, y, z + d]
            } else {
                [x + d, y, a]
            }
        };
        {
            let trim = &mut self.trim;
            let mut bar = |b0: f64, b1: f64, y0: f64, y1: f64| {
                glazing_bar(trim, &mid, b0, b1, y0, y1, T - recess)
            };
            let n = len as i64;
            for k in 0..n {
                let kf = k as f64;
                muntins(
                    win,
                    if k == 0 { a0 } else { base + kf },
                    if k == n - 1 { a1 } else { base + kf + 1.0 },
                    &mut bar,
                );
                if k > 0 {
                    bar(base + kf - 0.03, base + kf + 0.03, sill, head);
                }
            }
        }
        for sign in [-1.0, 1.0] {
            let n: V3 = if axis == Axis::H {
                [0.0, 0.0, sign]
            } else {
                [sign, 0.0, 0.0]
            };
            let plane = if axis == Axis::H {
                z + sign * T
            } else {
                x + sign * T
            };
            let tile_room = if axis == Axis::H {
                self.room_p(x + 0.5, z + sign * 0.25)
            } else {
                self.room_p(x + sign * 0.25, z + 0.5)
            };
            let outside = tile_room == 0.0;
            let behind = if axis == Axis::H {
                self.room_p(x + 0.5, z - sign * 0.25)
            } else {
                self.room_p(x - sign * 0.25, z + 0.5)
            };
            let p = |a: f64, y: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, y, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, y, a]
                }
            };
            let room = if behind != 0.0 {
                behind
            } else if outside {
                0.0
            } else {
                GLASS_OUT
            };
            self.glass_by_room
                .entry(room as i64, Geo::new)
                .cutting(Cut::Hide, mask, LOOK::All)
                .poly(
                    &[
                        p(a0, sill, -recess),
                        p(a1, sill, -recess),
                        p(a1, head, -recess),
                        p(a0, head, -recess),
                    ],
                    n,
                    None,
                    None,
                    None,
                );
            let trim = &mut self.trim;
            trim.cutting(Cut::Hide, mask, LOOK::All).color(TRIM, 1.0);
            let f = 0.07;
            let out = 0.035;
            let l = lay_on(axis, plane, n);
            board(
                trim,
                &l,
                a0 - f,
                a0,
                sill,
                head,
                out,
                "a0 a1",
                "y0 y1",
                None,
                Some([a0 - f, a0]),
            );
            board(
                trim,
                &l,
                a1,
                a1 + f,
                sill,
                head,
                out,
                "a0 a1",
                "y0 y1",
                None,
                Some([a1, a1 + f]),
            );
            board(
                trim,
                &l,
                a0 - f,
                a1 + f,
                head,
                head + f,
                out,
                "a0 a1 y1",
                "",
                None,
                Some([a0 - f, a1 + f]),
            );
            eased_board(
                trim,
                &l,
                a0 - f - 0.04,
                a1 + f + 0.04,
                sill - 0.05,
                sill,
                if outside { 0.07 } else { 0.05 },
            );
            if outside && win.shuttered(&self.scheme) {
                trim.color(&self.scheme.accent, 1.0);
                if shutters[0] {
                    board(
                        trim,
                        &l,
                        a0 - f - 0.36,
                        a0 - f - 0.02,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                if shutters[1] {
                    board(
                        trim,
                        &l,
                        a1 + f + 0.02,
                        a1 + f + 0.36,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                trim.color(TRIM, 1.0);
            }
        }
    }

    /// Corner boards where an outside corner turns (exactly one h and one v edge meet, the outer quadrant outdoors).
    pub(super) fn corner_boards(
        &mut self,
        x: f64,
        z: f64,
        hl: Option<EdgeKind>,
        hr: Option<EdgeKind>,
        vd: Option<EdgeKind>,
        vu: Option<EdgeKind>,
        mask_h: u32,
        mask_v: u32,
    ) {
        let h = if hl.is_some() {
            -1.0
        } else if hr.is_some() {
            1.0
        } else {
            0.0
        };
        let v = if vd.is_some() {
            -1.0
        } else if vu.is_some() {
            1.0
        } else {
            0.0
        };
        if h == 0.0 || v == 0.0 || (hl.is_some() && hr.is_some()) || (vd.is_some() && vu.is_some())
        {
            return;
        }
        let plinth = self.plinth;
        if plinth >= WALL_HEIGHT - 0.2 {
            return;
        }
        if self.room_p(
            if h < 0.0 { x + 0.25 } else { x - 0.25 },
            if v < 0.0 { z + 0.25 } else { z - 0.25 },
        ) != 0.0
        {
            return;
        }
        let (sx, sz) = (-h, -v);
        let w = 0.13;
        let d = 0.024;
        let xa = x + sx * T;
        let za = z + sz * T;
        let trim = &mut self.trim;
        trim.cutting(Cut::Clamp, mask_h, mask_v);
        trim.color(TRIM, 1.0);
        cut_board(
            trim,
            &lay_on(Axis::V, xa, [sx, 0.0, 0.0]),
            za.min(za - sz * w),
            za.max(za - sz * w),
            plinth,
            WALL_HEIGHT - 0.2,
            d,
            if sz > 0.0 { "a0" } else { "a1" },
            if sz > 0.0 { "a1" } else { "a0" },
            None,
        );
        let over = [xa.min(xa - sx * w), xa.max(xa - sx * w)];
        cut_board(
            trim,
            &lay_on(Axis::H, za, [0.0, 0.0, sz]),
            (xa + sx * d).min(xa - sx * w),
            (xa + sx * d).max(xa - sx * w),
            plinth,
            WALL_HEIGHT - 0.2,
            d,
            "a0 a1",
            "",
            Some(over),
        );
    }
}
