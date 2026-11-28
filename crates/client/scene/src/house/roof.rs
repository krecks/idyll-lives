//! Roofs and gutters (house.ts `addRoofShaped`, `addFlatRoof`, `addRoof`, `addRoofArea`, `capCourse`, `gutter`, `pipe`,
//! `downpipe`, `capShingles`, `Creases`, `indoorAreas`, `indoorRects`).

use client_base::content_types_b::RoofShape;
use client_base::pmath;
use client_base::protocol_build::Axis;

use super::boards::CHAMFER;
use super::{HOUSE_LOOK, Ordered, P2, ROOF_THICKNESS, T};
use crate::geometry::{EASE, Geo, V3, facing, planar_uv};

/// A rectangle of wall centre lines: x0, z0, x1, z1.
pub(super) type Rect = [f64; 4];

/// How far a hip's cap shingles reach down each slope from the hip (m).
const HIP_CAP: f64 = 0.14;
/// How far a valley's flashing reaches up each slope from the valley (m).
const VALLEY: f64 = 0.11;

/// A gutter (m): out from the fascia, how deep, how far under the fascia's top its rim is, its rim's chamfer; a
/// downpipe's radius, how far along the wall from the corner, how far off the wall's face its middle is.
pub(super) struct GutterSize {
    pub wide: f64,
    deep: f64,
    under: f64,
    chamfer: f64,
    pipe: f64,
    along: f64,
    off: f64,
}
pub(super) const GUTTER: GutterSize = GutterSize {
    wide: 0.11,
    deep: 0.08,
    under: 0.02,
    chamfer: 0.004,
    pipe: 0.034,
    along: 0.22,
    off: 0.05,
};
/// The inside of a gutter, seen from above.
const GUTTER_SHADE: &str = "#77726B";

/// What an eave's gutters ask of the house they are on (`add_roof`, `add_roof_area`).
pub struct Gutters<'a> {
    /// Whether the tile (x, z) beside the roof is outdoors: an eave over it has a gutter (none: every eave has).
    pub open: Option<&'a dyn Fn(f64, f64) -> bool>,
    /// The height a downpipe ends at on the wall on edge (axis, x, z), on its side `out`, or None where none can stand.
    pub foot: &'a dyn Fn(Axis, f64, f64, f64) -> Option<f64>,
}

/// A roof of `shape` (gable, hip or flat) over a rectangle of wall centre lines.
pub(super) fn add_roof_shaped(
    rect: Rect,
    shape: RoofShape,
    pitch: f64,
    roof: &mut Geo,
    trim: &mut Geo,
    gables: &mut Geo,
    base: f64,
    overhang: f64,
    gutters: Option<&Gutters>,
) {
    if shape == RoofShape::Flat {
        add_flat_roof(rect, roof, trim, base);
    } else {
        add_roof(
            rect,
            shape == RoofShape::Hip,
            roof,
            trim,
            gables,
            base,
            overhang,
            pitch,
            None,
            gutters,
        );
    }
}

/// A flat roof: a slab just over the walls with a small overhang, edged with a fascia.
fn add_flat_roof(rect: Rect, roof: &mut Geo, trim: &mut Geo, base: f64) {
    let o = 0.16;
    let (a0, b0, a1, b1) = (
        rect[0] - T - o,
        rect[1] - T - o,
        rect[2] + T + o,
        rect[3] + T + o,
    );
    let (wr, wt) = (roof.ease, trim.ease);
    roof.easing(EASE).r#box(
        a0 + 0.02,
        base,
        b0 + 0.02,
        a1 - 0.02,
        base + 0.16,
        b1 - 0.02,
        "ny",
        false,
    );
    trim.easing(EASE)
        .r#box(a0, base - 0.04, b0, a1, base + 0.2, b1, "py", false);
    roof.easing(wr);
    trim.easing(wt);
}

fn tone(g: &mut Geo, k: f64) -> (f64, f64, f64) {
    let was = (g.r, g.g, g.b);
    g.r *= k;
    g.g *= k;
    g.b *= k;
    was
}

fn untone(g: &mut Geo, (r, gg, b): (f64, f64, f64)) {
    g.r = r;
    g.g = gg;
    g.b = b;
}

