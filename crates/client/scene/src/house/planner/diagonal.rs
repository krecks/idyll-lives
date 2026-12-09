//! Diagonal walls: plain, with a window or with a door and its leaf.

use super::*;

impl Build<'_> {
    /// A diagonal wall: plain, with a window (centred, wider piers either side) or with a door.
    pub(super) fn diagonal_wall(&mut self, d: &DiagonalWall, swings: bool) {
        let h = WALL_HEIGHT;
        let f = Self::frame_of(d);
        let l = f.length;
        let (a0, a1) = (T, l - T);
        let mask = Self::diag_mask(d);
        match d.kind {
            OpeningKind::Wall => self.diag_segment(
                &f,
                d,
                0.0,
                if d.form.is_some_and(|v| v != 0.0) {
                    HALF_WALL_HEIGHT
                } else {
                    h
                },
                Cut::Clamp,
                a0,
                a1,
                true,
            ),
            OpeningKind::Window => self.diag_window(d, &f, mask),
            OpeningKind::Door => self.diag_door(d, &f, mask, swings),
        }
    }

    /// A diagonal wall's window: piers either side, reveals, glass, frames and shutters.
    fn diag_window(&mut self, d: &DiagonalWall, f: &WallFrame, mask: u32) {
        let h = WALL_HEIGHT;
        let l = f.length;
        let (a0, a1) = (T, l - T);
        let win = self.planner.window_spec(d.style);
        let (sill, head) = (win.sill, win.head);
        let (g0, g1) = (l / 2.0 - (0.5 - win.inset), l / 2.0 + (0.5 - win.inset));
        self.diag_segment(f, d, 0.0, sill, Cut::Clamp, a0, a1, true);
        self.diag_segment(f, d, head, h, Cut::Hide, a0, a1, true);
        self.diag_segment(f, d, sill, head, Cut::Hide, a0, g0, false);
        self.diag_segment(f, d, sill, head, Cut::Hide, g1, a1, false);
        let t = &mut self.trim;
        t.poly(
            &[
                f.at(g0, sill, -T),
                f.at(g0, sill, T),
                f.at(g0, head, T),
                f.at(g0, head, -T),
            ],
            [f.ux, 0.0, f.uz],
            None,
            None,
            None,
        );
        t.poly(
            &[
                f.at(g1, sill, -T),
                f.at(g1, head, -T),
                f.at(g1, head, T),
                f.at(g1, sill, T),
            ],
            [-f.ux, 0.0, -f.uz],
            None,
            None,
            None,
        );
        t.poly(
            &[
                f.at(g0, head, -T),
                f.at(g0, head, T),
                f.at(g1, head, T),
                f.at(g1, head, -T),
            ],
            [0.0, -1.0, 0.0],
            None,
            None,
            None,
        );
        t.poly(
            &[
                f.at(g0, sill + 0.002, -T),
                f.at(g1, sill + 0.002, -T),
                f.at(g1, sill + 0.002, T),
                f.at(g0, sill + 0.002, T),
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
        let recess = 0.03;
        t.cutting(Cut::Hide, mask, LOOK::All).color(TRIM, 1.0);
        let lay = |a: f64, y: f64, o: f64| f.at(a, y, o);
        muntins(&win, g0, g1, &mut |b0, b1, y0, y1| {
            glazing_bar(t, &lay, b0, b1, y0, y1, T - recess)
        });
        for sign in [-1.0, 1.0] {
            let plane = sign * T;
            let outside = d.rooms[if sign > 0.0 { 1 } else { 0 }] == 0.0;
            let behind = d.rooms[if sign > 0.0 { 0 } else { 1 }];
            let room = if behind != 0.0 {
                behind
            } else if outside {
                0.0
            } else {
                GLASS_OUT
            };
            let pane = self.glass_by_room.entry(room as i64, Geo::new);
            pane.cutting(Cut::Hide, mask, LOOK::All);
            f.face(pane, g0, g1, sill, head, plane - sign * recess, sign, None);
            let shut = !self.plain_diag_end(d, 0);
            let shut1 = !self.plain_diag_end(d, 1);
            let t = &mut self.trim;
            t.cutting(Cut::Hide, mask, LOOK::All).color(TRIM, 1.0);
            let fr = 0.07;
            let lay = |a: f64, y: f64, o: f64| f.at(a, y, plane + sign * o);
            board(
                t,
                &lay,
                g0 - fr,
                g0,
                sill,
                head,
                0.035,
                "a0 a1",
                "y0 y1",
                None,
                Some([g0 - fr, g0]),
            );
            board(
                t,
                &lay,
                g1,
                g1 + fr,
                sill,
                head,
                0.035,
                "a0 a1",
                "y0 y1",
                None,
                Some([g1, g1 + fr]),
            );
            board(
                t,
                &lay,
                g0 - fr,
                g1 + fr,
                head,
                head + fr,
                0.035,
                "a0 a1 y1",
                "",
                None,
                Some([g0 - fr, g1 + fr]),
            );
            eased_board(
                t,
                &lay,
                g0 - fr - 0.04,
                g1 + fr + 0.04,
                sill - 0.05,
                sill,
                if outside { 0.07 } else { 0.05 },
            );
            if outside && win.shuttered(&self.scheme) {
                t.color(&self.scheme.accent, 1.0);
                if g0 - fr - 0.36 >= a0 || !shut {
                    board(
                        t,
                        &lay,
                        g0 - fr - 0.36,
                        g0 - fr - 0.02,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                if g1 + fr + 0.36 <= a1 || !shut1 {
                    board(
                        t,
                        &lay,
                        g1 + fr + 0.02,
                        g1 + fr + 0.36,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                t.color(TRIM, 1.0);
            }
        }
    }

    /// A diagonal wall's doorway: the wall round it, reveals and casings, then the leaf.
    fn diag_door(&mut self, d: &DiagonalWall, f: &WallFrame, mask: u32, swings: bool) {
        let h = WALL_HEIGHT;
        let l = f.length;
        let (a0, a1) = (T, l - T);
        let (o0, o1) = (l / 2.0 - (0.5 - T), l / 2.0 + (0.5 - T));
        self.diag_segment(f, d, 0.0, h, Cut::Clamp, a0, o0, true);
        self.diag_segment(f, d, 0.0, h, Cut::Clamp, o1, a1, true);
        self.diag_segment(f, d, DOOR_HEIGHT, h, Cut::Hide, o0, o1, true);
        let t = &mut self.trim;
        t.cutting(Cut::Clamp, mask, LOOK::All).color(TRIM, 1.0);
        t.poly(
            &[
                f.at(o0, 0.0, -T),
                f.at(o0, 0.0, T),
                f.at(o0, DOOR_HEIGHT, T),
                f.at(o0, DOOR_HEIGHT, -T),
            ],
            [f.ux, 0.0, f.uz],
            None,
            None,
            None,
        );
        t.poly(
            &[
                f.at(o1, 0.0, -T),
                f.at(o1, DOOR_HEIGHT, -T),
                f.at(o1, DOOR_HEIGHT, T),
                f.at(o1, 0.0, T),
            ],
            [-f.ux, 0.0, -f.uz],
            None,
            None,
            None,
        );
        t.cutting(Cut::Hide, mask, LOOK::All);
        t.poly(
            &[
                f.at(o0, DOOR_HEIGHT, -T),
                f.at(o0, DOOR_HEIGHT, T),
                f.at(o1, DOOR_HEIGHT, T),
                f.at(o1, DOOR_HEIGHT, -T),
            ],
            [0.0, -1.0, 0.0],
            None,
            None,
            None,
        );
        for sign in [-1.0, 1.0] {
            let plane = sign * T;
            t.cutting(Cut::Clamp, mask, LOOK::All);
            let lay = |a: f64, y: f64, o: f64| f.at(a, y, plane + sign * o);
            for (b0, b1) in [(o0 - 0.1, o0 + 0.01), (o1 - 0.01, o1 + 0.1)] {
                cut_board(
                    t,
                    &lay,
                    b0,
                    b1,
                    0.0,
                    DOOR_HEIGHT + 0.1,
                    0.022,
                    "a0 a1",
                    "",
                    None,
                );
            }
            t.cutting(Cut::Hide, mask, LOOK::All);
            board(
                t,
                &lay,
                o0 - 0.1,
                o1 + 0.1,
                DOOR_HEIGHT,
                DOOR_HEIGHT + 0.12,
                0.024,
                "y1 a0 a1",
                "",
                None,
                Some([o0 - 0.1, o1 + 0.1]),
            );
        }
        self.diag_door_leaf(d, f, mask, swings);
    }

    /// A diagonal doorway's leaf: its own swinging meshes, or drawn shut into the house's.
    fn diag_door_leaf(&mut self, d: &DiagonalWall, f: &WallFrame, mask: u32, swings: bool) {
        let l = f.length;
        // The leaf, drawn open 90°; shut, a quarter turn about `pivot`, as a straight door's.
        let front = (d.rooms[0] == 0.0) != (d.rooms[1] == 0.0);
        let (into, hinge, _) = self.diag_leaf(d);
        let at = move |l: f64| into * (T + 0.01 + l);
        let room = {
            let r = d.rooms[if into > 0.0 { 1 } else { 0 }];
            if r != 0.0 {
                r
            } else {
                d.rooms[if into > 0.0 { 0 } else { 1 }]
            }
        };
        let close = (into * PI) / 2.0;
        let flat = |a: f64, across: f64| -> P2 {
            let p = f.at(a, 0.0, across);
            [p[0], p[2]]
        };
        let pivot = turn_about(flat(hinge + LEAF_T / 2.0, at(0.0)), flat(hinge, 0.0), close);
        let own = swings.then(|| {
            self.swinging.push(Swinging {
                spec: SwingSpec {
                    hinge: pivot,
                    centre: flat(l / 2.0, 0.0),
                    axis: DoorAxis::Slant([f.ux, f.uz]),
                    close,
                    opens: 1.0,
                    front,
                    room,
                    slide: None,
                },
                trim: {
                    let mut g = Geo::new();
                    g.color(TRIM, 1.0);
                    g
                },
                wood: Geo::new(),
                glass: Geo::new(),
            });
            self.swinging.len() - 1
        });
        let turn = if own.is_some() { 0.0 } else { close };
        let [ox, oz] = turn_y([f.ox, f.oz], pivot, turn);
        let [ux, uz] = turn_y([f.ux, f.uz], [0.0, 0.0], turn);
        let fr = WallFrame::new(ox, oz, ox + ux, oz + uz);
        let bx =
            |g: &mut Geo, s0: f64, s1: f64, y0: f64, y1: f64, l0: f64, l1: f64, every: bool| {
                fr.r#box(
                    g,
                    hinge + s0,
                    hinge + s1,
                    y0,
                    y1,
                    at(l0).min(at(l1)),
                    at(l0).max(at(l1)),
                    "",
                    every,
                )
            };
        let pat = |s: f64, y: f64, l: f64| fr.at(hinge + s, y, at(l));
        let pane = |g: &mut Geo, y0: f64, y1: f64, l0: f64, l1: f64| {
            let a = hinge + LEAF_T / 2.0;
            let pts = [
                fr.at(a, y0, at(l0)),
                fr.at(a, y0, at(l1)),
                fr.at(a, y1, at(l1)),
                fr.at(a, y1, at(l0)),
            ];
            g.poly(&pts, [fr.ux, 0.0, fr.uz], None, None, None);
            let back = [pts[3], pts[2], pts[1], pts[0]];
            g.poly(&back, [-fr.ux, 0.0, -fr.uz], None, None, None);
        };
        let put = Put {
            bx: &bx,
            at: &pat,
            pane: &pane,
        };
        let looks = &self.planner.looks;
        let (trim, wood, glass) = match own {
            Some(i) => {
                let s = &mut self.swinging[i];
                (&mut s.trim, &mut s.wood, &mut s.glass)
            }
            None => (
                &mut self.trim,
                &mut self.covered[WOOD],
                self.glass_by_room.entry(room as i64, Geo::new),
            ),
        };
        leaf(
            looks,
            d.style,
            front,
            &self.scheme,
            mask,
            DOOR_HEIGHT,
            trim,
            wood,
            glass,
            &put,
            FILL,
        );
    }
}
