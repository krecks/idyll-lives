//! The street's plain-finish painter (`render/shared/street.ts` `Painter`): a frame at (x, z) turned `yaw` (its heights
//! sheared along its +z by `rise`, a deck that climbs), and the polygons, boxes and tubes drawn in it into a `Geo`, in a
//! plain finish (colour, roughness and metalness in the vertex alpha: `encode_finish`). The TS's `ground` (the land under
//! a frame, added to its height) is the caller's: it adds it to `y` (`at_on`), so a planned part keeps no borrow of it.

use crate::geometry::{Geo, V3, eased_box, encode_finish};
use client_base::pmath;

#[derive(Clone)]
pub struct Painter {
    pub geo: Geo,
    ox: f64,
    oy: f64,
    oz: f64,
    c: f64,
    s: f64,
    rise: f64,
}

/// A polygon written by `eased_box`: its points, its normal, its cut into triangles if it has one.
type Written = (Vec<V3>, V3, Option<Vec<[usize; 3]>>);

/// A round part's rim shows hard (`cargo check-glb`'s edges) only where it and its cap are this wide or more (m).
const EASED_RIM: f64 = 0.012;

/// `Math.sign`.
fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

impl Painter {
    pub fn new(geo: Geo) -> Painter {
        Painter {
            geo,
            ox: 0.0,
            oy: 0.0,
            oz: 0.0,
            c: 1.0,
            s: 0.0,
            rise: 0.0,
        }
    }

    /// The frame at (x, z) turned `yaw`, `y` up.
    pub fn at(&mut self, x: f64, z: f64, yaw: f64, y: f64) -> &mut Self {
        self.at_rise(x, z, yaw, y, 0.0)
    }

    /// The frame at (x, z) turned `yaw`, `y` up on the ground there (`ground`, the TS painter's own).
    pub fn at_on(
        &mut self,
        x: f64,
        z: f64,
        yaw: f64,
        y: f64,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
    ) -> &mut Self {
        self.at_rise(x, z, yaw, y + ground.map_or(0.0, |g| g(x, z)), 0.0)
    }

    /// `at`, its heights sheared along its +z by `rise` a metre (a deck that climbs).
    pub fn at_rise(&mut self, x: f64, z: f64, yaw: f64, y: f64, rise: f64) -> &mut Self {
        self.ox = x;
        self.oy = y;
        self.oz = z;
        self.c = pmath::cos(yaw);
        self.s = pmath::sin(yaw);
        self.rise = rise;
        self
    }

    pub fn paint(&mut self, hex: &str, rough: f64, metal: f64) -> &mut Self {
        self.geo.color(hex, encode_finish(rough, metal));
        self
    }

    pub fn p(&self, x: f64, y: f64, z: f64) -> V3 {
        [
            self.ox + x * self.c + z * self.s,
            self.oy + y + z * self.rise,
            self.oz - x * self.s + z * self.c,
        ]
    }

    pub fn n(&self, x: f64, y: f64, z: f64) -> V3 {
        [x * self.c + z * self.s, y, -x * self.s + z * self.c]
    }

    pub fn poly(&mut self, pts: &[V3], n: V3) -> &mut Self {
        let q: Vec<V3> = pts.iter().map(|q| self.p(q[0], q[1], q[2])).collect();
        let n = self.n(n[0], n[1], n[2]);
        self.geo.poly(&q, n, None, None, None);
        self
    }

