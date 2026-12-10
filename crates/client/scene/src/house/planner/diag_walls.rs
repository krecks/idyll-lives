//! A diagonal wall's frame, mask, faces and segments.

use super::*;

impl<'w> Build<'w> {
    pub(super) fn frame_of(d: &DiagonalWall) -> WallFrame {
        let [a, b] = diagonal_ends(d.axis, d.x, d.z);
        WallFrame::new(a[0], a[1], b[0], b[1])
    }

    pub(super) fn diag_mask(d: &DiagonalWall) -> u32 {
        let f = Self::frame_of(d);
        let bits = |nx: f64, nz: f64| {
            (if nx > 0.0 {
                LOOK::PosX
            } else if nx < 0.0 {
                LOOK::NegX
            } else {
                0
            }) | (if nz > 0.0 {
                LOOK::PosZ
            } else if nz < 0.0 {
                LOOK::NegZ
            } else {
                0
            })
        };
        (if d.rooms[1] != 0.0 {
            bits(f.nx, f.nz)
        } else {
            0
        }) | (if d.rooms[0] != 0.0 {
            bits(-f.nx, -f.nz)
        } else {
            0
        })
    }

    /// `face` for walls of any direction: on the plane `d_off` across frame `f`, facing side `sign`, into room `r`.
    pub(super) fn face_g(
        &mut self,
        f: &WallFrame,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        d_off: f64,
        sign: f64,
        r: f64,
        cover: f64,
        key: Option<String>,
        eased: f64,
    ) {
        let h = WALL_HEIGHT;
        let own = self.cover_geo(cover);
        let yt = y1 - eased;
        let ends = if a1 - a0 < 0.03 { "y1" } else { "y1 a0 a1" };
        let mark = |b: &mut Self, y0: f64, y1: f64| {
            if let Some(key) = &key
                && y1 > y0
            {
                f.face(
                    b.surface(key.clone()),
                    a0,
                    a1,
                    y0,
                    y1,
                    d_off + sign * PROUD,
                    sign,
                    None,
                );
            }
        };
        let ground = |ao: &mut Geo, y: f64, o0: f64, o1: f64, alphas: &[f64]| {
            ao.poly(
                &[
                    f.at(a0, y, d_off + sign * o0),
                    f.at(a1, y, d_off + sign * o0),
                    f.at(a1, y, d_off + sign * o1),
                    f.at(a0, y, d_off + sign * o1),
                ],
                [0.0, 1.0, 0.0],
                None,
                Some(alphas),
                None,
            );
        };
        let lay = |a: f64, y: f64, o: f64| f.at(a, y, d_off + sign * o);
        if r == 0.0 {
            let plinth = self.plinth;
            if y0 < plinth {
                f.face(
                    &mut self.stone,
                    a0,
                    a1,
                    y0,
                    plinth.min(y1),
                    d_off,
                    sign,
                    None,
                );
                if plinth < y1 {
                    board(
                        &mut self.stone,
                        &lay,
                        a0,
                        a1,
                        y0,
                        plinth,
                        0.03,
                        ends,
                        "y0",
                        None,
                        None,
                    );
                }
            }
            let yb = y0.max(plinth);
            if yt > yb {
                f.face(
                    self.bucket(own.unwrap_or(Bucket::Ext)),
                    a0,
                    a1,
                    yb,
                    yt,
                    d_off,
                    sign,
                    None,
                );
            }
            mark(self, yb, yt);
            if y1 >= h - 0.01 {
                let k = self.trim.kind;
                self.trim.kind = Cut::Hide;
                board(
                    &mut self.trim,
                    &|a, y, o| f.at(a, y, d_off + sign * (o - eased)),
                    a0,
                    a1,
                    h - 0.2,
                    h,
                    0.025 + eased,
                    ends,
                    "y0",
                    None,
                    None,
                );
                self.trim.kind = k;
            }
            if y0 < 0.01 {
                ground(&mut self.ao, 0.012, 0.0, 0.45, &[0.32, 0.32, 0.0, 0.0]);
            }
            return;
        }
        mark(self, y0, yt);
        let n = f.normal(sign);
        let pf = |a: f64, y: f64| f.at(a, y, d_off);
        let tone = |a: f64, y: f64| {
            let p = f.at(a, 0.0, d_off);
            wall_tone(y, 9.0, p[0], p[2])
        };
        let uv = |p: V3| [f.u(p), p[1]];
        match own {
            Some(bk) => toned_face(
                self.bucket(bk),
                &pf,
                a0,
                a1,
                y0,
                yt,
                n,
                &tone,
                false,
                Some(&uv),
                [0.0, 0.0],
            ),
            None => {
                let tint = self.room_wall(r);
                let bath = self.kinds.get(&(r as i64)) == Some(&RoomKind::Bath);
                let sp = if bath { 1.25f64.max(y0).min(yt) } else { y0 };
                if sp > y0 {
                    toned_face(
                        self.wainscot.color("#F4F4F2", 1.0),
                        &pf,
                        a0,
                        a1,
                        y0,
                        sp,
                        n,
                        &tone,
                        false,
                        Some(&uv),
                        [0.0, 0.0],
                    );
                }
                if yt > sp {
                    toned_face(
                        self.int.color(tint, 1.0),
                        &pf,
                        a0,
                        a1,
                        sp,
                        yt,
                        n,
                        &tone,
                        false,
                        Some(&uv),
                        [0.0, 0.0],
                    );
                }
            }
        }
        if y0 < 0.01 {
            board(
                &mut self.trim,
                &lay,
                a0,
                a1,
                0.0,
                0.1,
                0.014,
                ends,
                "y0",
                None,
                None,
            );
            ground(&mut self.ao, 0.013, 0.014, 0.34, &[0.3, 0.3, 0.0, 0.0]);
        }
    }