/// Pitched roof over a rectangle of wall centre lines: the underside through the walls' outer top edge, overhanging
/// `overhang`; gable ends closed with wall cladding; the ridge along the longer side (or as `ridge_along_x` says).
pub fn add_roof(
    rect: Rect,
    hip: bool,
    roof: &mut Geo,
    trim: &mut Geo,
    gables: &mut Geo,
    base: f64,
    overhang: f64,
    pitch: f64,
    ridge_along_x: Option<bool>,
    gutters: Option<&Gutters>,
) {
    let [rx0, rz0, rx1, rz1] = rect;
    let along_x = ridge_along_x.unwrap_or(rx1 - rx0 >= rz1 - rz0);
    let a0 = (if along_x { rx0 } else { rz0 }) - T;
    let a1 = (if along_x { rx1 } else { rz1 }) + T;
    let b0 = (if along_x { rz0 } else { rx0 }) - T;
    let b1 = (if along_x { rz1 } else { rx1 }) + T;
    let p = |a: f64, y: f64, b: f64| -> V3 { if along_x { [a, y, b] } else { [b, y, a] } };
    let h = base;
    let o = overhang;
    let th = ROOF_THICKNESS;
    let (ea0, ea1, eb0, eb1) = (a0 - o, a1 + o, b0 - o, b1 + o);
    let bc = (b0 + b1) / 2.0;
    let half = bc - eb0;
    let ye = h - o * pitch;
    let yr = ye + half * pitch;
    let slope = (1.0 + pitch * pitch).sqrt();
    let ra0 = if hip {
        (ea0 + half).min((ea0 + ea1) / 2.0)
    } else {
        ea0
    };
    let ra1 = if hip {
        (ea1 - half).max((ea0 + ea1) / 2.0)
    } else {
        ea1
    };

    let verge = if hip { 0.0 } else { CHAMFER };
    let in_a = |a: f64| {
        if a <= ea0 + 1e-9 {
            a + verge
        } else if a >= ea1 - 1e-9 {
            a - verge
        } else {
            a
        }
    };
    let cc = CHAMFER;
    let cp = cc * pitch;
    let at_eave = |v: f64, lo: f64, hi: f64| {
        if v <= lo + 1e-9 {
            1.0
        } else if v >= hi - 1e-9 {
            -1.0
        } else {
            0.0
        }
    };
    let plane = |roof: &mut Geo, trim: &mut Geo, pts: &[[f64; 3]], uvs: &[[f64; 2]], out: V3| {
        let top: Vec<V3> = pts
            .iter()
            .map(|&[a, y, b]| {
                let sb = at_eave(b, eb0, eb1);
                let sa = if hip { at_eave(a, ea0, ea1) } else { 0.0 };
                p(
                    if hip { a + sa * cc } else { in_a(a) },
                    y + th + if sa != 0.0 || sb != 0.0 { cp } else { 0.0 },
                    b + sb * cc,
                )
            })
            .collect();
        let n = pts.len();
        let mut bottom: Vec<V3> = Vec::new();
        for (i, &[a, y, b]) in pts.iter().enumerate() {
            if at_eave(a, ea0, ea1) == 0.0 || at_eave(b, eb0, eb1) == 0.0 {
                bottom.push(p(a, y, b));
                continue;
            }
            let (pp, q) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
            let prev = (pp[1] - y).abs() < 1e-9;
            let (eave, up) = if prev { (pp, q) } else { (q, pp) };
            let toward = |to: [f64; 3], by: f64| {
                p(
                    a + (to[0] - a) * by,
                    y + (to[1] - y) * by,
                    b + (to[2] - b) * by,
                )
            };
            let cut = [
                toward(eave, cc / pmath::hypot(eave[0] - a, eave[2] - b)),
                toward(up, (if hip { cc / 2.0 } else { cc }) / half),
            ];
            if prev {
                bottom.extend(cut);
            } else {
                bottom.extend([cut[1], cut[0]]);
            }
        }
        let nt = facing(top[0], top[1], top[top.len() - 1], [out[0], 1.0, out[2]]);
        roof.poly(&top, nt, Some(uvs), None, None);
        trim.poly(&bottom, [-nt[0], -nt[1], -nt[2]], None, None, None);
    };
    let w = |a: f64, b: f64| -> V3 { if along_x { [a, 0.0, b] } else { [b, 0.0, a] } };
    let (side_b0, side_b1, side_a0, side_a1) =
        (w(0.0, -1.0), w(0.0, 1.0), w(-1.0, 0.0), w(1.0, 0.0));
    let vr = half * slope;
    plane(
        roof,
        trim,
        &[[ea0, ye, eb0], [ea1, ye, eb0], [ra1, yr, bc], [ra0, yr, bc]],
        &[[ea0, 0.0], [ea1, 0.0], [ra1, vr], [ra0, vr]],
        side_b0,
    );
    plane(
        roof,
        trim,
        &[[ea0, ye, eb1], [ra0, yr, bc], [ra1, yr, bc], [ea1, ye, eb1]],
        &[[ea0, 0.0], [ra0, vr], [ra1, vr], [ea1, 0.0]],
        side_b1,
    );
    let ft = ye + th - cc;
    let eave = |roof: &mut Geo, trim: &mut Geo, pp: V3, q: V3, inward: V3, side: V3| {
        let lift = |v: V3, y: f64| -> V3 { [v[0] + inward[0] * cc, y, v[2] + inward[2] * cc] };
        let f = [
            [pp[0], ye, pp[2]],
            [q[0], ye, q[2]],
            [q[0], ft, q[2]],
            [pp[0], ft, pp[2]],
        ];
        trim.poly(&f, facing(f[0], f[1], f[2], side), None, None, None);
        let s = [
            [pp[0], ft, pp[2]],
            [q[0], ft, q[2]],
            lift(q, ye + th + cp),
            lift(pp, ye + th + cp),
        ];
        roof.poly(
            &s,
            facing(s[0], s[1], s[2], [side[0], 1.0, side[2]]),
            None,
            None,
            None,
        );
    };
    eave(
        roof,
        trim,
        p(ea0 + cc, 0.0, eb0),
        p(ea1 - cc, 0.0, eb0),
        side_b1,
        side_b0,
    );
    eave(
        roof,
        trim,
        p(ea0 + cc, 0.0, eb1),
        p(ea1 - cc, 0.0, eb1),
        side_b0,
        side_b1,
    );
    for (a, sa) in [(ea0, 1.0), (ea1, -1.0)] {
        for (eb, sb) in [(eb0, 1.0), (eb1, -1.0)] {
            let (lift, top) = if hip {
                (0.0, th - cc)
            } else {
                (cp, th - verge)
            };
            let mut q: Vec<V3> = Vec::new();
            if hip {
                q.push(p(a + (sa * cc) / 2.0, ye + cp / 2.0, eb + (sb * cc) / 2.0));
            }
            q.extend([
                p(a, ye + lift, eb + sb * cc),
                p(a, ye + lift + top, eb + sb * cc),
                p(a + sa * cc, ft, eb),
                p(a + sa * cc, ye, eb),
            ]);
            let out = w(-sa, -sb);
            let l = q.len();
            trim.poly(
                &q,
                facing(q[l - 1], q[l - 2], q[l - 3], out),
                None,
                None,
                None,
            );
            let t = if hip {
                [
                    p(a + sa * cc, ft, eb),
                    p(a + sa * cc, ye + th + cp, eb + sb * cc),
                    p(a, ft, eb + sb * cc),
                ]
            } else {
                [
                    p(a + sa * cc, ft, eb),
                    p(a + sa * cc, ye + th + cp, eb + sb * cc),
                    p(a, ye + cp + th - verge, eb + sb * cc),
                ]
            };
            roof.poly(
                &t,
                facing(t[0], t[1], t[2], [out[0], 1.0, out[2]]),
                None,
                None,
                None,
            );
        }
    }
    if hip {
        plane(
            roof,
            trim,
            &[[ea0, ye, eb0], [ra0, yr, bc], [ea0, ye, eb1]],
            &[[eb0, 0.0], [bc, vr], [eb1, 0.0]],
            side_a0,
        );
        plane(
            roof,
            trim,
            &[[ea1, ye, eb0], [ea1, ye, eb1], [ra1, yr, bc]],
            &[[eb0, 0.0], [eb1, 0.0], [bc, vr]],
            side_a1,
        );
        eave(
            roof,
            trim,
            p(ea0, 0.0, eb0 + cc),
            p(ea0, 0.0, eb1 - cc),
            side_a1,
            side_a0,
        );
        eave(
            roof,
            trim,
            p(ea1, 0.0, eb0 + cc),
            p(ea1, 0.0, eb1 - cc),
            side_a0,
            side_a1,
        );
        // Hip caps: a course of cap shingles up each hip, a little darker as the ridge's is.
        let was = tone(roof, HOUSE_LOOK.roof_cap);
        let len = pmath::hypot(pitch, 1.0);
        let cross = |u: V3, v: V3| -> V3 {
            [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ]
        };
        for [ca, cb, ra] in [
            [ea0, eb0, ra0],
            [ea0, eb1, ra0],
            [ea1, eb0, ra1],
            [ea1, eb1, ra1],
        ] {
            let e: V3 = [
                ca + if ca < ra { cc } else { -cc },
                ye + th + cp,
                cb + if cb < bc { cc } else { -cc },
            ];
            let r: V3 = [ra, yr + th, bc];
            let d: V3 = [r[0] - e[0], r[1] - e[1], r[2] - e[2]];
            let slopes: [(V3, V3); 2] = [
                (
                    [0.0, 1.0 / len, (if cb < bc { -pitch } else { pitch }) / len],
                    [if ca < ra { 1.0 } else { -1.0 }, 0.0, 0.0],
                ),
                (
                    [(if ca < ra { -pitch } else { pitch }) / len, 1.0 / len, 0.0],
                    [0.0, 0.0, if cb < bc { 1.0 } else { -1.0 }],
                ),
            ];
            let s = [
                slopes[0].0[0] + slopes[1].0[0],
                slopes[0].0[1] + slopes[1].0[1],
                slopes[0].0[2] + slopes[1].0[2],
            ];
            let cl = pmath::hypot3(s[0], s[1], s[2]);
            let crest = p(s[0] / cl, s[1] / cl, s[2] / cl);
            for (n, into) in slopes {
                let mut pv = cross(n, d);
                let h = pmath::hypot3(pv[0], pv[1], pv[2]);
                let pl = if h == 0.0 { 1.0 } else { h };
                let sign = if pv[0] * into[0] + pv[2] * into[2] < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                pv = [
                    (pv[0] / pl) * sign * HIP_CAP,
                    (pv[1] / pl) * sign * HIP_CAP,
                    (pv[2] / pl) * sign * HIP_CAP,
                ];
                let top = |q: V3| p(q[0], q[1] + 0.045, q[2]);
                let foot = |q: V3| {
                    p(
                        q[0] + pv[0] + n[0] * 0.006,
                        q[1] + pv[1] + n[1] * 0.006,
                        q[2] + pv[2] + n[2] * 0.006,
                    )
                };
                cap_course(roof, top(e), top(r), foot(r), foot(e), crest);
            }
        }
        untone(roof, was);
    } else {
        for (a, side) in [(ea0, side_a0), (ea1, side_a1)] {
            let v = verge;
            let ai = if a == ea0 { a + v } else { a - v };
            let (b0, b1) = (eb0 + cc, eb1 - cc);
            trim.poly(
                &[
                    p(a, ye + cp, b0),
                    p(a, yr, bc),
                    p(a, yr + th - v, bc),
                    p(a, ye + cp + th - v, b0),
                ],
                side,
                None,
                None,
                None,
            );
            trim.poly(
                &[
                    p(a, ye + cp, b1),
                    p(a, ye + cp + th - v, b1),
                    p(a, yr + th - v, bc),
                    p(a, yr, bc),
                ],
                side,
                None,
                None,
                None,
            );
            for eb in [b0, b1] {
                let q = [
                    p(a, ye + cp + th - v, eb),
                    p(a, yr + th - v, bc),
                    p(ai, yr + th, bc),
                    p(ai, ye + cp + th, eb),
                ];
                roof.poly(
                    &q,
                    facing(q[0], q[1], q[2], [side[0], 1.0, side[2]]),
                    None,
                    None,
                    None,
                );
            }
        }
        for (a, side) in [(a0, side_a0), (a1, side_a1)] {
            gables.poly(
                &[p(a, h, b0), p(a, h, b1), p(a, yr, bc)],
                side,
                None,
                None,
                None,
            );
        }
    }
    // Ridge cap.
    if ra1 > ra0 + 0.01 {
        let c0 = p(ra0, yr + th, bc - 0.11);
        let c1 = p(ra1, yr + th + 0.07, bc + 0.11);
        let was = tone(roof, HOUSE_LOOK.roof_cap);
        let ease = roof.ease;
        roof.easing(EASE).r#box(
            c0[0].min(c1[0]),
            c0[1] - 0.02,
            c0[2].min(c1[2]),
            c0[0].max(c1[0]),
            c1[1],
            c0[2].max(c1[2]),
            "ny",
            false,
        );
        roof.easing(ease);
        untone(roof, was);
    }
    let Some(gutters) = gutters else { return };
    // Gutters along the level eaves, and a downpipe at two of the roof's corners, on the long sides.
    let tiles = |from: f64, to: f64| -> Vec<f64> {
        let n = client_base::js::round(to - from).max(0.0) as usize;
        (0..n)
            .map(|i| client_base::js::round(from) + i as f64)
            .collect()
    };
    let clear = |long: bool, far: bool| -> bool {
        let Some(open) = gutters.open else {
            return true;
        };
        let (l0, l1, c) = if long {
            (a0 + T, a1 - T, if far { b1 - T } else { b0 + T - 1.0 })
        } else {
            (b0 + T, b1 - T, if far { a1 - T } else { a0 + T - 1.0 })
        };
        tiles(l0, l1).into_iter().all(|t| {
            if long == along_x {
                open(t, c)
            } else {
                open(c, t)
            }
        })
    };
    let (sb0, sb1) = (clear(true, false), clear(true, true));
    let (sa0, sa1) = (hip && clear(false, false), hip && clear(false, true));
    let top = ye + th;
    let out = |v: V3| -> P2 { [v[0], v[2]] };
    let mitre = |on: bool| if on { 1.0 } else { 0.0 };
    if sb0 {
        gutter(
            trim,
            p(ea0, top, eb0),
            p(ea1, top, eb0),
            out(side_b0),
            [mitre(sa0), mitre(sa1)],
        );
    }
    if sb1 {
        gutter(
            trim,
            p(ea0, top, eb1),
            p(ea1, top, eb1),
            out(side_b1),
            [mitre(sa0), mitre(sa1)],
        );
    }
    if sa0 {
        gutter(
            trim,
            p(ea0, top, eb0),
            p(ea0, top, eb1),
            out(side_a0),
            [mitre(sb0), mitre(sb1)],
        );
    }
    if sa1 {
        gutter(
            trim,
            p(ea1, top, eb0),
            p(ea1, top, eb1),
            out(side_a1),
            [mitre(sb0), mitre(sb1)],
        );
    }
    for far in [false, true] {
        if !(if far { sb1 } else { sb0 }) {
            continue;
        }
        let line = client_base::js::round(if far { b1 - T } else { b0 + T });
        let ends = if far {
            [a1 - GUTTER.along, a0 + GUTTER.along]
        } else {
            [a0 + GUTTER.along, a1 - GUTTER.along]
        };
        for a in ends {
            let tile = a.floor();
            let way = if far { 1.0 } else { -1.0 };
            let foot = if along_x {
                (gutters.foot)(Axis::H, tile, line, way)
            } else {
                (gutters.foot)(Axis::V, line, tile, way)
            };
            let Some(foot) = foot else { continue };
            downpipe(
                trim,
                p(a, top, if far { eb1 } else { eb0 }),
                out(if far { side_b1 } else { side_b0 }),
                o,
                foot,
            );
            break;
        }
    }
}

