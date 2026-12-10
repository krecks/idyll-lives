//! Doorways: the leaf, its swing against what stands round it, and the pocket it opens into.

use super::*;

impl<'w> Build<'w> {
    /// Where a diagonal door's leaf stands open: `into` (+1: towards half 1), `hinge` along the diagonal, its centre line.
    pub(super) fn diag_leaf(&self, d: &DiagonalWall) -> (f64, f64, [P2; 2]) {
        let [a, b] = diagonal_ends(d.axis, d.x, d.z);
        let f = WallFrame::new(a[0], a[1], b[0], b[1]);
        let sides: [(Axis, f64, f64); 2] = if d.axis == DiagDir::Dp {
            [(Axis::H, d.x, d.z), (Axis::V, d.x, d.z)]
        } else {
            [(Axis::V, d.x, d.z), (Axis::H, d.x, d.z + 1.0)]
        };
        let k: Vec<i32> = sides
            .iter()
            .map(|&(axis, ex, ez)| match self.edges.get(axis, ex, ez) {
                Some(EdgeKind::Door) => 2,
                Some(_) => 1,
                None => 0,
            })
            .collect();
        let (k0, k1) = (k[0], k[1]);
        let mut into = if d.rooms[0] == 0.0 { 1.0 } else { -1.0 };
        if if into > 0.0 { k0 < k1 } else { k1 < k0 } {
            into = -into;
        }
        let hinge = f.length / 2.0 - (0.5 - T) + 0.02;
        let at = |l: f64| -> P2 {
            let p = f.at(hinge + LEAF_T / 2.0, 0.0, into * (T + 0.01 + l));
            [p[0], p[2]]
        };
        (into, hinge, [at(0.0), at(FILL)])
    }

    /// What a door leaf swinging into tile (x, z) keeps clear of.
    fn obstacles_at(&self, x: f64, z: f64) -> Option<Vec<Obstacle>> {
        let d = self.diagonal(x, z)?;
        let wall = Obstacle {
            ends: diagonal_ends(d.axis, d.x, d.z),
            r: T,
        };
        Some(if d.kind == OpeningKind::Door {
            vec![
                wall,
                Obstacle {
                    ends: self.diag_leaf(d).2,
                    r: LEAF_T / 2.0 + 0.035,
                },
            ]
        } else {
            vec![wall]
        })
    }

    /// The wall a leaf of a door's run can slide open into past the run's end `end`, as its cutaway mask.
    fn pocket(&self, axis: Axis, x: f64, z: f64, run: Run, end: f64) -> Option<u32> {
        let next = if end < 0.0 {
            run.start - 1.0
        } else {
            run.start + run.len
        };
        let (bx, bz) = if axis == Axis::H {
            (next, z)
        } else {
            (x, next)
        };
        if self.edges.get(axis, bx, bz) != Some(EdgeKind::Wall)
            || self.height_of(axis, bx, bz) < WALL_HEIGHT
        {
            return None;
        }
        let (px, pz) = if axis == Axis::H {
            (bx - 1.0, bz)
        } else {
            (bx, bz - 1.0)
        };
        if end < 0.0 && self.edges.get(axis, px, pz) == Some(EdgeKind::Door) {
            return None;
        }
        Some(self.edge_mask(axis, bx, bz))
    }

    /// Whether a door (its whole run) swings the other way from usual (diagonals in front on the usual side only).
    pub(super) fn flipped(&mut self, axis: Axis, x: f64, z: f64, run: Run) -> bool {
        let (sx, sz) = if axis == Axis::H {
            (run.start, z)
        } else {
            (x, run.start)
        };
        let key = key3(axis, sx, sz);
        if let Some(f) = self.flips.get(&key) {
            return *f;
        }
        let usual = if (if axis == Axis::H {
            self.room_p(sx + 0.5, sz - 0.25)
        } else {
            self.room_p(sx - 0.25, sz + 0.5)
        }) == 0.0
        {
            1.0
        } else {
            -1.0
        };
        let crossed = |into: f64| {
            (0..run.len as i64).any(|k| {
                let k = k as f64;
                let (ex, ez) = if axis == Axis::H {
                    (sx + k, sz)
                } else {
                    (sx, sz + k)
                };
                let (tx, tz) = tile_in_front(axis, ex, ez, into);
                self.diagonal(tx, tz).is_some()
            })
        };
        let flip = crossed(usual) && !crossed(-usual);
        self.flips.insert(key, flip);
        flip
    }

