//! Trim boards, eased tops, glazing bars (house.ts `board`, `cutBoard`, `easedTop`, `easedOutlineTop`, `easedBoard`,
//! `glazingBar`, `muntins`, `span`, `layOn`).

use client_base::content_types_b::Panes;
use client_base::pmath;
use client_base::protocol_build::Axis;
use std::f64::consts::FRAC_1_SQRT_2 as SQRT1_2;

use super::{HOUSE_LOOK, WindowSpec};
use crate::geometry::{Geo, V3, eased_box};

/// A chamfer on a board's arris (m): a pixel at the play camera's nearest.
pub(super) const CHAMFER: f64 = 0.004;

/// Where a point of a board is: `a` along its wall, `y` up, `d` out from the wall's face.
pub(super) type Lay<'a> = &'a dyn Fn(f64, f64, f64) -> V3;

/// A straight wall's `Lay`: its face at `plane`, looking along `n`.
pub(super) fn lay_on(axis: Axis, plane: f64, n: V3) -> impl Fn(f64, f64, f64) -> V3 {
    let s = if axis == Axis::H { n[2] } else { n[0] };
    move |a, y, d| {
        if axis == Axis::H {
            [a, y, plane + s * d]
        } else {
            [plane + s * d, y, a]
        }
    }
}