/// An edge of a roofed area: an eave. Its two corners on the tile grid and its outward normal.
#[derive(Clone, Copy)]
struct RoofEdge {
    a: [i64; 2],
    b: [i64; 2],
    nx: i64,
    nz: i64,
}

const ABOUT: [[i64; 2]; 4] = [[-1, -1], [0, -1], [-1, 0], [0, 0]];

/// One hip roof over a roofed area that isn't a single rectangle (an L, a U, a courtyard, the ring round a storey on
/// this one): over the eave's height by `pitch` × how far in a point is from the nearest eave, square to the walls.
pub(super) fn add_roof_area(
    in_area: &dyn Fn(f64, f64) -> bool,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    shape: RoofShape,
    s_pitch: f64,
    roof: &mut Geo,
    trim: &mut Geo,
    base: f64,
    overhang: f64,
    gutters: Option<&Gutters>,
) {
    let pitch = s_pitch.max(1e-3);
    let th = ROOF_THICKNESS;
    let slope = (1.0 + pitch * pitch).sqrt();
    let ye = base - overhang * pitch;
    let d = T + overhang;
    let (x0, z0, x1, z1) = (x0 as i64, z0 as i64, x1 as i64, z1 as i64);
    let roofed =
        |x: i64, z: i64| x >= x0 && x < x1 && z >= z0 && z < z1 && in_area(x as f64, z as f64);
    let mut edges: Vec<RoofEdge> = Vec::new();
    for z in z0..z1 {
        for x in x0..x1 {
            if !roofed(x, z) {
                continue;
            }
            if !roofed(x, z - 1) {
                edges.push(RoofEdge {
                    a: [x, z],
                    b: [x + 1, z],
                    nx: 0,
                    nz: -1,
                });
            }
            if !roofed(x + 1, z) {
                edges.push(RoofEdge {
                    a: [x + 1, z],
                    b: [x + 1, z + 1],
                    nx: 1,
                    nz: 0,
                });
            }
            if !roofed(x, z + 1) {
                edges.push(RoofEdge {
                    a: [x, z + 1],
                    b: [x + 1, z + 1],
                    nx: 0,
                    nz: 1,
                });
            }
            if !roofed(x - 1, z) {
                edges.push(RoofEdge {
                    a: [x, z],
                    b: [x, z + 1],
                    nx: -1,
                    nz: 0,
                });
            }
        }
    }
    if edges.is_empty() {
        return;
    }
    let (gw, gd) = (2 * (x1 - x0) + 1, 2 * (z1 - z0) + 1);
    let mut far = vec![0i64; (gw * gd) as usize];
    for j in 1..gd - 1 {
        for i in 1..gw - 1 {
            let (tx, tz) = (x0 + ((i - 1) >> 1), z0 + ((j - 1) >> 1));
            let (mx, mz) = (x0 + (i >> 1), z0 + (j >> 1));
            if roofed(tx, tz) && roofed(mx, tz) && roofed(tx, mz) && roofed(mx, mz) {
                far[(j * gw + i) as usize] = gw + gd;
            }
        }
    }
    let nearer = |far: &mut Vec<i64>, at: i64, from: [i64; 4]| {
        for o in from {
            let v = far[at as usize].min(far[(at + o) as usize] + 1);
            far[at as usize] = v;
        }
    };
    let mut at = gw + 1;
    while at < gw * (gd - 1) - 1 {
        if far[at as usize] != 0 {
            nearer(&mut far, at, [-1, -gw - 1, -gw, -gw + 1]);
        }
        at += 1;
    }
    let mut at = gw * (gd - 1) - 2;
    while at > gw {
        if far[at as usize] != 0 {
            nearer(&mut far, at, [1, gw + 1, gw, gw - 1]);
        }
        at -= 1;
    }
    let fv = |i: i64, j: i64| far[(j * gw + i) as usize] as f64;
    let on = |i: i64, j: i64| -> V3 {
        [
            x0 as f64 + i as f64 / 2.0,
            ye + pitch * (d + fv(i, j) / 2.0) + th,
            z0 as f64 + j as f64 / 2.0,
        ]
    };
    let facet = |roof: &mut Geo, trim: &mut Geo, pts: &[[i64; 2]], along_x: bool| {
        let top: Vec<V3> = pts.iter().map(|&[i, j]| on(i, j)).collect();
        let uvs: Vec<[f64; 2]> = pts
            .iter()
            .map(|&[i, j]| {
                [
                    if along_x {
                        z0 as f64 + j as f64 / 2.0
                    } else {
                        x0 as f64 + i as f64 / 2.0
                    },
                    (d + fv(i, j) / 2.0) * slope,
                ]
            })
            .collect();
        let n = facing(top[0], top[1], top[2], [0.0, 1.0, 0.0]);
        roof.poly(&top, n, Some(&uvs), None, None);
        let down: Vec<V3> = top.iter().map(|p| [p[0], p[1] - th, p[2]]).collect();
        trim.poly(&down, [-n[0], -n[1], -n[2]], None, None, None);
    };
    const RING: [[i64; 2]; 8] = [
        [0, 0],
        [1, 0],
        [2, 0],
        [2, 1],
        [2, 2],
        [1, 2],
        [0, 2],
        [0, 1],
    ];
    let mut creases = Creases::default();
    for z in z0..z1 {
        for x in x0..x1 {
            if !roofed(x, z) {
                continue;
            }
            let (i0, j0) = (2 * (x - x0), 2 * (z - z0));
            let at = |k: usize| -> [i64; 2] { [i0 + RING[k & 7][0], j0 + RING[k & 7][1]] };
            let h = |k: usize| far[((j0 + RING[k & 7][1]) * gw + i0 + RING[k & 7][0]) as usize];
            let mid = far[((j0 + 1) * gw + i0 + 1) as usize];
            struct Sl {
                gx: i64,
                gz: i64,
                key: String,
            }
            let slopes: Vec<Sl> = (0..8)
                .map(|k| {
                    let (c, m) = if k % 2 == 0 { (k, k + 1) } else { (k + 1, k) };
                    let [ci, cj] = RING[c & 7];
                    let [mi, mj] = RING[m & 7];
                    let gx = (mi - ci) * (h(m) - h(c)) + (1 - mi) * (mid - h(m));
                    let gz = (mj - cj) * (h(m) - h(c)) + (1 - mj) * (mid - h(m));
                    Sl {
                        gx,
                        gz,
                        key: format!("{gx},{gz},{}", mid - gx * (i0 + 1) - gz * (j0 + 1)),
                    }
                })
                .collect();
            for (k, sl) in slopes.iter().enumerate() {
                let (m, a, b) = ([i0 + 1, j0 + 1], at(k), at(k + 1));
                for (p, q, r) in [(m, a, b), (a, b, m), (b, m, a)] {
                    creases.side(p, q, r, &sl.key, sl.gx, sl.gz);
                }
            }
            let kept = |k: usize| k.is_multiple_of(2) || h(k + 7) + h(k + 1) != 2 * h(k);
            let first = (0..8).find(|&k| slopes[k].key != slopes[(k + 7) & 7].key);
            let Some(first) = first else {
                let pts: Vec<[i64; 2]> = (0..8).filter(|&k| kept(k)).map(at).collect();
                facet(roof, trim, &pts, slopes[0].gx != 0);
                continue;
            };
            let mut k = first;
            while k < first + 8 {
                let mut end = k + 1;
                while end < first + 8 && slopes[end & 7].key == slopes[k & 7].key {
                    end += 1;
                }
                let mut pts = vec![[i0 + 1, j0 + 1], at(k)];
                for m in k + 1..end {
                    if kept(m) {
                        pts.push(at(m));
                    }
                }
                pts.push(at(end));
                facet(roof, trim, &pts, slopes[k & 7].gx != 0);
                k = end;
            }
        }
    }
    // The eaves: boards from the roof's edge out to the eave line, their soffits, and fascias.
    let mut out: Ordered<[i64; 2], Vec<[i64; 2]>> = Ordered::default();
    for e in &edges {
        for p in [e.a, e.b] {
            let normals = out.entry(p, Vec::new);
            if !normals.iter().any(|&[nx, nz]| nx == e.nx && nz == e.nz) {
                normals.push([e.nx, e.nz]);
            }
        }
    }
    let corner = |p: [i64; 2], by: f64, y: f64| -> V3 {
        let (mut nx, mut nz) = (0.0, 0.0);
        for [ax, az] in out.get(&p).map(|v| v.as_slice()).unwrap_or(&[]) {
            nx += *ax as f64;
            nz += *az as f64;
        }
        [p[0] as f64 + nx * by, y, p[1] as f64 + nz * by]
    };
    let yw = ye + pitch * d + th;
    let cc = CHAMFER;
    let cp = cc * pitch;
    let ft = ye + th - cc;
    let about = |p: [i64; 2]| {
        ABOUT
            .iter()
            .filter(|[dx, dz]| roofed(p[0] + dx, p[1] + dz))
            .count()
    };
    let turn = |p: [i64; 2], nx: i64, nz: i64| -> Option<[i64; 2]> {
        let normals = out.get(&p)?;
        if normals.len() != 2 || about(p) != 1 {
            return None;
        }
        normals
            .iter()
            .find(|&&[ax, az]| ax != nx || az != nz)
            .copied()
    };
    let fascia = |p: [i64; 2], nx: i64, nz: i64, y: f64| -> V3 {
        let o = corner(p, d, y);
        match turn(p, nx, nz) {
            Some(m) => [o[0] - m[0] as f64 * cc, y, o[2] - m[1] as f64 * cc],
            None => o,
        }
    };
    let crease = |p: [i64; 2]| corner(p, d - cc / 2.0, ye + cp / 2.0);
    for e in &edges {
        let ia = corner(e.a, d - cc, ye + th + cp);
        let ib = corner(e.b, d - cc, ye + th + cp);
        let top = [
            [e.a[0] as f64, yw, e.a[1] as f64],
            [e.b[0] as f64, yw, e.b[1] as f64],
            ib,
            ia,
        ];
        let n = facing(top[0], top[1], top[2], [e.nx as f64, 0.0, e.nz as f64]);
        roof.poly(&top, n, None, None, None);
        let (fa, fb) = (fascia(e.a, e.nx, e.nz, ye), fascia(e.b, e.nx, e.nz, ye));
        let (ta, tb) = (fascia(e.a, e.nx, e.nz, ft), fascia(e.b, e.nx, e.nz, ft));
        let mut soffit: Vec<V3> = vec![
            [e.a[0] as f64, yw - th, e.a[1] as f64],
            [e.b[0] as f64, yw - th, e.b[1] as f64],
        ];
        if turn(e.b, e.nx, e.nz).is_some() {
            soffit.extend([crease(e.b), fb]);
        } else {
            soffit.push(fb);
        }
        if turn(e.a, e.nx, e.nz).is_some() {
            soffit.extend([fa, crease(e.a)]);
        } else {
            soffit.push(fa);
        }
        trim.poly(&soffit, [-n[0], -n[1], -n[2]], None, None, None);
        trim.poly(
            &[fa, fb, tb, ta],
            [e.nx as f64, 0.0, e.nz as f64],
            None,
            None,
            None,
        );
        let strip = [ta, tb, ib, ia];
        roof.poly(
            &strip,
            facing(
                strip[0],
                strip[1],
                strip[2],
                [e.nx as f64, 1.0, e.nz as f64],
            ),
            None,
            None,
            None,
        );
    }
    for (p, normals) in &out.items {
        let m = if normals.len() == 2 {
            turn(*p, normals[0][0], normals[0][1])
        } else {
            None
        };
        let Some(m) = m else { continue };
        let [ex, ez] = normals[0];
        let q = [
            crease(*p),
            fascia(*p, ex, ez, ye),
            fascia(*p, ex, ez, ft),
            fascia(*p, m[0], m[1], ft),
            fascia(*p, m[0], m[1], ye),
        ];
        let way = [(ex + m[0]) as f64, 0.0, (ez + m[1]) as f64];
        trim.poly(&q, facing(q[1], q[2], q[3], way), None, None, None);
        let t = [q[2], q[3], corner(*p, d - cc, ye + th + cp)];
        roof.poly(
            &t,
            facing(t[0], t[1], t[2], [way[0], 1.0, way[2]]),
            None,
            None,
            None,
        );
    }
    if shape == RoofShape::Flat {
        return;
    }
    if let Some(gutters) = gutters {
        let open: Vec<RoofEdge> = edges
            .iter()
            .filter(|e| {
                gutters.open.is_none_or(|o| {
                    o(
                        (e.a[0].min(e.b[0]) + if e.nx > 0 { 0 } else { e.nx }) as f64,
                        (e.a[1].min(e.b[1]) + if e.nz > 0 { 0 } else { e.nz }) as f64,
                    )
                })
            })
            .copied()
            .collect();
        let mut lines: Ordered<[i64; 3], Vec<RoofEdge>> = Ordered::default();
        for e in &open {
            lines
                .entry(
                    [e.nx, e.nz, if e.nx != 0 { e.a[0] } else { e.a[1] }],
                    Vec::new,
                )
                .push(*e);
        }
        let mut runs: Vec<RoofEdge> = Vec::new();
        for (_, list) in lines.items.iter_mut() {
            let at = |e: &RoofEdge| if e.nx != 0 { e.a[1] } else { e.a[0] };
            list.sort_by_key(at);
            for (i, e) in list.iter().enumerate() {
                match runs.last_mut() {
                    Some(last) if i > 0 && last.b == e.a => last.b = e.b,
                    _ => runs.push(*e),
                }
            }
        }
        let end = |p: [i64; 2], r: &RoofEdge| -> f64 {
            let turns = open
                .iter()
                .any(|e| (e.nx != r.nx || e.nz != r.nz) && (e.a == p || e.b == p));
            if !turns {
                0.0
            } else {
                match about(p) {
                    1 => 1.0,
                    3 => -1.0,
                    _ => 0.0,
                }
            }
        };
        let eave = |p: [i64; 2], r: &RoofEdge, mitred: f64| -> V3 {
            if mitred != 0.0 {
                let c = corner(p, d, ye);
                return [c[0], ye + th, c[2]];
            }
            [
                p[0] as f64 + r.nx as f64 * d,
                ye + th,
                p[1] as f64 + r.nz as f64 * d,
            ]
        };
        let mut ends: Vec<(RoofEdge, [i64; 2], f64)> = Vec::new();
        for r in &runs {
            let (ea, eb) = (end(r.a, r), end(r.b, r));
            gutter(
                trim,
                eave(r.a, r, ea),
                eave(r.b, r, eb),
                [r.nx as f64, r.nz as f64],
                [ea, eb],
            );
            if ea == 1.0 {
                ends.push((*r, r.a, 1.0));
            }
            if eb == 1.0 {
                ends.push((*r, r.b, -1.0));
            }
        }
        ends.sort_by(|p, q| {
            (p.1[0] + p.1[1] - q.1[0] - q.1[1])
                .cmp(&0)
                .then((p.1[0] - q.1[0]).cmp(&0))
                .then((p.0.nx - q.0.nx).cmp(&0))
        });
        let mut stood: Vec<[i64; 4]> = Vec::new();
        let reversed: Vec<_> = ends.iter().rev().copied().collect();
        for list in [&ends, &reversed] {
            for (r, p, way) in list.iter() {
                let along = (if r.nx != 0 { p[1] } else { p[0] }) as f64 + way * (GUTTER.along - T);
                let tile = along.floor();
                let id = [r.nx, r.nz, p[0], p[1]];
                let foot = if stood.contains(&id) {
                    None
                } else if r.nx != 0 {
                    (gutters.foot)(Axis::V, p[0] as f64, tile, r.nx as f64)
                } else {
                    (gutters.foot)(Axis::H, tile, p[1] as f64, r.nz as f64)
                };
                let Some(foot) = foot else { continue };
                stood.push(id);
                let from = if r.nx != 0 {
                    [p[0] as f64 + r.nx as f64 * d, ye + th, along]
                } else {
                    [along, ye + th, p[1] as f64 + r.nz as f64 * d]
                };
                downpipe(trim, from, [r.nx as f64, r.nz as f64], overhang, foot);
                break;
            }
        }
    }
    // The roof's top over any point (`cap_shingles` cuts a course to the slope it lies on by it).
    let (mut tiles, mut opens): (Vec<[i64; 2]>, Vec<[i64; 2]>) = (Vec::new(), Vec::new());
    for z in z0 - 1..=z1 {
        for x in x0 - 1..=x1 {
            if roofed(x, z) {
                tiles.push([x, z])
            } else {
                opens.push([x, z])
            }
        }
    }
    let square = |of: &[[i64; 2]], x: f64, z: f64| {
        of.iter().fold(f64::INFINITY, |least, &[tx, tz]| {
            let (tx, tz) = (tx as f64, tz as f64);
            least.min(
                (tx - x)
                    .max(x - tx - 1.0)
                    .max(tz - z)
                    .max(z - tz - 1.0)
                    .max(0.0),
            )
        })
    };
    let surface = |x: f64, z: f64| {
        ye + th
            + pitch
                * (d + if roofed(x.floor() as i64, z.floor() as i64) {
                    square(&opens, x, z)
                } else {
                    -square(&tiles, x, z)
                })
    };
    let normal =
        |gx: f64, gz: f64| -> V3 { [(-pitch * gx) / slope, 1.0 / slope, (-pitch * gz) / slope] };
    for c in creases.runs(&|i, j| far[(j * gw + i) as usize]) {
        let sides: Vec<(V3, P2)> = c
            .sides
            .iter()
            .map(|s| (normal(s.0 as f64, s.1 as f64), s.2))
            .collect();
        cap_shingles(
            roof,
            on(c.a[0], c.a[1]),
            on(c.b[0], c.b[1]),
            &sides,
            c.valley,
            slope,
            &surface,
            false,
        );
    }
    for (p, normals) in &out.items {
        if normals.len() != 2 {
            continue;
        }
        let [[ex, ez], [fx, fz]] = [normals[0], normals[1]];
        let a = about(*p);
        if a != 1 && a != 3 {
            continue;
        }
        let k = if a == 1 { 1 } else { -1 };
        let sides = [
            (
                normal(-ex as f64, -ez as f64),
                [(k * (ex - fx)) as f64, (k * (ez - fz)) as f64],
            ),
            (
                normal(-fx as f64, -fz as f64),
                [(k * (fx - ex)) as f64, (k * (fz - ez)) as f64],
            ),
        ];
        cap_shingles(
            roof,
            corner(*p, d - cc, ye + th + cp),
            [p[0] as f64, yw, p[1] as f64],
            &sides,
            a == 3,
            slope,
            &surface,
            true,
        );
    }
}