    /// An axis-aligned box; `skip` lists faces to omit ('px', 'nx', 'py', 'ny', 'pz', 'nz').
    #[allow(clippy::too_many_arguments)]
    pub fn r#box(
        &mut self,
        x0: f64,
        y0: f64,
        z0: f64,
        x1: f64,
        y1: f64,
        z1: f64,
        skip: &str,
    ) -> &mut Self {
        let ease = self.geo.ease;
        // (`eased_box` writes through a closure; the painter's own state is borrowed, so its polygons are gathered first.)
        let mut list: Vec<Written> = Vec::new();
        let mut collect = |pts: &[V3], n: V3, cut: Option<&[[usize; 3]]>| {
            list.push((pts.to_vec(), n, cut.map(|c| c.to_vec())))
        };
        if eased_box(x0, y0, z0, x1, y1, z1, skip, ease, &mut collect, true) {
            for (pts, n, cut) in list {
                match cut {
                    None => {
                        self.poly(&pts, n);
                    }
                    Some(cut) => {
                        let q: Vec<V3> = pts.iter().map(|q| self.p(q[0], q[1], q[2])).collect();
                        let n = self.n(n[0], n[1], n[2]);
                        self.geo.poly_cut(&q, n, &cut);
                    }
                }
            }
            return self;
        }
        let has = |f: &str| !skip.contains(f);
        if has("py") {
            self.poly(
                &[[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [0.0, 1.0, 0.0],
            );
        }
        if has("ny") {
            self.poly(
                &[[x0, y0, z0], [x0, y0, z1], [x1, y0, z1], [x1, y0, z0]],
                [0.0, -1.0, 0.0],
            );
        }
        if has("nz") {
            self.poly(
                &[[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                [0.0, 0.0, -1.0],
            );
        }
        if has("pz") {
            self.poly(
                &[[x0, y0, z1], [x0, y1, z1], [x1, y1, z1], [x1, y0, z1]],
                [0.0, 0.0, 1.0],
            );
        }
        if has("nx") {
            self.poly(
                &[[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]],
                [-1.0, 0.0, 0.0],
            );
        }
        if has("px") {
            self.poly(
                &[[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                [1.0, 0.0, 0.0],
            );
        }
        self
    }

    /// A tube (frustum) along `axis` from a0 (radius r0) to a1 (radius r1), centred on (cu, cv), with its caps: the
    /// other two axes in x, y, z order.
    #[allow(clippy::too_many_arguments)]
    pub fn tube(
        &mut self,
        axis: char,
        a0: f64,
        a1: f64,
        cu: f64,
        cv: f64,
        r0: f64,
        r1: f64,
        seg: usize,
        caps: bool,
    ) -> &mut Self {
        self.tube_part(
            axis,
            a0,
            a1,
            cu,
            cv,
            r0,
            r1,
            seg,
            caps,
            0.0,
            std::f64::consts::PI * 2.0,
        )
    }

    /// `tube`, swept only from `from` to `to` (radians, from the first of the other axes towards the second).
    #[allow(clippy::too_many_arguments)]
    pub fn tube_part(
        &mut self,
        axis: char,
        a0: f64,
        a1: f64,
        cu: f64,
        cv: f64,
        r0: f64,
        r1: f64,
        seg: usize,
        caps: bool,
        from: f64,
        to: f64,
    ) -> &mut Self {
        let full = to - from >= std::f64::consts::PI * 2.0 - 1e-6;
        if self.geo.ease > 0.0
            && caps
            && self.eased_tube(axis, a0, a1, cu, cv, r0, r1, seg, from, to)
        {
            return self;
        }
        let segf = seg as f64;
        let slope = (r0 - r1) / (a1 - a0).abs().max(1e-6) * sign(a1 - a0);
        for i in 0..seg {
            let t0 = from + ((to - from) * i as f64) / segf;
            let t1 = from + ((to - from) * (i + 1) as f64) / segf;
            let tm = (t0 + t1) / 2.0;
            let (cu0, cv0, cu1, cv1) = (
                pmath::cos(t0),
                pmath::sin(t0),
                pmath::cos(t1),
                pmath::sin(t1),
            );
            let len = pmath::hypot(1.0, slope);
            let n = pt(
                axis,
                slope / len,
                pmath::cos(tm) / len,
                pmath::sin(tm) / len,
            );
            self.poly(
                &[
                    pt(axis, a0, cu + cu0 * r0, cv + cv0 * r0),
                    pt(axis, a0, cu + cu1 * r0, cv + cv1 * r0),
                    pt(axis, a1, cu + cu1 * r1, cv + cv1 * r1),
                    pt(axis, a1, cu + cu0 * r1, cv + cv0 * r1),
                ],
                n,
            );
        }
        if caps {
            for (a, r, sgn) in [(a0, r0, -sign(a1 - a0)), (a1, r1, sign(a1 - a0))] {
                if r <= 0.001 {
                    continue;
                }
                let mut pts: Vec<V3> = Vec::new();
                if !full {
                    pts.push(pt(axis, a, cu, cv));
                }
                for i in 0..=seg {
                    if full && i == seg {
                        break;
                    }
                    let t = from + ((to - from) * i as f64) / segf;
                    pts.push(pt(axis, a, cu + pmath::cos(t) * r, cv + pmath::sin(t) * r));
                }
                self.poly(&pts, pt(axis, sgn, 0.0, 0.0));
            }
        }
        self
    }

    /// A whole tube with its caps on a mesh that eases: each cap's rim the gate would find hard (its sides 5 cm or more
    /// round, it and the cap 12 mm or more across) drawn back to a 45° shoulder, as a box's edges are chamfered. False,
    /// nothing written, where no rim is.
    #[allow(clippy::too_many_arguments)]
    fn eased_tube(
        &mut self,
        axis: char,
        a0: f64,
        a1: f64,
        cu: f64,
        cv: f64,
        r0: f64,
        r1: f64,
        seg: usize,
        from: f64,
        to: f64,
    ) -> bool {
        let ease = self.geo.ease;
        let d = sign(a1 - a0);
        let length = (a1 - a0).abs();
        let full = to - from >= std::f64::consts::PI * 2.0 - 1e-6;
        let segf = seg as f64;
        let shows = |r: f64| {
            r >= EASED_RIM
                && length >= EASED_RIM
                && if full {
                    2.0 * r * pmath::sin(std::f64::consts::PI / segf) >= 0.05
                } else {
                    r * (to - from) >= 0.05
                }
        };
        let e = |r: f64| {
            if shows(r) {
                ease.min(r * 0.3).min(length * 0.3)
            } else {
                0.0
            }
        };
        let (e0, e1) = (e(r0), e(r1));
        if e0 == 0.0 && e1 == 0.0 {
            return false;
        }
        let at = |a: f64| r0 + ((r1 - r0) * (a - a0)) / (a1 - a0);
        let (s0, s1) = (a0 + d * e0, a1 - d * e1);
        self.geo.easing(0.0);
        if e0 != 0.0 {
            self.tube_part(axis, a0, s0, cu, cv, r0 - e0, at(s0), seg, false, from, to);
        }
        self.tube_part(axis, s0, s1, cu, cv, at(s0), at(s1), seg, false, from, to);
        if e1 != 0.0 {
            self.tube_part(axis, s1, a1, cu, cv, at(s1), r1 - e1, seg, false, from, to);
        }
        self.geo.easing(ease);
        for (a, r, n) in [(a0, r0 - e0, -d), (a1, r1 - e1, d)] {
            if r <= 0.001 {
                continue;
            }
            let mut ring: Vec<V3> = if full {
                Vec::new()
            } else {
                vec![pt(axis, a, cu, cv)]
            };
            for i in 0..(if full { seg } else { seg + 1 }) {
                let t = from + ((to - from) * i as f64) / segf;
                ring.push(pt(axis, a, cu + pmath::cos(t) * r, cv + pmath::sin(t) * r));
            }
            self.poly(&ring, pt(axis, n, 0.0, 0.0));
        }
        true
    }
}

/// A point with `a` along `axis` and the other two in x, y, z order.
fn pt(axis: char, a: f64, u: f64, v: f64) -> V3 {
    match axis {
        'x' => [a, u, v],
        'y' => [u, a, v],
        _ => [u, v, a],
    }
}
