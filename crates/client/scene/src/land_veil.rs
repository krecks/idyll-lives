//! The haze veil at the land's edge: a port of web/src/render/shared/landVeil.ts (W0-062).
//!
//! The haze the menus' land fades into at its edge (`pc/landHaze.ts`), as numbers: where it begins and how thick it is
//! at a point, and the curtain that closes the landscape's cut edge. Kept apart from the engine for the tests.
//!
//! The veil is the haze laid over whatever stands at a point, by where it stands (its x and z): clear at the rectangle
//! `VEIL_FADE` m in from the landscape's edge, whole at the edge and past it, the same distance from that rectangle all
//! the way round (round at its corners). The game's lit materials take it in their haze (`shaders/fog.ts`), so the land,
//! its woods and its water fade by the ground each pixel shows, from any camera.

use client_base::noise::smoothstep;

/// How far in from the landscape's edge the veil begins (m).
pub const VEIL_FADE: f64 = 240.0;
/// The veil is clear at the eye and whole from this far from it (m): a camera out over the landscape's edge sees the
/// trees and the ground round it as they are, and the haze beyond them. From the whole land's shot, all it sees is
/// further than this.
pub const VEIL_NEAR: f64 = 200.0;

/// While the curtain closing the landscape's cut edge is drawn (`curtain`), the veil rises to whole over the landscape's
/// last this many metres whatever its strength (m; `shaders/fog.ts`): from a camera out over the band at its edge, the
/// veil at a quarter of its strength there, the curtain stood as a straight wall of the sky's colour across land and water
/// barely hazed. Near the eye over more of it (`VEIL_EDGE_SOFT`).
pub const VEIL_EDGE: f64 = 60.0;

/// Within the first of these from the eye (m), the veil rises to whole over the whole band (`VEIL_FADE`) while the curtain
/// is drawn, past the second over its last `VEIL_EDGE` m, between them over as much between as it is (`veil_shown`): from
/// a camera low in the band looking along it, the veil rose from 0.44 to whole over its last 60 m, a few hundred pixels
/// across, and what it took stood as a pale wall (the plane 60 m in from the edge, seen edge on) over the land and the
/// water. Further off, the ring's far hills and the mountains round a mountain place are in no more of the haze than they
/// were, the band a sliver of the picture there.
pub const VEIL_EDGE_SOFT: [f64; 2] = [500.0, 1000.0];

/// How thick the veil is `out` m past its clear rectangle (its `fade` m to whole), at `strength` and, while the curtain
/// is drawn, rising to whole over its last `edge` m (0: not) or more of it near the eye (`VEIL_EDGE_SOFT`; `eye` m from
/// it, `f64::INFINITY` for none): as the shaders work it out (`shaders/fog.ts` `veilStrength`), but for the veil's clearing at the eye.
pub fn veil_shown(fade: f64, strength: f64, edge: f64, out: f64, eye: f64) -> f64 {
    let over =
        fade + (edge.max(1e-3) - fade) * smoothstep(VEIL_EDGE_SOFT[0], VEIL_EDGE_SOFT[1], eye);
    let most = if edge > 1e-6 {
        smoothstep(fade - over, fade, out)
    } else {
        0.0
    };
    strength.max(most) * smoothstep(0.0, fade, out)
}

/// A box of the world (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VeilBox {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// Where the veil is clear: the rectangle's middle and half its sides (m), and how far past it the veil is whole (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VeilRect {
    pub cx: f64,
    pub cz: f64,
    pub hx: f64,
    pub hz: f64,
    pub fade: f64,
}

/// The veil for the landscape `box`: `VEIL_FADE` in from its edge (less in a box too small for it, never under 1 m).
pub fn veil_rect(b: &VeilBox) -> VeilRect {
    let fade = 1.0_f64.max(VEIL_FADE.min((b.x1 - b.x0) / 2.0).min((b.z1 - b.z0) / 2.0));
    VeilRect {
        cx: (b.x0 + b.x1) / 2.0,
        cz: (b.z0 + b.z1) / 2.0,
        hx: 0.0_f64.max((b.x1 - b.x0) / 2.0 - fade),
        hz: 0.0_f64.max((b.z1 - b.z0) / 2.0 - fade),
        fade,
    }
}

/// How thick the veil is at (`x`, `z`), 0 (clear) .. 1 (whole), and with `eye` (m from the eye, `f64::INFINITY` for none) as seen from there:
/// as the shaders work it out (`shaders/fog.ts`).
pub fn veil_at(rect: &VeilRect, x: f64, z: f64, eye: f64) -> f64 {
    let dx = 0.0_f64.max((x - rect.cx).abs() - rect.hx);
    let dz = 0.0_f64.max((z - rect.cz).abs() - rect.hz);
    smoothstep(0.0, rect.fade, libm::hypot(dx, dz)) * smoothstep(0.0, VEIL_NEAR, eye)
}