/// A board on a wall's face, its arrises eased: `a0`..`a1` along, `y0`..`y1` up, `out` m proud. `chamfer`: the front's
/// edges chamfered (`a0 a1 y0 y1`); `skip`: sides not drawn; `cap`: its top side in that colour; `backed`: from where to
/// where along it its back is drawn.
pub(super) fn board(
    geo: &mut Geo,
    p: Lay,
    a0: f64,
    a1: f64,
    y0: f64,
    y1: f64,
    out: f64,
    chamfer: &str,
    skip: &str,
    cap: Option<&str>,
    backed: Option<[f64; 2]>,
) {
    let c = CHAMFER.min(out * 0.45);
    let ch = |k: &str| if chamfer.contains(k) { c } else { 0.0 };
    let (ca0, ca1, cy0, cy1) = (ch("a0"), ch("a1"), ch("y0"), ch("y1"));
    let o = p(0.0, 0.0, 0.0);
    let dir = |q: V3, k: f64| -> V3 { [(q[0] - o[0]) * k, (q[1] - o[1]) * k, (q[2] - o[2]) * k] };
    let (ua, uy, n) = (
        dir(p(1.0, 0.0, 0.0), 1.0),
        dir(p(0.0, 1.0, 0.0), 1.0),
        dir(p(0.0, 0.0, 1.0), 1.0),
    );
    let eased = |side: V3, k: f64| -> V3 {
        [
            (n[0] + side[0] * k) * SQRT1_2,
            (n[1] + side[1] * k) * SQRT1_2,
            (n[2] + side[2] * k) * SQRT1_2,
        ]
    };
    let r = out - c;
    geo.poly(
        &[
            p(a0 + ca0, y0 + cy0, out),
            p(a1 - ca1, y0 + cy0, out),
            p(a1 - ca1, y1 - cy1, out),
            p(a0 + ca0, y1 - cy1, out),
        ],
        n,
        None,
        None,
        None,
    );
    if let Some([b0, b1]) = backed {
        geo.poly(
            &[
                p(b0, y0, 0.0),
                p(b1, y0, 0.0),
                p(b1, y1, 0.0),
                p(b0, y1, 0.0),
            ],
            [-n[0], -n[1], -n[2]],
            None,
            None,
            None,
        );
    }
    if ca0 != 0.0 {
        geo.poly(
            &[
                p(a0 + c, y0 + cy0, out),
                p(a0 + c, y1 - cy1, out),
                p(a0, y1, r),
                p(a0, y0, r),
            ],
            eased(ua, -1.0),
            None,
            None,
            None,
        );
    }
    if ca1 != 0.0 {
        geo.poly(
            &[
                p(a1 - c, y0 + cy0, out),
                p(a1 - c, y1 - cy1, out),
                p(a1, y1, r),
                p(a1, y0, r),
            ],
            eased(ua, 1.0),
            None,
            None,
            None,
        );
    }
    if cy0 != 0.0 {
        geo.poly(
            &[
                p(a0 + ca0, y0 + c, out),
                p(a1 - ca1, y0 + c, out),
                p(a1, y0, r),
                p(a0, y0, r),
            ],
            eased(uy, -1.0),
            None,
            None,
            None,
        );
    }
    if cy1 != 0.0 {
        geo.poly(
            &[
                p(a0 + ca0, y1 - c, out),
                p(a1 - ca1, y1 - c, out),
                p(a1, y1, r),
                p(a0, y1, r),
            ],
            eased(uy, 1.0),
            None,
            None,
            None,
        );
    }
    // A side: from the wall out to the front, or to the foot of its own chamfer; cut at its ends by the chamfers beside it.
    let side =
        |geo: &mut Geo, own: f64, lo: f64, hi: f64, at: &dyn Fn(f64, f64) -> V3, normal: V3| {
            let mut pts = vec![at(0.0, 0.0), at(1.0, 0.0)];
            if own != 0.0 {
                pts.push(at(1.0, r));
                pts.push(at(0.0, r));
            } else {
                if hi != 0.0 {
                    pts.push(at(1.0, r));
                    pts.push(at(1.0 - hi, out));
                } else {
                    pts.push(at(1.0, out));
                }
                if lo != 0.0 {
                    pts.push(at(lo, out));
                    pts.push(at(0.0, r));
                } else {
                    pts.push(at(0.0, out));
                }
            }
            geo.poly(&pts, normal, None, None, None);
        };
    let (la, ly) = (a1 - a0, y1 - y0);
    if !skip.contains("a0") {
        side(
            geo,
            ca0,
            cy0 / ly,
            cy1 / ly,
            &|v, d| p(a0, y0 + v * ly, d),
            dir(p(-1.0, 0.0, 0.0), 1.0),
        );
    }
    if !skip.contains("a1") {
        side(
            geo,
            ca1,
            cy0 / ly,
            cy1 / ly,
            &|v, d| p(a1, y0 + v * ly, d),
            ua,
        );
    }
    if !skip.contains("y0") {
        side(
            geo,
            cy0,
            ca0 / la,
            ca1 / la,
            &|v, d| p(a0 + v * la, y0, d),
            dir(p(0.0, -1.0, 0.0), 1.0),
        );
    }
    if !skip.contains("y1") {
        let (red, g, b) = (geo.r, geo.g, geo.b);
        if let Some(cap) = cap {
            geo.color(cap, 1.0);
        }
        side(
            geo,
            cy1,
            ca0 / la,
            ca1 / la,
            &|v, d| p(a0 + v * la, y1, d),
            uy,
        );
        (geo.r, geo.g, geo.b) = (red, g, b);
    }
}

/// A trim board that drops to a stub with its wall (`Cut.Clamp`): its top in the cut wall's tone.
pub(super) fn cut_board(
    trim: &mut Geo,
    l: Lay,
    a0: f64,
    a1: f64,
    y0: f64,
    y1: f64,
    out: f64,
    chamfer: &str,
    skip: &str,
    back: Option<[f64; 2]>,
) {
    trim.sink_under(Some(y1), CHAMFER);
    let ch = if a1 - a0 < 0.03 {
        String::new()
    } else {
        format!("{chamfer} y1")
    };
    board(
        trim,
        l,
        a0,
        a1,
        y0,
        y1,
        out,
        &ch,
        &format!("y0 {skip}"),
        Some(&HOUSE_LOOK.cap),
        Some(back.unwrap_or([a0, a1])),
    );
    trim.sink_under(None, 0.0);
}