    /// Both faces, the cap and the cutaway data of part `a0..a1` of a diagonal wall.
    pub(super) fn diag_segment(
        &mut self,
        f: &WallFrame,
        d: &DiagonalWall,
        y0: f64,
        y1: f64,
        kind: u32,
        a0: f64,
        a1: f64,
        cap: bool,
    ) {
        let mask = Self::diag_mask(d);
        self.wall_geos(|g| {
            g.cutting(kind, mask, LOOK::All);
        });
        let eased = if cap { CHAMFER } else { 0.0 };
        if cap {
            self.wall_geos(|g| {
                g.sink_under(Some(y1), CHAMFER);
            });
        }
        let faces = d.faces.unwrap_or([0.0, 0.0]);
        let (a, x, z) = (diag_name(d.axis), n2s(d.x), n2s(d.z));
        self.face_g(
            f,
            a0,
            a1,
            y0,
            y1,
            -T,
            -1.0,
            d.rooms[0],
            faces[0],
            Some(format!("{a}:{x}:{z}:0")),
            eased,
        );
        self.face_g(
            f,
            a0,
            a1,
            y0,
            y1,
            T,
            1.0,
            d.rooms[1],
            faces[1],
            Some(format!("{a}:{x}:{z}:1")),
            eased,
        );
        if cap {
            let lay = |a: f64, y: f64, o: f64| f.at(a, y, o);
            self.capped(y1, |t| eased_top(t, a0, -T, a1, T, y1, "nx px", Some(&lay)));
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }

    /// Whether a diagonal run continues as a plain wall past one end (room for a shutter).
    pub(super) fn plain_diag_end(&self, d: &DiagonalWall, end: usize) -> bool {
        let ends = diagonal_ends(d.axis, d.x, d.z);
        let [cx, cz] = ends[end];
        let step = if end == 1 { 1.0 } else { -1.0 };
        let next = self.diagonal(
            d.x + step,
            d.z + if d.axis == DiagDir::Dp { step } else { -step },
        );
        let axis_walls = self
            .edges
            .get(Axis::H, cx - 1.0, cz)
            .or(self.edges.get(Axis::H, cx, cz))
            .or(self.edges.get(Axis::V, cx, cz - 1.0))
            .or(self.edges.get(Axis::V, cx, cz));
        next.is_some_and(|n| n.axis == d.axis && n.kind == OpeningKind::Wall)
            && axis_walls.is_none()
            && self.diagonals_at(cx, cz).len() == 2
    }
}
