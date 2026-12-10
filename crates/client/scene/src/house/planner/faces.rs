//! A wall's faces and segments drawn into the buckets, and the floor's tone under them.

use super::*;

impl<'w> Build<'w> {
    pub(super) fn bucket(&mut self, b: Bucket) -> &mut Geo {
        match b {
            Bucket::Ext => &mut self.ext,
            Bucket::Covered(i) => &mut self.covered[i],
        }
    }

    pub(super) fn wall_geos(&mut self, f: impl Fn(&mut Geo)) {
        for g in [
            &mut self.ext,
            &mut self.int,
            &mut self.wainscot,
            &mut self.stone,
            &mut self.trim,
            &mut self.ao,
        ] {
            f(g);
        }
        for g in &mut self.covered {
            f(g);
        }
    }

    /// The bucket for a covering (0: none, the automatic look), tinted.
    pub(super) fn cover_geo(&mut self, cover: f64) -> Option<Bucket> {
        if cover == 0.0 || cover.is_nan() {
            return None;
        }
        let c = self.planner.looks.coverings.get((cover - 1.0) as usize)?;
        let i = finish_index(c.finish);
        self.covered[i].color(&c.color, 1.0);
        Some(Bucket::Covered(i))
    }

    /// The recorded surface `key`, cut like the wall being drawn.
    pub(super) fn surface(&mut self, key: String) -> &mut Geo {
        let (kind, a, b) = (self.ext.kind, self.ext.mask_a, self.ext.mask_b);
        let g = self.faces.entry(key, Geo::new);
        g.cutting(kind, a, b);
        g
    }