/// `(a − b) × (c − b) · n >= 0`: wound as `Geo.poly` winds.
fn front(a: V3, b: V3, c: V3, n: V3) -> bool {
    ((a[1] - b[1]) * (c[2] - b[2]) - (a[2] - b[2]) * (c[1] - b[1])) * n[0]
        + ((a[2] - b[2]) * (c[0] - b[0]) - (a[0] - b[0]) * (c[2] - b[2])) * n[1]
        + ((a[0] - b[0]) * (c[1] - b[1]) - (a[1] - b[1]) * (c[0] - b[0])) * n[2]
        >= 0.0
}

/// One course of a cap: a quad from the crest (`a`, `b`) to its feet (`fb`, `fa`), its normal along the crest `crest`.
fn cap_course(roof: &mut Geo, a: V3, b: V3, fb: V3, fa: V3, crest: V3) {
    let n = facing(a, b, fb, [0.0, 1.0, 0.0]);
    let ids: Vec<usize> = [(a, crest), (b, crest), (fb, n), (fa, n)]
        .iter()
        .map(|(p, m)| {
            let [u, v] = planar_uv(*p, n);
            roof.point(*p, *m, u, v)
        })
        .collect();
    if front(a, b, fb, n) {
        roof.face(ids[0], ids[1], ids[2])
            .face(ids[0], ids[2], ids[3]);
    } else {
        roof.face(ids[0], ids[2], ids[1])
            .face(ids[0], ids[3], ids[2]);
    }
}