/// `cut_in_view` is whole once the cut edge is this share of the half picture in from the picture's edge.
pub const CUT_EASE: f64 = 0.15;

/// How far the cut edge of the landscape `box`, closed by its curtain (`curtain`'s `positions`: each sample's top, then
/// each one's foot), is in the picture of a camera whose eye is at (`ex`, `ey`, `ez`), looking as an orbit at `alpha`,
/// `beta` does (towards -(cos α sin β, cos β, sin α sin β)), its vertical field of view `fov` (rad) and its `aspect`: 0
/// while none of it on a side the eye stands past shows (over the landscape, or past it but looking down on it steeply
/// enough that the side under it is below the picture: a side's face shows only from past it), over 0 once some does
/// (the curtain drawn then closes it), whole once it is `CUT_EASE` of the half picture in. The game's town view from far
/// out over a small land's corner. Allocation-free; nothing to work out from over the landscape.
#[allow(clippy::too_many_arguments)]
pub fn cut_in_view(
    b: &VeilBox,
    positions: &[f32],
    ex: f64,
    ey: f64,
    ez: f64,
    alpha: f64,
    beta: f64,
    fov: f64,
    aspect: f64,
) -> f64 {
    let past0 = ex < b.x0;
    let past1 = ex > b.x1;
    let past2 = ez < b.z0;
    let past3 = ez > b.z1;
    if !past0 && !past1 && !past2 && !past3 {
        return 0.0;
    }
    // (The view's way in, right and up: a left-handed look-at, up y, as `overviewCamera.ts` `viewShift`'s.)
    let (sa, ca, sb, cb) = (
        libm::sin(alpha),
        libm::cos(alpha),
        libm::sin(beta),
        libm::cos(beta),
    );
    let (fx, fy, fz) = (-ca * sb, -cb, -sa * sb);
    let h = libm::hypot(fz, fx);
    let rl = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    let (rx, rz) = (fz / rl, -fx / rl);
    let (ux, uy, uz) = (fy * rz, fz * rx - fx * rz, -fy * rx);
    let tan_y = libm::tan(fov / 2.0);
    let tan_x = tan_y * aspect;
    let mut most = f64::NEG_INFINITY;
    let n = positions.len() / 6;
    for i in 0..n * 2 {
        let (x, y, z) = (
            positions[i * 3] as f64,
            positions[i * 3 + 1] as f64,
            positions[i * 3 + 2] as f64,
        );
        // (Only the sides the eye is past: the curtain's on the others is turned away from it.)
        if !((past0 && x < b.x0)
            || (past1 && x > b.x1)
            || (past2 && z < b.z0)
            || (past3 && z > b.z1))
        {
            continue;
        }
        let (dx, dy, dz) = (x - ex, y - ey, z - ez);
        let depth = dx * fx + dy * fy + dz * fz;
        if depth <= 0.0 {
            continue;
        }
        let across = (dx * rx + dz * rz).abs() / (depth * tan_x);
        let up = (dx * ux + dy * uy + dz * uz).abs() / (depth * tan_y);
        most = most.max(1.0 - across.max(up));
    }
    if most <= 0.0 {
        0.0
    } else {
        smoothstep(0.0, CUT_EASE, most)
    }
}

/// The curtain's samples along the landscape's edge (m).
const CURTAIN_STEP: f64 = 4.0;
/// How far past the landscape's edge the curtain hangs (m): in front of the ground's own skirt there, not in it.
const CURTAIN_OUT: f64 = 0.5;
/// How far over the ground at the edge its top reaches (m), and under the lowest of it (and the sea's sheet) its foot.
const CURTAIN_OVER: f64 = 0.3;
const CURTAIN_UNDER: f64 = 25.0;