    /// One wall face (a rectangle on the plane of a wall side) from `a0` to `a1` along, `y0` to `y1` high, facing `n`
    /// into room `r`; `key` names it in the surfaces; `butt`: ends that go on in its plane; `eased`: its surface stops
    /// that far short of `y1`; `cut`: an end that is an indoor outside corner.
    pub(super) fn face(
        &mut self,
        axis: Axis,
        plane: f64,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        n: V3,
        r: f64,
        cover: f64,
        key: Option<String>,
        butt: &str,
        eased: f64,
        cut: [f64; 2],
    ) {
        let h = WALL_HEIGHT;
        let p = |a: f64, y: f64| -> V3 {
            if axis == Axis::H {
                [a, y, plane]
            } else {
                [plane, y, a]
            }
        };
        let yt = y1 - eased;
        let free = format!(
            "{} {}",
            if butt.contains("a0") { "" } else { "a0" },
            if butt.contains("a1") { "" } else { "a1" }
        );
        let k0 = ((a0 + a1) / 2.0 + 1e-6).floor();
        let meets = |k: f64| {
            let r = |v: f64| client_base::js::round(v);
            if axis == Axis::H {
                self.edges
                    .get(
                        Axis::V,
                        k,
                        r(if n[2] < 0.0 {
                            plane + T - 1.0
                        } else {
                            plane - T
                        }),
                    )
                    .is_some()
            } else {
                self.edges
                    .get(
                        Axis::H,
                        r(if n[0] < 0.0 {
                            plane + T - 1.0
                        } else {
                            plane - T
                        }),
                        k,
                    )
                    .is_some()
            }
        };
        let corners: Vec<f64> = [k0, k0 + 1.0].into_iter().filter(|k| meets(*k)).collect();
        let tone = |a: f64, y: f64| {
            let c = if corners.is_empty() {
                9.0
            } else {
                corners
                    .iter()
                    .map(|k| (a - k).abs())
                    .fold(f64::INFINITY, f64::min)
            };
            wall_tone(
                y,
                c,
                if axis == Axis::H { a } else { plane },
                if axis == Axis::H { plane } else { a },
            )
        };
        let split = !corners.is_empty();
        let own = self.cover_geo(cover);
        let mark = |b: &mut Build, y0: f64, y1: f64| {
            if let Some(key) = &key
                && y1 > y0
            {
                let s = |a: f64, y: f64| -> V3 {
                    if axis == Axis::H {
                        [a, y, plane + n[2] * PROUD]
                    } else {
                        [plane + n[0] * PROUD, y, a]
                    }
                };
                b.surface(key.clone()).poly(
                    &[s(a0, y0), s(a1, y0), s(a1, y1), s(a0, y1)],
                    n,
                    None,
                    None,
                    None,
                );
            }
        };
        let lay = lay_on(axis, plane, n);
        if r == 0.0 {
            let q = |a: f64, y: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, y, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, y, a]
                }
            };
            let plinth = self.plinth;
            if y0 < plinth {
                if plinth < y1 {
                    board(
                        &mut self.stone,
                        &lay,
                        a0,
                        a1,
                        y0,
                        plinth,
                        0.03,
                        &format!("y1 {free}"),
                        &format!("y0 {butt}"),
                        None,
                        None,
                    );
                } else {
                    self.stone.poly(
                        &[
                            p(a0, y0),
                            p(a1, y0),
                            p(a1, plinth.min(y1)),
                            p(a0, plinth.min(y1)),
                        ],
                        n,
                        None,
                        None,
                        None,
                    );
                }
            }
            let yb = y0.max(plinth);
            if yt > yb {
                self.bucket(own.unwrap_or(Bucket::Ext)).poly(
                    &[p(a0, yb), p(a1, yb), p(a1, yt), p(a0, yt)],
                    n,
                    None,
                    None,
                    None,
                );
            }
            mark(self, yb, yt);
            if y1 >= h - 0.01 {
                let k = self.trim.kind;
                self.trim.kind = Cut::Hide;
                let shifted = |a: f64, y: f64, d: f64| lay(a, y, d - eased);
                let l: Lay = if eased != 0.0 { &shifted } else { &lay };
                board(
                    &mut self.trim,
                    l,
                    a0,
                    a1,
                    h - 0.2,
                    h.min(y1),
                    0.025 + eased,
                    &format!("y1 {free}"),
                    &format!("y0 {butt}"),
                    None,
                    None,
                );
                self.trim.kind = k;
            }
            if y0 < 0.01 {
                self.ao.poly(
                    &[
                        q(a0, 0.012, 0.0),
                        q(a1, 0.012, 0.0),
                        q(a1, 0.012, 0.45),
                        q(a0, 0.012, 0.45),
                    ],
                    [0.0, 1.0, 0.0],
                    None,
                    Some(&[0.32, 0.32, 0.0, 0.0]),
                    None,
                );
            }
            return;
        }
        mark(self, y0, yt);
        match own {
            Some(b) => toned_face(
                self.bucket(b),
                &p,
                a0,
                a1,
                y0,
                yt,
                n,
                &tone,
                split,
                None,
                cut,
            ),
            None => {
                let tint = self.room_wall(r);
                let bath = self.kinds.get(&(r as i64)) == Some(&RoomKind::Bath);
                let sp = if bath { 1.25f64.max(y0).min(yt) } else { y0 };
                if sp > y0 {
                    toned_face(
                        self.wainscot.color("#F4F4F2", 1.0),
                        &p,
                        a0,
                        a1,
                        y0,
                        sp,
                        n,
                        &tone,
                        split,
                        None,
                        cut,
                    );
                }
                if yt > sp {
                    toned_face(
                        self.int.color(tint, 1.0),
                        &p,
                        a0,
                        a1,
                        sp,
                        yt,
                        n,
                        &tone,
                        split,
                        None,
                        cut,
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
                &format!("y1 {free}"),
                &format!("y0 {butt}"),
                None,
                None,
            );
            let q = |a: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, 0.013, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, 0.013, a]
                }
            };
            self.ao.poly(
                &[q(a0, 0.014), q(a1, 0.014), q(a1, 0.34), q(a0, 0.34)],
                [0.0, 1.0, 0.0],
                None,
                Some(&[0.3, 0.3, 0.0, 0.0]),
                None,
            );
        }
    }

    /// A wall's top, drawn by `draw` in the cut wall's tone (a half wall's a ledge, finished as the trim is).
    pub(super) fn capped(&mut self, y: f64, draw: impl FnOnce(&mut Geo)) {
        if (y - HALF_WALL_HEIGHT).abs() > 0.01 {
            self.trim.color(&HOUSE_LOOK.cap, 1.0);
        }
        draw(&mut self.trim);
        self.trim.color(TRIM, 1.0);
    }

    /// Both faces, the cap and the cutaway data of one wall segment from `s0` to `s1` along the edge.
    pub(super) fn segment(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        y0: f64,
        y1: f64,
        kind: u32,
        s0: Option<f64>,
        s1: Option<f64>,
        cap: bool,
    ) {
        let mask = self.edge_mask(axis, x, z);
        self.wall_geos(|g| {
            g.cutting(kind, mask, LOOK::All);
        });
        let base = if axis == Axis::H { x } else { z };
        let a0 = s0.unwrap_or(base + T);
        let a1 = s1.unwrap_or(base + 1.0 - T);
        let [c0, c1] = self.look_of(axis, x, z).faces.unwrap_or([0.0, 0.0]);
        let eased = if cap { CHAMFER } else { 0.0 };
        if cap {
            self.wall_geos(|g| {
                g.sink_under(Some(y1), CHAMFER);
            });
        }
        let (a, xs, zs) = (axis_name(axis), n2s(x), n2s(z));
        if axis == Axis::H {
            let (r0, r1) = (
                self.room_p(x + 0.5, z - 0.25),
                self.room_p(x + 0.5, z + 0.25),
            );
            self.face(
                Axis::H,
                z - T,
                a0,
                a1,
                y0,
                y1,
                [0.0, 0.0, -1.0],
                r0,
                c0,
                Some(format!("{a}:{xs}:{zs}:0")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            self.face(
                Axis::H,
                z + T,
                a0,
                a1,
                y0,
                y1,
                [0.0, 0.0, 1.0],
                r1,
                c1,
                Some(format!("{a}:{xs}:{zs}:1")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            if cap {
                self.capped(y1, |t| {
                    eased_top(t, a0, z - T, a1, z + T, y1, "nx px", None)
                });
            }
        } else {
            let (r0, r1) = (
                self.room_p(x - 0.25, z + 0.5),
                self.room_p(x + 0.25, z + 0.5),
            );
            self.face(
                Axis::V,
                x - T,
                a0,
                a1,
                y0,
                y1,
                [-1.0, 0.0, 0.0],
                r0,
                c0,
                Some(format!("{a}:{xs}:{zs}:0")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            self.face(
                Axis::V,
                x + T,
                a0,
                a1,
                y0,
                y1,
                [1.0, 0.0, 0.0],
                r1,
                c1,
                Some(format!("{a}:{xs}:{zs}:1")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            if cap {
                self.capped(y1, |t| {
                    eased_top(t, x - T, a0, x + T, a1, y1, "nz pz", None)
                });
            }
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }

    /// A floor's tone at a point: darker at the foot of the walls, palest before a doorway, in patches (kept per point).
    pub(super) fn floor_tone(&self, cache: &mut HashMap<i64, V3>, px: f64, pz: f64) -> V3 {
        let r = client_base::js::round;
        let key = (r(pz * 2.0) * (self.w * 2.0 + 3.0) + r(px * 2.0)) as i64;
        if let Some(t) = cache.get(&key) {
            return *t;
        }
        let l = &*HOUSE_LOOK;
        let (mut wall, mut door) = (9f64, 9f64);
        let (tx, tz) = (px.floor(), pz.floor());
        let mut ez = tz - 2.0;
        while ez <= tz + 3.0 {
            let mut ex = tx - 2.0;
            while ex <= tx + 3.0 {
                let (hk, vk, dg) = (
                    self.edges.get(Axis::H, ex, ez),
                    self.edges.get(Axis::V, ex, ez),
                    self.diagonal(ex, ez),
                );
                match hk {
                    Some(EdgeKind::Door) => {
                        door = door.min(segment_distance(px, pz, ex + 0.2, ez, ex + 0.8, ez))
                    }
                    Some(_) => wall = wall.min(segment_distance(px, pz, ex, ez, ex + 1.0, ez)),
                    None => {}
                }
                match vk {
                    Some(EdgeKind::Door) => {
                        door = door.min(segment_distance(px, pz, ex, ez + 0.2, ex, ez + 0.8))
                    }
                    Some(_) => wall = wall.min(segment_distance(px, pz, ex, ez, ex, ez + 1.0)),
                    None => {}
                }
                if let Some(dg) = dg {
                    let [a, b] = diagonal_ends(dg.axis, dg.x, dg.z);
                    let far = segment_distance(px, pz, a[0], a[1], b[0], b[1]);
                    if dg.kind == OpeningKind::Door {
                        door = door.min(far);
                    } else {
                        wall = wall.min(far);
                    }
                }
                ex += 1.0;
            }
            ez += 1.0;
        }
        let worn = (1.0 - smoothstep(0.2, l.floor_wear_reach, door)) * l.floor_wear;
        let foot = (1.0 - smoothstep(0.0, l.floor_reach, wall)) * (1.0 - worn);
        let vary = (value_noise(px / 2.6, pz / 2.6, 577.0, 0.0) - 0.5) * 2.0 * l.floor_vary;
        let mid = l.floor_mid + (1.0 - l.floor_mid) * worn;
        let tone = tone_tint(
            mid * (1.0 - l.floor_wall * foot) * (1.0 + vary * (1.0 - worn)),
            l.floor_warm,
        );
        cache.insert(key, tone);
        tone
    }
}