/// A quad of four corners with a normal each, wound to face the way they look.
fn quad_of(geo: &mut Geo, p: [V3; 4], n: [V3; 4], uv: Option<[[f64; 2]; 4]>) {
    let f = [
        n[0][0] + n[1][0] + n[2][0] + n[3][0],
        n[0][1] + n[1][1] + n[2][1] + n[3][1],
        n[0][2] + n[1][2] + n[2][2] + n[3][2],
    ];
    let flat = facing(p[0], p[1], p[2], f);
    let ids: Vec<usize> = (0..4)
        .map(|i| {
            let [u, v] = uv.map_or_else(|| planar_uv(p[i], flat), |uv| uv[i]);
            geo.point(p[i], n[i], u, v)
        })
        .collect();
    if front(p[0], p[1], p[2], flat) {
        geo.face(ids[0], ids[1], ids[2])
            .face(ids[0], ids[2], ids[3]);
    } else {
        geo.face(ids[0], ids[2], ids[1])
            .face(ids[0], ids[3], ids[2]);
    }
}

fn unit(v: V3) -> V3 {
    let h = pmath::hypot3(v[0], v[1], v[2]);
    let l = if h == 0.0 { 1.0 } else { h };
    [v[0] / l, v[1] / l, v[2] / l]
}

