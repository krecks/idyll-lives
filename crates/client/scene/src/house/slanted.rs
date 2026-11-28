//! Walls that aren't axis-aligned (diagonal walls): a port of web/src/render/shared/slanted.ts.
//!
//! A local wall frame, oriented boards, post outlines where walls of any direction meet, and a hip roof over any
//! convex outline. Coordinates are world metres; 2D points are `[x, z]`; counter-clockwise is ascending `atan2(z, x)`.

use client_base::pmath;
use client_base::protocol_build::DiagonalAxis;

use crate::geometry::{Geo, V3, eased_box};

pub type P2 = [f64; 2];

/// Which half of a tile split by a diagonal a point lies in (0 touches the tile's -z side).
pub fn half_at(axis: DiagonalAxis, fx: f64, fz: f64) -> usize {
    match axis {
        DiagonalAxis::Dp => usize::from(fz >= fx),
        DiagonalAxis::Dn => usize::from(fx + fz >= 1.0),
    }
}

/// Corners (tile-local, 0..1) of half `h` of a tile split by a diagonal, counter-clockwise.
pub fn half_triangle(axis: DiagonalAxis, h: usize) -> [P2; 3] {
    match (axis, h) {
        (DiagonalAxis::Dp, 0) => [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
        (DiagonalAxis::Dp, _) => [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        (DiagonalAxis::Dn, 0) => [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        (DiagonalAxis::Dn, _) => [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    }
}

/// Centre (tile-local) of half `h` of a split tile.
pub fn half_centroid(axis: DiagonalAxis, h: usize) -> P2 {
    let t = half_triangle(axis, h);
    [
        (t[0][0] + t[1][0] + t[2][0]) / 3.0,
        (t[0][1] + t[1][1] + t[2][1]) / 3.0,
    ]
}

/// End points of the diagonal across tile (x, z): `dp` from (x, z), `dn` from (x, z + 1).
pub fn diagonal_ends(axis: DiagonalAxis, x: f64, z: f64) -> [P2; 2] {
    match axis {
        DiagonalAxis::Dp => [[x, z], [x + 1.0, z + 1.0]],
        DiagonalAxis::Dn => [[x, z + 1.0], [x + 1.0, z]],
    }
}

/// A wall's local frame: `a` metres along it from the origin, `d` across (towards `n`, the left-hand normal of `u`), `y` up.
#[derive(Clone, Copy, Debug)]
pub struct WallFrame {
    pub ox: f64,
    pub oz: f64,
    pub ux: f64,
    pub uz: f64,
    pub nx: f64,
    pub nz: f64,
    pub length: f64,
}

impl WallFrame {
    pub fn new(ox: f64, oz: f64, to_x: f64, to_z: f64) -> WallFrame {
        let (dx, dz) = (to_x - ox, to_z - oz);
        let length = pmath::hypot(dx, dz);
        let (ux, uz) = (dx / length, dz / length);
        WallFrame {
            ox,
            oz,
            ux,
            uz,
            nx: -uz,
            nz: ux,
            length,
        }
    }

    pub fn at(&self, a: f64, y: f64, d: f64) -> V3 {
        [
            self.ox + self.ux * a + self.nx * d,
            y,
            self.oz + self.uz * a + self.nz * d,
        ]
    }

    /// Unit normal of the side `sign` (+1: towards `n`, -1: away from it).
    pub fn normal(&self, sign: f64) -> V3 {
        [self.nx * sign, 0.0, self.nz * sign]
    }

    /// Texture coordinate along the wall that lines up across a straight run of segments.
    pub fn u(&self, p: V3) -> f64 {
        p[0] * self.ux + p[2] * self.uz
    }

    /// An oriented box: `a0..a1` along, `y0..y1` up, `d0..d1` across; `skip`: 'pa'/'na' (ends), 'pd'/'nd' (sides), 'py'/'ny'.
    pub fn r#box(
        &self,
        g: &mut Geo,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        d0: f64,
        d1: f64,
        skip: &str,
        every: bool,
    ) {
        let p = |a: f64, y: f64, d: f64| self.at(a, y, d);
        if g.ease > 0.0 {
            let local: Vec<&str> = skip
                .split_whitespace()
                .map(|k| match k {
                    "pa" => "px",
                    "na" => "nx",
                    "pd" => "pz",
                    "nd" => "nz",
                    "py" => "py",
                    "ny" => "ny",
                    _ => "",
                })
                .collect();
            let local = local.join(" ");
            let way = |v: V3| -> V3 {
                [
                    self.ux * v[0] + self.nx * v[2],
                    v[1],
                    self.uz * v[0] + self.nz * v[2],
                ]
            };
            let ease = g.ease;
            let mut f = |pts: &[V3], n: V3, cut: Option<&[[usize; 3]]>| {
                let q: Vec<V3> = pts.iter().map(|p| self.at(p[0], p[1], p[2])).collect();
                match cut {
                    Some(c) => {
                        g.poly_cut(&q, way(n), c);
                    }
                    None => {
                        g.poly(&q, way(n), None, None, None);
                    }
                }
            };
            if eased_box(a0, y0, d0, a1, y1, d1, &local, ease, &mut f, !every) {
                return;
            }
        }
        let uv = |pts: &[V3], along: bool| -> Vec<[f64; 2]> {
            pts.iter()
                .map(|p| {
                    [
                        if along {
                            self.u(*p)
                        } else {
                            p[0] * self.nx + p[2] * self.nz
                        },
                        p[1],
                    ]
                })
                .collect()
        };
        if !skip.contains("py") {
            g.poly(
                &[p(a0, y1, d0), p(a1, y1, d0), p(a1, y1, d1), p(a0, y1, d1)],
                [0.0, 1.0, 0.0],
                None,
                None,
                None,
            );
        }
        if !skip.contains("ny") {
            g.poly(
                &[p(a0, y0, d0), p(a1, y0, d0), p(a1, y0, d1), p(a0, y0, d1)],
                [0.0, -1.0, 0.0],
                None,
                None,
                None,
            );
        }
        let side = |g: &mut Geo, d: f64, sign: f64| {
            let pts = [p(a0, y0, d), p(a1, y0, d), p(a1, y1, d), p(a0, y1, d)];
            g.poly(&pts, self.normal(sign), Some(&uv(&pts, true)), None, None);
        };
        if !skip.contains("pd") {
            side(g, d1, 1.0);
        }
        if !skip.contains("nd") {
            side(g, d0, -1.0);
        }
        let end = |g: &mut Geo, a: f64, sign: f64| {
            let pts = [p(a, y0, d0), p(a, y0, d1), p(a, y1, d1), p(a, y1, d0)];
            g.poly(
                &pts,
                [self.ux * sign, 0.0, self.uz * sign],
                Some(&uv(&pts, false)),
                None,
                None,
            );
        };
        if !skip.contains("pa") {
            end(g, a1, 1.0);
        }
        if !skip.contains("na") {
            end(g, a0, -1.0);
        }
    }

    /// A rectangle on the wall plane at offset `d` (facing side `sign`), with UVs along the wall.
    pub fn face(
        &self,
        g: &mut Geo,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        d: f64,
        sign: f64,
        alphas: Option<&[f64]>,
    ) {
        let pts = [
            self.at(a0, y0, d),
            self.at(a1, y0, d),
            self.at(a1, y1, d),
            self.at(a0, y1, d),
        ];
        let uvs: Vec<[f64; 2]> = pts.iter().map(|p| [self.u(*p), p[1]]).collect();
        g.poly(&pts, self.normal(sign), Some(&uvs), alphas, None);
    }
}

/// Outline of the post where walls meet at grid corner `p`: each wall (unit direction, ascending angle) `t` thick,
/// starting `t` from the corner; neighbours joined by mitres; a free end (or a gap over 270°) closed square. Counter-clockwise.
pub fn post_outline(p: P2, dirs: &[P2], t: f64) -> Vec<P2> {
    let mut out = Vec::new();
    let n = dirs.len();
    let ang: Vec<f64> = dirs.iter().map(|[x, z]| pmath::atan2(*z, *x)).collect();
    for i in 0..n {
        let [ux, uz] = dirs[i];
        let (lx, lz) = (-uz, ux);
        out.push([p[0] + ux * t - lx * t, p[1] + uz * t - lz * t]);
        out.push([p[0] + ux * t + lx * t, p[1] + uz * t + lz * t]);
        let j = (i + 1) % n;
        let mut gap = ang[j] - ang[i];
        if gap <= 1e-6 {
            gap += std::f64::consts::PI * 2.0;
        }
        let [vx, vz] = dirs[j];
        let (mx, mz) = (-vz, vx);
        if (gap - std::f64::consts::PI).abs() < 1e-3 {
            continue;
        }
        if gap < std::f64::consts::PI * 1.5 + 1e-3 {
            let ax = p[0] + lx * t;
            let az = p[1] + lz * t;
            let bx = p[0] - mx * t;
            let bz = p[1] - mz * t;
            let den = ux * vz - uz * vx;
            if den.abs() < 1e-9 {
                continue;
            }
            let k = ((bx - ax) * vz - (bz - az) * vx) / den;
            out.push([ax + ux * k, az + uz * k]);
        } else {
            out.push([p[0] - ux * t + lx * t, p[1] - uz * t + lz * t]);
            out.push([p[0] - vx * t - mx * t, p[1] - vz * t - mz * t]);
        }
    }
    out
}

/// Signed area (positive counter-clockwise).
pub fn area(poly: &[P2]) -> f64 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let [x0, z0] = poly[i];
        let [x1, z1] = poly[(i + 1) % poly.len()];
        s += x0 * z1 - x1 * z0;
    }
    s / 2.0
}

/// Convex hull, counter-clockwise, without collinear points (monotone chain).
pub fn convex_hull(points: &[P2]) -> Vec<P2> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| {
        (a[0] - b[0])
            .partial_cmp(&0.0)
            .unwrap()
            .then((a[1] - b[1]).partial_cmp(&0.0).unwrap())
    });
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: P2, a: P2, b: P2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<P2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-9 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<P2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-9 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Keeps the part of a convex polygon where `a·x + b·z + c <= 0` (Sutherland–Hodgman, one plane).
fn clip(poly: &[P2], a: f64, b: f64, c: f64) -> Vec<P2> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        let fp = a * p[0] + b * p[1] + c;
        let fq = a * q[0] + b * q[1] + c;
        if fp <= 0.0 {
            out.push(p);
        }
        if (fp < 0.0 && fq > 0.0) || (fp > 0.0 && fq < 0.0) {
            let t = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// Offsets a convex counter-clockwise polygon outwards by `d` (mitred corners).
pub fn offset_convex(poly: &[P2], d: f64) -> Vec<P2> {
    let n = poly.len();
    let lines: Vec<[f64; 4]> = (0..n)
        .map(|i| {
            let (p, q) = (poly[i], poly[(i + 1) % n]);
            let len = pmath::hypot(q[0] - p[0], q[1] - p[1]);
            let ox = (q[1] - p[1]) / len;
            let oz = -(q[0] - p[0]) / len;
            [
                p[0] + ox * d,
                p[1] + oz * d,
                (q[0] - p[0]) / len,
                (q[1] - p[1]) / len,
            ]
        })
        .collect();
    (0..n)
        .map(|i| {
            let l = lines[i];
            let m = lines[(i + n - 1) % n];
            let den = m[2] * l[3] - m[3] * l[2];
            if den.abs() < 1e-9 {
                return [l[0], l[1]];
            }
            let k = ((l[0] - m[0]) * l[3] - (l[1] - m[1]) * l[2]) / den;
            [m[0] + m[2] * k, m[1] + m[3] * k]
        })
        .collect()
}

/// Hip roof over a convex counter-clockwise outline of wall centre lines (eave height plus `pitch` × the distance to
/// the nearest eave); the underside through the walls' outer top edge, overhanging `overhang`. Shingles into `roof`,
/// soffits and fascias into `trim`.
pub fn add_hip_polygon(
    outline: &[P2],
    roof: &mut Geo,
    trim: &mut Geo,
    base: f64,
    t: f64,
    overhang: f64,
    pitch: f64,
    thickness: f64,
) {
    let eaves = offset_convex(outline, t + overhang);
    let n = eaves.len();
    if n < 3 {
        return;
    }
    let ye = base - overhang * pitch;
    let slope = (1.0 + pitch * pitch).sqrt();
    struct Edge {
        p: P2,
        q: P2,
        dx: f64,
        dz: f64,
        ix: f64,
        iz: f64,
        c: f64,
    }
    let edges: Vec<Edge> = (0..n)
        .map(|i| {
            let (p, q) = (eaves[i], eaves[(i + 1) % n]);
            let len = pmath::hypot(q[0] - p[0], q[1] - p[1]);
            let dx = (q[0] - p[0]) / len;
            let dz = (q[1] - p[1]) / len;
            let (ix, iz) = (-dz, dx);
            Edge {
                p,
                q,
                dx,
                dz,
                ix,
                iz,
                c: -(ix * p[0] + iz * p[1]),
            }
        })
        .collect();
    for i in 0..n {
        let e = &edges[i];
        let mut facet = eaves.clone();
        let mut j = 0;
        while j < n && facet.len() >= 3 {
            if j != i {
                let f = &edges[j];
                facet = clip(&facet, e.ix - f.ix, e.iz - f.iz, e.c - f.c);
            }
            j += 1;
        }
        if facet.len() < 3 || area(&facet).abs() < 1e-4 {
            continue;
        }
        let dist = |p: P2| 0f64.max(e.ix * p[0] + e.iz * p[1] + e.c);
        let bottom: Vec<V3> = facet
            .iter()
            .map(|p| [p[0], ye + pitch * dist(*p), p[1]])
            .collect();
        let top: Vec<V3> = bottom
            .iter()
            .map(|p| [p[0], p[1] + thickness, p[2]])
            .collect();
        let len = pmath::hypot(pitch, 1.0);
        let up = [(-e.ix * pitch) / len, 1.0 / len, (-e.iz * pitch) / len];
        let uvs: Vec<[f64; 2]> = facet
            .iter()
            .map(|p| [p[0] * e.dx + p[1] * e.dz, dist(*p) * slope])
            .collect();
        roof.poly(&top, up, Some(&uvs), None, None);
        trim.poly(&bottom, [-up[0], -up[1], -up[2]], None, None, None);
        let out = [-e.ix, 0.0, -e.iz];
        trim.poly(
            &[
                [e.p[0], ye, e.p[1]],
                [e.q[0], ye, e.q[1]],
                [e.q[0], ye + thickness, e.q[1]],
                [e.p[0], ye + thickness, e.p[1]],
            ],
            out,
            None,
            None,
            None,
        );
    }
}