/// The top of a mitred post round `outline` about `centre` at `top`: free sides' arrises eased, the cap fanned from
/// `centre`; where a free side meets one that is not, a triangle up to the top closes it.
pub(super) fn eased_outline_top(
    g: &mut Geo,
    outline: &[[f64; 2]],
    centre: [f64; 2],
    top: f64,
    free: &[bool],
) {
    let c = CHAMFER;
    let m = outline.len();
    let out_of = |k: usize| -> [f64; 2] {
        let (a, b) = (outline[k], outline[(k + 1) % m]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let h = pmath::hypot(dx, dz);
        let l = if h == 0.0 { 1.0 } else { h };
        let (nx, nz) = (dz / l, -dx / l);
        if nx * ((a[0] + b[0]) / 2.0 - centre[0]) + nz * ((a[1] + b[1]) / 2.0 - centre[1]) < 0.0 {
            [-nx, -nz]
        } else {
            [nx, nz]
        }
    };
    let inner: Vec<[f64; 2]> = (0..m)
        .map(|k| {
            let at = outline[k];
            let j = (k + m - 1) % m;
            let (na, nb) = (out_of(j), out_of(k));
            let (da, db) = (if free[j] { c } else { 0.0 }, if free[k] { c } else { 0.0 });
            let det = na[0] * nb[1] - na[1] * nb[0];
            if det.abs() < 1e-9 {
                return [at[0] - na[0] * da.max(db), at[1] - na[1] * da.max(db)];
            }
            [
                at[0] + (-da * nb[1] + db * na[1]) / det,
                at[1] + (-db * na[0] + da * nb[0]) / det,
            ]
        })
        .collect();
    let k2 = SQRT1_2;
    for k in 0..m {
        let n = (k + 1) % m;
        let (a, b) = (outline[k], outline[n]);
        let [ox, oz] = out_of(k);
        if free[k] {
            g.poly(
                &[
                    [a[0], top - c, a[1]],
                    [b[0], top - c, b[1]],
                    [inner[n][0], top, inner[n][1]],
                    [inner[k][0], top, inner[k][1]],
                ],
                [ox * k2, k2, oz * k2],
                None,
                None,
                None,
            );
        } else {
            if free[(k + m - 1) % m] {
                g.poly(
                    &[
                        [a[0], top - c, a[1]],
                        [inner[k][0], top, inner[k][1]],
                        [a[0], top, a[1]],
                    ],
                    [ox, 0.0, oz],
                    None,
                    None,
                    None,
                );
            }
            if free[n] {
                g.poly(
                    &[
                        [b[0], top - c, b[1]],
                        [b[0], top, b[1]],
                        [inner[n][0], top, inner[n][1]],
                    ],
                    [ox, 0.0, oz],
                    None,
                    None,
                    None,
                );
            }
        }
        g.poly(
            &[
                [centre[0], top, centre[1]],
                [inner[k][0], top, inner[k][1]],
                [inner[n][0], top, inner[n][1]],
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
    }
}

/// `easedBox` through a `Lay` (its points and ways turned as it lays them), drawing only what `keep` keeps.
fn laid_box(
    g: &mut Geo,
    l: Option<Lay>,
    b: [f64; 6],
    skip: &str,
    counted: bool,
    keep: &dyn Fn(V3) -> bool,
) -> bool {
    let o = l.map(|l| l(0.0, 0.0, 0.0));
    let put = |q: V3| -> V3 { l.map_or(q, |l| l(q[0], q[1], q[2])) };
    let way = |v: V3| -> V3 {
        match (l, o) {
            (Some(l), Some(o)) => {
                let q = l(v[0], v[1], v[2]);
                [q[0] - o[0], q[1] - o[1], q[2] - o[2]]
            }
            _ => v,
        }
    };
    let mut f = |pts: &[V3], n: V3, cut: Option<&[[usize; 3]]>| {
        if !keep(n) {
            return;
        }
        let q: Vec<V3> = pts.iter().map(|p| put(*p)).collect();
        match cut {
            Some(c) => {
                g.poly_cut(&q, way(n), c);
            }
            None => {
                g.poly(&q, way(n), None, None, None);
            }
        }
    };
    eased_box(
        b[0], b[1], b[2], b[3], b[4], b[5], skip, CHAMFER, &mut f, counted,
    )
}

/// A deep board on a wall (a sill) as `board` lays one, but every edge the gate would count eased.
pub(super) fn eased_board(g: &mut Geo, l: Lay, a0: f64, a1: f64, y0: f64, y1: f64, out: f64) {
    if !laid_box(g, Some(l), [a0, y0, 0.0, a1, y1, out], "", true, &|_| true) {
        board(
            g,
            l,
            a0,
            a1,
            y0,
            y1,
            out,
            "a0 a1 y1",
            "",
            None,
            Some([a0, a1]),
        );
    }
}

/// The top of a wall, a post or a pier at `top`: its cap and, on each side not in `skip`, a chamfer down to where
/// that side's face stops. `l`: a frame of its own (a diagonal wall's), x along and z out.
pub(super) fn eased_top(
    g: &mut Geo,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    top: f64,
    skip: &str,
    l: Option<Lay>,
) {
    let drawn = laid_box(
        g,
        l,
        [x0, top - 0.02, z0, x1, top, z1],
        &format!("ny {skip}"),
        false,
        &|n| n[1] >= 1e-6,
    );
    if !drawn {
        let put = |q: V3| -> V3 { l.map_or(q, |l| l(q[0], q[1], q[2])) };
        g.poly(
            &[
                put([x0, top, z0]),
                put([x1, top, z0]),
                put([x1, top, z1]),
                put([x0, top, z1]),
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
    }
}

/// A glazing bar through a window's opening: two boards back to back, the long arrises that show eased.
pub(super) fn glazing_bar(trim: &mut Geo, at: Lay, b0: f64, b1: f64, y0: f64, y1: f64, half: f64) {
    let upright = y1 - y0 > b1 - b0;
    for side in [1.0, -1.0] {
        board(
            trim,
            &|a, y, d| at(a, y, side * d),
            b0,
            b1,
            y0,
            y1,
            half,
            if upright { "a0 a1" } else { "y1" },
            if upright { "y0 y1" } else { "a0 a1" },
            None,
            None,
        );
    }
}

/// Glazing bars of a window between `g0` and `g1` along its wall: `bar(a0, a1, y0, y1)` puts one through the opening.
pub(super) fn muntins(win: &WindowSpec, g0: f64, g1: f64, bar: &mut dyn FnMut(f64, f64, f64, f64)) {
    let (sill, head) = (win.sill, win.head);
    let w = 0.016;
    let mid = (g0 + g1) / 2.0;
    match win.panes {
        Panes::Cross => {
            bar(mid - w, mid + w, sill, head);
            let y = (sill + head) / 2.0 + 0.1;
            bar(g0, g1, y, y + 0.03);
        }
        Panes::Bar => bar(mid - w, mid + w, sill, head),
        Panes::Grid => {
            let a = g0 + (g1 - g0) / 3.0;
            bar(a - w, a + w, sill, head);
            let a = g0 + (2.0 * (g1 - g0)) / 3.0;
            bar(a - w, a + w, sill, head);
            let y = (sill + head) / 2.0 - 0.015;
            bar(g0, g1, y, y + 0.03);
        }
        Panes::Transom => {
            let y = head - 0.42;
            bar(g0, g1, y, y + 0.03);
            bar(mid - w, mid + w, sill, head);
        }
        Panes::None => {}
    }
}

/// Box args for a board lying on a wall face: `a0..a1` along, `y0..y1` high, `out` m from the face at `plane` along `n`.
pub(super) fn span(
    axis: Axis,
    plane: f64,
    n: V3,
    a0: f64,
    a1: f64,
    y0: f64,
    y1: f64,
    out: f64,
) -> [f64; 6] {
    let d0 = plane;
    let d1 = plane + if axis == Axis::H { n[2] } else { n[0] } * out;
    let (lo, hi) = (d0.min(d1), d0.max(d1));
    if axis == Axis::H {
        [a0, y0, lo, a1, y1, hi]
    } else {
        [lo, y0, a0, hi, y1, a1]
    }
}

/// `geo.box(...span, skip)`.
pub(super) fn span_box(geo: &mut Geo, s: [f64; 6], skip: &str) {
    geo.r#box(s[0], s[1], s[2], s[3], s[4], s[5], skip, false);
}