/// A gutter along a level eave, hung on its fascia from `a` to `b`, standing `out` from it. `ends`: 1 mitred round an
/// outer corner, -1 into an inner one, 0 a stop end. 8 triangles, and 3 a stop end.
pub(super) fn gutter(trim: &mut Geo, a: V3, b: V3, out: P2, ends: [f64; 2]) {
    let g = &GUTTER;
    let h = pmath::hypot(b[0] - a[0], b[2] - a[2]);
    let al = if h == 0.0 { 1.0 } else { h };
    let along: V3 = [(b[0] - a[0]) / al, 0.0, (b[2] - a[2]) / al];
    let profile: [[f64; 2]; 5] = [
        [0.0, 0.0],
        [g.wide - g.chamfer, 0.0],
        [g.wide, -g.chamfer],
        [g.wide * 0.76, -g.deep],
        [0.0, -g.deep],
    ];
    let at = |end: usize, [o, y]: [f64; 2]| -> V3 {
        let (e, k) = if end == 0 {
            (a, -ends[0] * o)
        } else {
            (b, ends[1] * o)
        };
        [
            e[0] + out[0] * o + along[0] * k,
            e[1] - g.under + y,
            e[2] + out[1] * o + along[2] * k,
        ]
    };
    let side = |o: f64, y: f64| unit([out[0] * o, y, out[1] * o]);
    let (up, bevel, round, down): (V3, V3, V3, V3) = (
        [0.0, 1.0, 0.0],
        side(1.0, 1.0),
        side(g.deep - g.chamfer, -g.wide * 0.24),
        [0.0, -1.0, 0.0],
    );
    let under = unit([round[0] + down[0], round[1] + down[1], round[2] + down[2]]);
    let faces: [(V3, V3); 4] = [(up, up), (bevel, bevel), (round, under), (under, down)];
    let (r, gg, blue) = (trim.r, trim.g, trim.b);
    for (i, (n0, n1)) in faces.iter().enumerate() {
        if i == 0 {
            trim.color(GUTTER_SHADE, 1.0);
        }
        quad_of(
            trim,
            [
                at(0, profile[i]),
                at(1, profile[i]),
                at(1, profile[i + 1]),
                at(0, profile[i + 1]),
            ],
            [*n0, *n0, *n1, *n1],
            None,
        );
        if i == 0 {
            (trim.r, trim.g, trim.b) = (r, gg, blue);
        }
    }
    for end in [0, 1] {
        if ends[end] != 0.0 {
            continue;
        }
        let way = if end == 0 { -1.0 } else { 1.0 };
        let of = [up, up, round, under, down];
        let pts: Vec<V3> = profile.iter().map(|q| at(end, *q)).collect();
        let ns: Vec<V3> = of
            .iter()
            .map(|n| {
                unit([
                    along[0] * way * 0.55 + n[0] * 0.84,
                    n[1] * 0.84,
                    along[2] * way * 0.55 + n[2] * 0.84,
                ])
            })
            .collect();
        for i in 1..pts.len() - 1 {
            let ids: Vec<usize> = [0, i, i + 1]
                .iter()
                .map(|&j| {
                    let [u, v] = planar_uv(pts[j], [along[0] * way, 0.0, along[2] * way]);
                    trim.point(pts[j], ns[j], u, v)
                })
                .collect();
            let (p0, p1, p2) = (pts[0], pts[i], pts[i + 1]);
            let f = ((p0[1] - p1[1]) * (p2[2] - p1[2]) - (p0[2] - p1[2]) * (p2[1] - p1[1]))
                * along[0]
                * way
                + ((p0[0] - p1[0]) * (p2[1] - p1[1]) - (p0[1] - p1[1]) * (p2[0] - p1[0]))
                    * along[2]
                    * way;
            if f >= 0.0 {
                trim.face(ids[0], ids[1], ids[2]);
            } else {
                trim.face(ids[0], ids[2], ids[1]);
            }
        }
    }
}