/// The curtain round the landscape `box`: a band just past its edge from over the ground there down to well under it
/// and the sea's sheet (`floor`, m), so from a camera past the edge the landscape ends in the haze rather than in its
/// cut (the ground tiles' skirts, and under the hills the sea's sheet the whole square has). Its top at each sample is
/// over the highest ground within a sample either side of it (the ground's coarser levels go straight between their
/// points, under that). Positions (x, y, z) of each sample's top and then its foot, round the box once (closed), and
/// the triangles' indices.
pub fn curtain(b: &VeilBox, height: &dyn Fn(f64, f64) -> f64, floor: f64) -> (Vec<f32>, Vec<u32>) {
    let VeilBox { x0, z0, x1, z1 } = *b;
    // Round the box: each side from its corner to the next, its samples (the next corner is the next side's first).
    let corners = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)];
    let mut at: Vec<(f64, f64)> = Vec::new();
    for k in 0..4 {
        let (ax, az) = corners[k];
        let (bx, bz) = corners[(k + 1) % 4];
        let n = 1.0_f64.max((libm::hypot(bx - ax, bz - az) / CURTAIN_STEP).ceil()) as usize;
        for i in 0..n {
            let (i, nf) = (i as f64, n as f64);
            at.push((ax + ((bx - ax) * i) / nf, az + ((bz - az) * i) / nf));
        }
    }
    let n = at.len();
    let ground: Vec<f64> = at.iter().map(|&(x, z)| height(x, z)).collect();
    let top: Vec<f64> = ground
        .iter()
        .enumerate()
        .map(|(i, &h)| h.max(ground[(i + n - 1) % n]).max(ground[(i + 1) % n]) + CURTAIN_OVER)
        .collect();
    let foot = ground.iter().fold(floor, |m, &g| m.min(g)) - CURTAIN_UNDER;
    let mut positions = vec![0.0_f32; n * 6];
    for (i, &(x, z)) in at.iter().enumerate() {
        // (Out past whichever side it is on; a corner's both ways.)
        let ox = if x <= x0 {
            -CURTAIN_OUT
        } else if x >= x1 {
            CURTAIN_OUT
        } else {
            0.0
        };
        let oz = if z <= z0 {
            -CURTAIN_OUT
        } else if z >= z1 {
            CURTAIN_OUT
        } else {
            0.0
        };
        let (px, pz) = (x + ox, z + oz);
        positions[i * 3..i * 3 + 3].copy_from_slice(&[px as f32, top[i] as f32, pz as f32]);
        positions[(n + i) * 3..(n + i) * 3 + 3].copy_from_slice(&[
            px as f32,
            foot as f32,
            pz as f32,
        ]);
    }
    let mut indices = vec![0_u32; n * 6];
    for i in 0..n {
        let j = (i + 1) % n;
        let (i, j, n) = (i as u32, j as u32, n as u32);
        let k = i as usize * 6;
        indices[k..k + 6].copy_from_slice(&[i, j, n + j, i, n + j, n + i]);
    }
    (positions, indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, SQRT_2};

    const INF: f64 = f64::INFINITY;
    /// A medium land's landscape: 832 m and its 260 m ring each way.
    const BOX: VeilBox = VeilBox {
        x0: -260.0,
        z0: -260.0,
        x1: 1092.0,
        z1: 1092.0,
    };

    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    fn clear_over_the_land_whole_at_the_edge_and_past_it() {
        let rect = veil_rect(&BOX);
        assert_eq!(rect.fade, VEIL_FADE);
        for (x, z) in [(416.0, 416.0), (0.0, 0.0), (832.0, 400.0), (-20.0, 500.0)] {
            assert_eq!(veil_at(&rect, x, z, INF), 0.0);
        }
        for (x, z) in [
            (1092.0, 400.0),
            (-260.0, -260.0),
            (5000.0, 400.0),
            (400.0, -3000.0),
        ] {
            assert_eq!(veil_at(&rect, x, z, INF), 1.0);
        }
    }

    #[test]
    fn as_the_old_rings_had_it_across_the_fade() {
        let rect = veil_rect(&BOX);
        let at = |share: f64| veil_at(&rect, 416.0, BOX.z0 + VEIL_FADE * (1.0 - share), INF);
        assert!((at(0.4) - 0.3).abs() < 0.06);
        assert!((at(0.75) - 0.8).abs() < 0.06);
        let mut s = 0.05;
        while s <= 1.0 {
            assert!(at(s) > at(s - 0.05));
            s += 0.05;
        }
    }

    #[test]
    fn with_the_curtain_drawn_whole_at_the_edge_at_any_strength() {
        let steepest = |strength: f64, edge: f64, eye: f64| {
            let mut most = 0.0_f64;
            let mut out = 0.0;
            while out < VEIL_FADE {
                most = most.max(
                    (veil_shown(VEIL_FADE, strength, edge, out + 0.5, eye)
                        - veil_shown(VEIL_FADE, strength, edge, out, eye))
                        / 0.5,
                );
                out += 0.5;
            }
            most
        };
        let plain = steepest(1.0, 0.0, INF);
        assert!(close(plain, 1.5 / VEIL_FADE, 4));
        let [near, far] = VEIL_EDGE_SOFT;
        let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
        for strength in [0.0, 0.25, 0.52, 0.8, 1.0] {
            for eye in [0.0, near, (near + far) / 2.0, far, 5000.0] {
                assert_eq!(
                    veil_shown(VEIL_FADE, strength, VEIL_EDGE, VEIL_FADE, eye),
                    1.0
                );
                assert_eq!(veil_shown(VEIL_FADE, strength, VEIL_EDGE, 0.0, eye), 0.0);
                let mut out = 0.0;
                while out <= VEIL_FADE {
                    assert!(
                        veil_shown(VEIL_FADE, strength, VEIL_EDGE, out, eye)
                            >= veil_shown(VEIL_FADE, strength, 0.0, out, eye)
                    );
                    assert!(
                        veil_shown(VEIL_FADE, strength, VEIL_EDGE, out, eye)
                            >= veil_shown(VEIL_FADE, strength, VEIL_EDGE, out, eye + 100.0) - 1e-9
                    );
                    out += 10.0;
                }
            }
            assert!(steepest(strength, VEIL_EDGE, near) < plain * 1.5);
            if strength <= 0.52 {
                assert!(steepest(strength, VEIL_EDGE, far) > plain * 3.0);
            }
            let mut out = 0.0;
            while out <= VEIL_FADE {
                let edge = if out >= VEIL_FADE - VEIL_EDGE {
                    smooth((out - VEIL_FADE + VEIL_EDGE) / VEIL_EDGE)
                } else {
                    0.0
                };
                assert!(close(
                    veil_shown(VEIL_FADE, strength, VEIL_EDGE, out, far),
                    strength.max(edge) * smooth(out / VEIL_FADE),
                    6
                ));
                out += 10.0;
            }
        }
    }

    #[test]
    fn round_at_the_corners() {
        let rect = veil_rect(&BOX);
        let (cx, cz) = (BOX.x0 + VEIL_FADE, BOX.z0 + VEIL_FADE);
        for d in [30.0, 100.0, 180.0] {
            let side = veil_at(&rect, 500.0, cz - d, INF);
            let corner = veil_at(&rect, cx - d / SQRT_2, cz - d / SQRT_2, INF);
            assert!(close(corner, side, 6));
        }
    }

    #[test]
    fn clear_at_the_eye_whole_from_veil_near_off() {
        let rect = veil_rect(&BOX);
        assert_eq!(veil_at(&rect, 1092.0, 400.0, 0.0), 0.0);
        assert!(close(
            veil_at(&rect, 1092.0, 400.0, VEIL_NEAR / 2.0),
            0.5,
            6
        ));
        assert_eq!(veil_at(&rect, 1092.0, 400.0, VEIL_NEAR), 1.0);
        assert_eq!(veil_at(&rect, 416.0, 416.0, 10.0), 0.0);
    }

    #[test]
    fn a_landscape_too_small_for_the_fade_is_whole_at_its_edge() {
        let small = veil_rect(&VeilBox {
            x0: 0.0,
            z0: 0.0,
            x1: 300.0,
            z1: 200.0,
        });
        assert_eq!(small.fade, 100.0);
        assert_eq!(veil_at(&small, 150.0, 100.0, INF), 0.0);
        assert_eq!(veil_at(&small, 0.0, 100.0, INF), 1.0);
    }

    fn rolling(x: f64, z: f64) -> f64 {
        60.0 + 40.0 * libm::sin(x * 0.013) * libm::cos(z * 0.021)
            - if (z - 420.0).abs() < 12.0 && x > 1000.0 {
                64.0
            } else {
                0.0
            }
    }

    #[test]
    fn the_curtain_is_a_closed_band_just_past_the_edge() {
        let (positions, indices) = curtain(&BOX, &rolling, -0.35);
        let n = positions.len() / 6;
        assert_eq!(indices.len(), n * 6);
        assert_eq!(*indices.iter().max().unwrap() as usize, 2 * n - 1);
        for i in 0..2 * n {
            let (x, z) = (positions[i * 3] as f64, positions[i * 3 + 2] as f64);
            let out = (BOX.x0 - x).max(x - BOX.x1).max(BOX.z0 - z).max(z - BOX.z1);
            assert!(close(out, 0.5, 6));
        }
    }

    #[test]
    fn the_curtain_top_over_the_ground_along_the_edge() {
        let (positions, _) = curtain(&BOX, &rolling, -0.35);
        let n = positions.len() / 6;
        let p = |i: usize| {
            (
                positions[i * 3] as f64,
                positions[i * 3 + 1] as f64,
                positions[i * 3 + 2] as f64,
            )
        };
        let mut lowest = INF;
        for i in 0..n {
            let j = (i + 1) % n;
            let ((ax, at, az), (bx, bt, bz)) = (p(i), p(j));
            let len = libm::hypot(bx - ax, bz - az);
            let mut s = 0.0;
            while s <= len {
                let t = if len > 0.0 { s / len } else { 0.0 };
                let x = BOX.x1.min(BOX.x0.max(ax + (bx - ax) * t));
                let z = BOX.z1.min(BOX.z0.max(az + (bz - az) * t));
                let top = at + (bt - at) * t;
                let on_x = (z - BOX.z0).abs() < 1e-6 || (z - BOX.z1).abs() < 1e-6;
                let along = if on_x { x - BOX.x0 } else { z - BOX.z0 };
                let (p0, p1) = (
                    (along / 8.0).floor() * 8.0,
                    (along / 8.0).floor() * 8.0 + 8.0,
                );
                let point = |a: f64| {
                    if on_x {
                        rolling(BOX.x0 + a, z)
                    } else {
                        rolling(x, BOX.z0 + a)
                    }
                };
                let coarse = point(p0) + ((point(p1) - point(p0)) * (along - p0)) / 8.0;
                assert!(top > rolling(x, z).max(coarse) - 1e-6);
                lowest = lowest.min(rolling(x, z));
                s += 1.0;
            }
        }
        for i in n..2 * n {
            assert!((positions[i * 3 + 1] as f64) < lowest.min(-0.35) - 10.0);
        }
    }

    fn cut_box() -> (VeilBox, Vec<f32>) {
        let b = VeilBox {
            x0: -260.0,
            z0: -260.0,
            x1: 900.0,
            z1: 900.0,
        };
        let (positions, _) = curtain(&b, &|_, _| 60.0, -0.35);
        (b, positions)
    }

    #[test]
    fn cut_none_from_over_the_landscape() {
        let (b, p) = cut_box();
        let at = |ex, ey, ez, a, be| cut_in_view(&b, &p, ex, ey, ez, a, be, 0.7, 1.6);
        for alpha in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0] {
            assert_eq!(at(320.0, 486.0, 320.0, alpha, 1.35), 0.0);
        }
        assert_eq!(at(-250.0, 40.0, -250.0, PI * 1.25, 1.35), 0.0);
    }

    #[test]
    fn cut_none_past_a_side_looking_down() {
        let (b, p) = cut_box();
        let at = |ex, ey, ez, a, be| cut_in_view(&b, &p, ex, ey, ez, a, be, 0.7, 1.6);
        assert_eq!(at(-533.0, 486.0, 320.0, PI, 1.0), 0.0);
        assert_eq!(at(320.0, 486.0, 1173.0, PI / 2.0, 1.0), 0.0);
    }

    #[test]
    fn cut_there_across_a_corner_and_whole_from_past_a_side_looking_low() {
        let (b, p) = cut_box();
        let at = |ex, ey, ez, a, be| cut_in_view(&b, &p, ex, ey, ez, a, be, 0.7, 1.6);
        assert!(at(-312.0, 486.0, 952.0, PI * 0.75, 1.0) > 0.5);
        assert_eq!(at(-854.0, 286.0, 320.0, PI, 1.35), 1.0);
    }

    #[test]
    fn cut_eased_in_as_the_side_comes_into_the_picture() {
        let (b, p) = cut_box();
        let at = |ex, ey, ez, a, be| cut_in_view(&b, &p, ex, ey, ez, a, be, 0.7, 1.6);
        let mut seen = Vec::new();
        let mut beta = 0.9;
        while beta <= 1.3 {
            seen.push(at(
                224.0 - 900.0 * libm::sin(beta),
                900.0 * libm::cos(beta),
                320.0,
                PI,
                beta,
            ));
            beta += 0.005;
        }
        assert_eq!(seen[0], 0.0);
        assert_eq!(*seen.last().unwrap(), 1.0);
        let first = seen.iter().position(|&k| k > 0.0).unwrap();
        let whole = seen.iter().position(|&k| k == 1.0).unwrap();
        assert!(whole - first > 2);
        for i in first..whole {
            assert!(seen[i + 1] >= seen[i]);
        }
    }

    // not ported: landVeil.test.ts "the haze's shaders" "both languages take the veil in..." needs the WGSL/GLSL fog (shaders/fog.ts)
}