    /// A doorway: casings on both faces, and a leaf hinged on a jamb (swinging, or sliding into the wall).
    pub(super) fn doorway(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        mask: u32,
        flip: bool,
        style: Option<f64>,
        head: f64,
        run: Run,
        swings: bool,
    ) {
        let (first, last) = (run.index == 0.0, run.index == run.len - 1.0);
        let base = if axis == Axis::H { x } else { z };
        // A full-height wall on the door's end node, on the side `side` of its wall.
        let meets = |b: &Self, end: f64, side: f64| -> bool {
            let (cx, cz) = if axis == Axis::H {
                (x + end, if side < 0.0 { z - 1.0 } else { z })
            } else {
                (if side < 0.0 { x - 1.0 } else { x }, z + end)
            };
            let cross = if axis == Axis::H { Axis::V } else { Axis::H };
            let kind = b.edges.get(cross, cx, cz);
            (kind == Some(EdgeKind::Wall) || kind == Some(EdgeKind::Window))
                && b.height_of(cross, cx, cz) > HALF_WALL_HEIGHT
        };
        let normals: [V3; 2] = if axis == Axis::H {
            [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0]]
        } else {
            [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]]
        };
        for n in normals {
            let plane = if axis == Axis::H {
                z + n[2] * T
            } else {
                x + n[0] * T
            };
            let a0 = base + T;
            let a1 = base + 1.0 - T;
            let side = if (if axis == Axis::H { n[2] } else { n[0] }) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let (m0, m1) = (meets(self, 0.0, side), meets(self, 1.0, side));
            let l = lay_on(axis, plane, n);
            let t = &mut self.trim;
            t.cutting(Cut::Clamp, mask, LOOK::All);
            if first {
                cut_board(
                    t,
                    &l,
                    a0 - if m0 { 0.0 } else { 0.1 },
                    a0 + 0.01,
                    0.0,
                    head + 0.1,
                    0.022,
                    "a0 a1",
                    "",
                    None,
                );
            }
            if last {
                cut_board(
                    t,
                    &l,
                    a1 - 0.01,
                    a1 + if m1 { 0.0 } else { 0.1 },
                    0.0,
                    head + 0.1,
                    0.022,
                    "a0 a1",
                    "",
                    None,
                );
            }
            t.cutting(Cut::Hide, mask, LOOK::All);
            let (b0, b1) = (
                if first { a0 - 0.1 } else { base },
                if last { a1 + 0.1 } else { base + 1.0 },
            );
            board(
                t,
                &l,
                b0,
                b1,
                head,
                head + 0.12,
                0.024,
                &format!(
                    "y1{}{}",
                    if first { " a0" } else { "" },
                    if last { " a1" } else { "" }
                ),
                "",
                None,
                Some([b0, b1]),
            );
        }
        let outdoor_a = (if axis == Axis::H {
            self.room_p(x + 0.5, z - 0.25)
        } else {
            self.room_p(x - 0.25, z + 0.5)
        }) == 0.0;
        let outdoor_b = (if axis == Axis::H {
            self.room_p(x + 0.5, z + 0.25)
        } else {
            self.room_p(x + 0.25, z + 0.5)
        }) == 0.0;
        let front = outdoor_a != outdoor_b;
        let usual = if outdoor_a { 1.0 } else { -1.0 };
        let width = if run.len > 1.0 { 1.0 - T - 0.025 } else { FILL };
        let clear = 1.0 - T - (T + 0.01) - 0.01;
        let ahead = |into: f64| {
            if axis == Axis::H {
                self.edges.get(Axis::H, x, z + into).is_some()
            } else {
                self.edges.get(Axis::V, x + into, z).is_some()
            }
        };
        let hang = |far: bool, into: f64| -> Hung {
            let at = |l: f64| (if axis == Axis::H { z } else { x }) + into * (T + 0.01 + l);
            let hinge = if far {
                base + 1.0 - (if last { T } else { 0.0 }) - 0.02 - LEAF_T
            } else {
                base + (if run.len > 1.0 && last { 0.0 } else { T }) + 0.02
            };
            let jamb = if far { hinge + LEAF_T } else { hinge };
            let (lo, hi) = if far {
                (jamb - width, jamb)
            } else {
                (jamb, jamb + width)
            };
            let across = if far { -1.0 } else { 1.0 };
            let close = ((if axis == Axis::H { 1.0 } else { -1.0 }) * across * into * PI) / 2.0;
            let (from, to): (P2, P2) = if axis == Axis::H {
                ([hinge + LEAF_T / 2.0, at(0.0)], [jamb, z])
            } else {
                ([at(0.0), hinge + LEAF_T / 2.0], [x, jamb])
            };
            let pivot = turn_about(from, to, close);
            let line = |l: f64| -> P2 {
                if axis == Axis::H {
                    [hinge + LEAF_T / 2.0, at(l)]
                } else {
                    [at(l), hinge + LEAF_T / 2.0]
                }
            };
            let ahead = if run.len > 1.0 && ahead(into) {
                pmath::asin(1f64.min(clear / width)) / (PI / 2.0)
            } else {
                1.0
            };
            let (tx, tz) = tile_in_front(axis, x, z, into);
            let room = match self.obstacles_at(tx, tz) {
                Some(obs) => slant_clear(
                    [line(SLANT_SKIP), line(width)],
                    line(width - 0.095),
                    pivot,
                    close,
                    &obs,
                ),
                None => 1.0,
            };
            Hung {
                far,
                into,
                hinge,
                lo,
                hi,
                close,
                pivot,
                ahead,
                room,
            }
        };
        let usual_far = run.len > 1.0 && last;
        let best = |into: f64| -> Hung {
            let hung = hang(usual_far, into);
            if hung.room == 1.0 || (run.len > 1.0 && hung.room >= MIN_SWING) {
                return hung;
            }
            let other = hang(!usual_far, into);
            if other.room > hung.room { other } else { hung }
        };
        let reach = |h: &Hung| h.ahead.min(h.room);
        let sides = [
            best(if flip { -usual } else { usual }),
            best(if flip { usual } else { -usual }),
        ];
        let (a, b) = (reach(&sides[0]), reach(&sides[1]));
        let hung = if b > a { sides[1] } else { sides[0] };
        let opens = a.max(b);
        let Hung {
            far,
            into,
            hinge,
            lo,
            hi,
            close,
            pivot,
            ..
        } = hung;
        let at = move |l: f64| (if axis == Axis::H { z } else { x }) + into * (T + 0.01 + l);
        let mut slide: Option<[f64; 2]> = None;
        let mut leaf_mask = mask;
        if opens < SLIDE_BELOW {
            let ends: Vec<f64> = if run.len > 1.0 {
                vec![if first { -1.0 } else { 1.0 }]
            } else if far {
                vec![1.0, -1.0]
            } else {
                vec![-1.0, 1.0]
            };
            for end in ends {
                let Some(wall) = self.pocket(axis, x, z, run, end) else {
                    continue;
                };
                let by = if end < 0.0 {
                    run.start + T - hi + POCKET_SHOW
                } else {
                    run.start + run.len - T - lo - POCKET_SHOW
                };
                slide = Some(if axis == Axis::H {
                    [by, 0.0]
                } else {
                    [0.0, by]
                });
                leaf_mask = mask | wall;
                break;
            }
        }
        if slide.is_none() && opens < MIN_SWING {
            return;
        }
        let room_on = |side: f64| {
            if axis == Axis::H {
                self.room_p(x + 0.5, z + side * 0.25)
            } else {
                self.room_p(x + side * 0.25, z + 0.5)
            }
        };
        let inside = {
            let r = room_on(into);
            if r != 0.0 { r } else { room_on(-into) }
        };
        let own = swings.then(|| {
            self.swinging.push(Swinging {
                spec: SwingSpec {
                    hinge: pivot,
                    centre: if axis == Axis::H {
                        [x + 0.5, z]
                    } else {
                        [x, z + 0.5]
                    },
                    axis: if axis == Axis::H {
                        DoorAxis::H
                    } else {
                        DoorAxis::V
                    },
                    close,
                    opens,
                    front,
                    room: inside,
                    slide,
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
        let [ox, oz] = turn_y(
            if axis == Axis::H {
                [hinge, z]
            } else {
                [x, hinge]
            },
            pivot,
            turn,
        );
        let [ux, uz] = turn_y(
            if axis == Axis::H {
                [1.0, 0.0]
            } else {
                [0.0, 1.0]
            },
            [0.0, 0.0],
            turn,
        );
        let f = WallFrame::new(ox, oz, ox + ux, oz + uz);
        let out = move |l: f64| (if axis == Axis::H { into } else { -into }) * (T + 0.01 + l);
        let bx =
            |g: &mut Geo, s0: f64, s1: f64, y0: f64, y1: f64, l0: f64, l1: f64, every: bool| {
                if turn != 0.0 {
                    return f.r#box(
                        g,
                        s0,
                        s1,
                        y0,
                        y1,
                        out(l0).min(out(l1)),
                        out(l0).max(out(l1)),
                        "",
                        every,
                    );
                }
                let (p0, p1) = (at(l0).min(at(l1)), at(l0).max(at(l1)));
                if axis == Axis::H {
                    g.r#box(hinge + s0, y0, p0, hinge + s1, y1, p1, "", every);
                } else {
                    g.r#box(p0, y0, hinge + s0, p1, y1, hinge + s1, "", every);
                }
            };
        let pat = |s: f64, y: f64, l: f64| -> V3 {
            if turn != 0.0 {
                f.at(s, y, out(l))
            } else if axis == Axis::H {
                [hinge + s, y, at(l)]
            } else {
                [at(l), y, hinge + s]
            }
        };
        let pane = |g: &mut Geo, y0: f64, y1: f64, l0: f64, l1: f64| {
            let a = LEAF_T / 2.0;
            let pts = [
                f.at(a, y0, out(l0)),
                f.at(a, y0, out(l1)),
                f.at(a, y1, out(l1)),
                f.at(a, y1, out(l0)),
            ];
            g.poly(&pts, [f.ux, 0.0, f.uz], None, None, None);
            let back = [pts[3], pts[2], pts[1], pts[0]];
            g.poly(&back, [-f.ux, 0.0, -f.uz], None, None, None);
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
                self.glass_by_room.entry(inside as i64, Geo::new),
            ),
        };
        leaf(
            looks,
            style,
            front,
            &self.scheme,
            leaf_mask,
            head,
            trim,
            wood,
            glass,
            &put,
            width,
        );
    }
}