/// A round pipe from `p` to `q`, `r` its radius: six sides shaded as one round, open at both ends. 12 triangles.
fn pipe(trim: &mut Geo, p: V3, q: V3, r: f64) {
    let d = unit([q[0] - p[0], q[1] - p[1], q[2] - p[2]]);
    let u = unit(if d[1].abs() > 0.9 {
        [d[1], -d[0], 0.0]
    } else {
        [d[2], 0.0, -d[0]]
    });
    let v: V3 = [
        d[1] * u[2] - d[2] * u[1],
        d[2] * u[0] - d[0] * u[2],
        d[0] * u[1] - d[1] * u[0],
    ];
    let length = pmath::hypot3(q[0] - p[0], q[1] - p[1], q[2] - p[2]);
    let ring = |k: f64| -> V3 {
        let (c, s) = (
            pmath::cos((k * std::f64::consts::PI) / 3.0),
            pmath::sin((k * std::f64::consts::PI) / 3.0),
        );
        [
            u[0] * c + v[0] * s,
            u[1] * c + v[1] * s,
            u[2] * c + v[2] * s,
        ]
    };
    for k in 0..6 {
        let k = k as f64;
        let (n0, n1) = (ring(k), ring(k + 1.0));
        let on = |e: V3, n: V3| -> V3 { [e[0] + n[0] * r, e[1] + n[1] * r, e[2] + n[2] * r] };
        let (w0, w1) = (
            (k * std::f64::consts::PI * r) / 3.0,
            ((k + 1.0) * std::f64::consts::PI * r) / 3.0,
        );
        quad_of(
            trim,
            [on(p, n0), on(p, n1), on(q, n1), on(q, n0)],
            [n0, n1, n1, n0],
            Some([[w0, 0.0], [w1, 0.0], [w1, length], [w0, length]]),
        );
    }
}

/// A downpipe from under a gutter's end to `foot`: a swan neck from the outlet back to the wall, then down it.
pub(super) fn downpipe(trim: &mut Geo, from: V3, out: P2, wall: f64, foot: f64) {
    let g = &GUTTER;
    let top: V3 = [
        from[0] + out[0] * g.wide * 0.5,
        from[1] - g.under - g.deep + 0.01,
        from[2] + out[1] * g.wide * 0.5,
    ];
    let back = wall - g.off + g.wide * 0.5;
    let neck: V3 = [
        top[0] - out[0] * back,
        top[1] - back * 0.8 - 0.04,
        top[2] - out[1] * back,
    ];
    pipe(
        trim,
        top,
        [neck[0], neck[1] - g.pipe * 0.3, neck[2]],
        g.pipe,
    );
    pipe(
        trim,
        [neck[0], neck[1] + g.pipe * 0.5, neck[2]],
        [neck[0], foot, neck[2]],
        g.pipe,
    );
}

/// Cap shingles along a ridge or a hip from `a` to `b`: a course on each slope (`sides`: its normal and the way into
/// it), a little proud and darker; `valley`: a flashing instead. `surface`: the roof's top over a point.
fn cap_shingles(
    roof: &mut Geo,
    a: V3,
    b: V3,
    sides: &[(V3, P2)],
    valley: bool,
    slope: f64,
    surface: &dyn Fn(f64, f64) -> f64,
    from_eave: bool,
) {
    let was = tone(
        roof,
        if valley {
            HOUSE_LOOK.roof_valley
        } else {
            HOUSE_LOOK.roof_cap
        },
    );
    let d: V3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let (reach, lift) = if valley {
        (VALLEY, 0.006 * slope)
    } else {
        (HIP_CAP, 0.045)
    };
    let s = [
        sides[0].0[0] + sides[1].0[0],
        sides[0].0[1] + sides[1].0[1],
        sides[0].0[2] + sides[1].0[2],
    ];
    let h = pmath::hypot3(s[0], s[1], s[2]);
    let cl = if h == 0.0 { 1.0 } else { h };
    let crest: V3 = [s[0] / cl, s[1] / cl, s[2] / cl];
    for &(n, into) in sides {
        let p = [
            n[1] * d[2] - n[2] * d[1],
            n[2] * d[0] - n[0] * d[2],
            n[0] * d[1] - n[1] * d[0],
        ];
        let ph = pmath::hypot3(p[0], p[1], p[2]);
        let k = ((if p[0] * into[0] + p[2] * into[1] < 0.0 {
            -1.0
        } else {
            1.0
        }) * reach)
            / if ph == 0.0 { 1.0 } else { ph };
        let top = |q: V3| -> V3 { [q[0], q[1] + lift, q[2]] };
        let foot = |q: V3, way: f64| -> V3 {
            let at = |t: f64| -> V3 {
                [
                    q[0] + p[0] * k + d[0] * t,
                    q[1] + p[1] * k + d[1] * t,
                    q[2] + p[2] * k + d[2] * t,
                ]
            };
            let off = |t: f64| {
                let x = at(t);
                (surface(x[0], x[2]) - x[1]).abs() > 1e-4
            };
            let (mut lo, mut hi) = (0.0, way * 0.5);
            if off(0.0) && !off(hi) {
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if off(mid) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
            } else {
                hi = 0.0;
            }
            let f = at(hi);
            [
                f[0] + n[0] * 0.006,
                f[1] + n[1] * 0.006,
                f[2] + n[2] * 0.006,
            ]
        };
        let mut f0 = foot(a, 1.0);
        if from_eave && !valley && d[1].abs() > 1e-9 {
            let t = -(p[1] * k) / d[1];
            f0 = [
                a[0] + p[0] * k + d[0] * t,
                a[1] + 0.006 * slope,
                a[2] + p[2] * k + d[2] * t,
            ];
        }
        let fb = foot(b, -1.0);
        if valley {
            roof.poly(
                &[top(a), top(b), fb, f0],
                facing(top(a), top(b), fb, [0.0, 1.0, 0.0]),
                None,
                None,
                None,
            );
        } else {
            cap_course(roof, top(a), top(b), fb, f0, crest);
        }
    }
    untone(roof, was);
}

/// A crease side: the triangle's other corner and its slope's key and rise (`gx`, `gz`).
struct Of {
    key: String,
    gx: i64,
    gz: i64,
    third: [i64; 2],
}

/// A run of a crease: from `a` to `b`, a valley or not, its two slopes (gx, gz, the way into each).
struct Run {
    a: [i64; 2],
    b: [i64; 2],
    valley: bool,
    sides: Vec<(i64, i64, P2)>,
}

/// A triangle side's two ends and the triangles on it.
type Side = ([i64; 2], [i64; 2], Vec<Of>);

/// The lines an area roof's slopes meet on: every side of its triangles with the slope on each side of it.
#[derive(Default)]
struct Creases {
    sides: Ordered<[i64; 4], Side>,
}

impl Creases {
    fn side(&mut self, a: [i64; 2], b: [i64; 2], third: [i64; 2], key: &str, gx: i64, gz: i64) {
        let (p, q) = if a[0] < b[0] || (a[0] == b[0] && a[1] < b[1]) {
            (a, b)
        } else {
            (b, a)
        };
        let s = self
            .sides
            .entry([p[0], p[1], q[0], q[1]], || (p, q, Vec::new()));
        s.2.push(Of {
            key: key.to_string(),
            gx,
            gz,
            third,
        });
    }

    fn runs(&self, far: &dyn Fn(i64, i64) -> i64) -> Vec<Run> {
        struct Stretch {
            at: i64,
            a: [i64; 2],
            b: [i64; 2],
            valley: bool,
            sides: Vec<(i64, i64, P2)>,
        }
        let mut lines: Ordered<String, Vec<Stretch>> = Ordered::default();
        for (_, (a, b, of)) in &self.sides.items {
            if of.len() != 2 || of[0].key == of[1].key {
                continue;
            }
            let (di, dj) = (b[0] - a[0], b[1] - a[1]);
            let line = if di == 0 {
                format!("v{}", a[0])
            } else if dj == 0 {
                format!("h{}", a[1])
            } else if dj > 0 {
                format!("p{}", a[0] - a[1])
            } else {
                format!("n{}", a[0] + a[1])
            };
            let (t0, t1) = (of[0].third, of[1].third);
            let along = ((((t0[0] + t1[0]) as f64 / 2.0 - a[0] as f64) * di as f64)
                + (((t0[1] + t1[1]) as f64 / 2.0 - a[1] as f64) * dj as f64))
                / (di * di + dj * dj) as f64;
            let on_line =
                far(a[0], a[1]) as f64 + along * (far(b[0], b[1]) - far(a[0], a[1])) as f64;
            let valley = (far(t0[0], t0[1]) + far(t1[0], t1[1])) as f64 / 2.0 > on_line;
            let (first, second) = if of[0].key < of[1].key {
                (&of[0], &of[1])
            } else {
                (&of[1], &of[0])
            };
            let mid = [(a[0] + b[0]) as f64 / 2.0, (a[1] + b[1]) as f64 / 2.0];
            let sides = [first, second]
                .iter()
                .map(|o| {
                    (
                        o.gx,
                        o.gz,
                        [o.third[0] as f64 - mid[0], o.third[1] as f64 - mid[1]],
                    )
                })
                .collect();
            let id = format!("{line}|{}|{}", first.key, second.key);
            lines.entry(id, Vec::new).push(Stretch {
                at: if di == 0 { a[1] } else { a[0] },
                a: *a,
                b: *b,
                valley,
                sides,
            });
        }
        let mut out: Vec<Run> = Vec::new();
        for (_, list) in lines.items.iter_mut() {
            list.sort_by_key(|s| s.at);
            for (i, s) in list.iter().enumerate() {
                match out.last_mut() {
                    Some(last) if i > 0 && last.b == s.a => last.b = s.b,
                    _ => out.push(Run {
                        a: s.a,
                        b: s.b,
                        valley: s.valley,
                        sides: s.sides.clone(),
                    }),
                }
            }
        }
        out
    }
}

/// The connected areas of a bounding box, each as the list of its tiles (`z * w + x`), joined by tiles' sides.
pub(super) fn indoor_areas(
    ok: &dyn Fn(f64, f64) -> bool,
    w: f64,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
) -> Vec<Vec<i64>> {
    let w = w as i64;
    let (x0, z0, x1, z1) = (x0 as i64, z0 as i64, x1 as i64, z1 as i64);
    let mut seen = std::collections::HashSet::new();
    let mut areas = Vec::new();
    for z in z0..z1 {
        for x in x0..x1 {
            if !ok(x as f64, z as f64) || seen.contains(&(z * w + x)) {
                continue;
            }
            let mut tiles = vec![z * w + x];
            seen.insert(tiles[0]);
            let mut i = 0;
            while i < tiles.len() {
                let tx = tiles[i].rem_euclid(w);
                let tz = (tiles[i] - tx) / w;
                for [nx, nz] in [[tx + 1, tz], [tx - 1, tz], [tx, tz + 1], [tx, tz - 1]] {
                    let n = nz * w + nx;
                    if nx >= x0
                        && nz >= z0
                        && nx < x1
                        && nz < z1
                        && ok(nx as f64, nz as f64)
                        && !seen.contains(&n)
                    {
                        seen.insert(n);
                        tiles.push(n);
                    }
                }
                i += 1;
            }
            areas.push(tiles);
        }
    }
    areas
}

/// Covers the indoor tiles of a bounding box with a few rectangles (greedy, row-major); leftovers under `min_area` dropped.
pub(super) fn indoor_rects(
    room: &dyn Fn(f64, f64) -> f64,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    min_area: f64,
) -> Vec<Rect> {
    let (x0, z0, x1, z1) = (x0 as i64, z0 as i64, x1 as i64, z1 as i64);
    let w = x1 - x0;
    let mut covered = vec![false; (w.max(0) * (z1 - z0).max(0)) as usize];
    let indoor = |x: i64, z: i64| room(x as f64, z as f64) != 0.0;
    let mut out = Vec::new();
    for z in z0..z1 {
        for x in x0..x1 {
            if !indoor(x, z) || covered[((z - z0) * w + x - x0) as usize] {
                continue;
            }
            let mut xe = x;
            while xe < x1 && indoor(xe, z) {
                xe += 1;
            }
            let mut ze = z + 1;
            while ze < z1 && (x..xe).all(|k| indoor(k, ze)) {
                ze += 1;
            }
            for zz in z..ze {
                for k in x..xe {
                    covered[((zz - z0) * w + k - x0) as usize] = true;
                }
            }
            if ((xe - x) * (ze - z)) as f64 >= min_area {
                out.push([x as f64, z as f64, xe as f64, ze as f64]);
            }
        }
    }
    out
}
