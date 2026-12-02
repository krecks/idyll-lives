//! The lots lit over New game's stage (RUST-PLAN.md 6.4 row 18, R-18; today's `pc/overview.ts` highlights): a glowing
//! ring round a lot (a band feathered either side of its outline), a glow fading inwards from it, a curtain of light
//! standing on it, all added; and from far out a wash laid over the whole lot. Each in the colour of the states it is
//! in, mixed by how strongly: an outline (step 4: every lot), under the pointer, the one chosen, marked (a home for
//! sale, a household offered) and too dear (a home for sale they can't afford). Drawn into the overlays' veil (depth
//! tested, clear of the haze), on each lot's pad. The states eased in 0.12 s by the caller (U-07R: `setup/stage.rs`);
//! the chosen lot's light beats in the shader (`shape::BEAT`), so a lot lit steadily is not written again.
//!
//! shortcut: the beat scales the chosen lot's whole light, not only its chosen share as the TS's `writeColor` does: the
//! same where it is only chosen (step 5); in step 4 its outline beats with it.

use super::mesh::{Mesh, from_linear, rgba, shape};

/// A lot's outline inset from its edges, its corners' radius (m), and the points a quarter corner (the TS's 7: the
/// glow's 3.2 m band folds over itself inside a 1.6 m corner, and with fewer points the folds' added light showed as
/// bright spokes at the corners).
const INSET: f64 = 0.55;
const CORNER: f64 = 1.6;
const SEG: usize = 7;
/// The states' colours (sRGB, the selected blue past 1): outline, hover, selected, marked, dear.
const COLORS: [[f64; 3]; 5] = [
    [1.0, 0.97, 0.9],
    [1.0, 0.98, 0.92],
    [0.42, 0.62, 1.25],
    [1.0, 0.78, 0.38],
    [0.84, 0.82, 0.77],
];
/// How strongly a marked lot and a dear one are lit: their ring, their glow, their wash near and far.
const MARKED: [f64; 4] = [0.75, 0.08, 0.0, 0.5];
const DEAR: [f64; 4] = [0.3, 0.0, 0.0, 0.1];
/// The marked lots' far wash once three quarters of the homes are marked (a quarter or fewer: `MARKED`'s).
const CROWDED_FAR: f64 = 0.18;
/// The camera's distance (m) from which a lit lot is washed over, fully from the second.
pub const WASH: [f64; 2] = [220.0, 900.0];

/// A lot to light: its rectangle (x, z, w, d), its pad's height (m), whether it is a public place, and its states
/// (0 or 1 each: outline, hover, selected, marked, dear).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LitLot {
    pub rect: [f64; 4],
    pub y: f64,
    pub public: bool,
    pub states: [f64; 5],
}

/// The share of the way into the wash (0 near, 1 from `WASH[1]`) at a camera `radius` m out, in steps of 1/20 (the
/// lots are written again at each).
pub fn reach(radius: f64) -> f64 {
    let t = ((radius - WASH[0]) / (WASH[1] - WASH[0])).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t) * 20.0).round() / 20.0
}

/// The states of plot `i` as `menuScene.highlight` asks for them (`overview.ts` `updateTargets`): its outline, under
/// the pointer (not chosen), chosen, marked (not dear, not under the pointer nor chosen), dear (not either).
pub fn states(
    i: usize,
    (hover, selected): (Option<usize>, Option<usize>),
    marked: bool,
    dear: bool,
    outlines: bool,
) -> [f64; 5] {
    let lit = hover == Some(i) || selected == Some(i);
    let on = |b: bool| f64::from(u8::from(b));
    [
        on(outlines),
        on(hover == Some(i) && selected != Some(i)),
        on(selected == Some(i)),
        on(marked && !dear && !lit),
        on(dear && !lit),
    ]
}

/// The colour of states mixed by strength (`overview.ts` `writeColor`): linear, its strength (to 1.2), or None.
fn mix(s: [f64; 5]) -> Option<([f64; 3], f64)> {
    let a: f64 = s.iter().sum();
    if a < 1e-4 {
        return None;
    }
    let mut c = [0.0; 3];
    for (k, w) in s.iter().enumerate() {
        for (ch, v) in c.iter_mut().enumerate() {
            *v += COLORS[k][ch] * w;
        }
    }
    Some((c.map(|v| (v / a).max(0.0).powf(2.2)), a.min(1.2)))
}

/// The closed rounded outline inset into a lot `w` × `d` (its corner at 0, 0): points x, z and the outward normal.
fn outline(w: f64, d: f64) -> Vec<[f64; 4]> {
    let r = CORNER
        .min((w / 2.0 - INSET).max(0.0))
        .min((d / 2.0 - INSET).max(0.0));
    let (x0, z0, x1, z1) = (INSET + r, INSET + r, w - INSET - r, d - INSET - r);
    let mut out = Vec::with_capacity(4 * (SEG + 1));
    for (cx, cz, start) in [(x1, z1, 0.0), (x0, z1, 0.5), (x0, z0, 1.0), (x1, z0, 1.5)] {
        for i in 0..=SEG {
            let t = std::f64::consts::PI * (start + 0.5 * i as f64 / SEG as f64);
            let (nx, nz) = (t.cos(), t.sin());
            out.push([cx + nx * r, cz + nz * r, nx, nz]);
        }
    }
    out
}

/// The lots of `lots` lit into `m` (the overlays' veil): `far`, the share into the wash (`reach`). Each lot's ring is
/// the one made for a lot `first` (w, d: the town's first lot) stretched over it, bands and corners too, as the TS's
/// one mesh drawn scaled.
pub fn lot_lit(m: &mut Mesh, lots: &[LitLot], far: f64, first: [f64; 2]) {
    let path = outline(first[0], first[1]);
    // (The marked lots' far wash fainter the more of the homes are marked: `CROWDED_FAR`.)
    let homes = lots.iter().filter(|l| !l.public).count().max(1) as f64;
    let shown = lots.iter().filter(|l| l.states[3] > 0.0).count() as f64;
    let t = ((shown / homes - 0.25) / 0.5).clamp(0.0, 1.0);
    let marked_far = MARKED[3] + (CROWDED_FAR - MARKED[3]) * t * t * (3.0 - 2.0 * t);
    let glow = shape::PLAIN | shape::NO_FOG | shape::ADD;
    let wash = shape::PLAIN | shape::NO_FOG;
    for l in lots {
        let [o, h, sel, mk, dr] = l.states;
        if o + h + sel + mk + dr == 0.0 {
            continue;
        }
        // (The chosen lot's light beats: `shape::BEAT`.)
        let beat = if sel > 0.0 { shape::BEAT } else { 0 };
        let ring = mix([o * 0.32, h * 1.15, sel * 1.1, mk * MARKED[0], dr * DEAR[0]]);
        let fill = mix([0.0, h * 0.4, sel * 0.34, mk * MARKED[1], dr * DEAR[1]]);
        let wall = mix([0.0, h * 0.2, sel * 0.32, 0.0, 0.0]);
        let washed = mix([
            0.0,
            h * 0.3 * far,
            sel * 0.32 * far,
            mk * (MARKED[2] + (marked_far - MARKED[2]) * far),
            dr * (DEAR[2] + (DEAR[3] - DEAR[2]) * far),
        ]);
        let [x, z, w, d] = l.rect;
        let (sx, sz) = (w / first[0], d / first[1]);
        let at = |p: [f64; 4], off: f64, y: f64| {
            [
                x + (p[0] + p[2] * off) * sx,
                l.y + y,
                z + (p[1] + p[3] * off) * sz,
            ]
        };
        // An added glow: its colour times its strength, faded by the vertex's alpha.
        let added = |c: Option<([f64; 3], f64)>| {
            c.map(|(lin, a)| {
                let v = lin.map(|v| v * a);
                let hot = v.iter().any(|v| *v > 1.0);
                (
                    from_linear(v, hot),
                    beat | if hot { glow | shape::HOT } else { glow },
                )
            })
        };
        let n = path.len();
        let band =
            |m: &mut Mesh, c: Option<([f64; 3], f64)>, rows: &[(f64, f64, f64, f64, f64, f64)]| {
                let Some((srgb, slot)) = added(c) else { return };
                for i in 0..n {
                    let (p, q) = (path[i], path[(i + 1) % n]);
                    for &(d0, d1, y0, y1, a0, a1) in rows {
                        m.quad(
                            [at(p, d0, y0), at(q, d0, y0), at(q, d1, y1), at(p, d1, y1)],
                            [0; 4],
                            slot,
                        );
                        // (Each corner's alpha: the feather across the band.)
                        let k = m.vertices.len();
                        for (v, alpha) in m.vertices[k - 4..].iter_mut().zip([a0, a0, a1, a1]) {
                            v.colour = rgba(srgb, alpha);
                        }
                    }
                }
            };
        // Ring: a feathered band either side of the outline, lifted over the lawn's tufts.
        band(
            m,
            ring,
            &[
                (-0.42, -0.07, 0.22, 0.22, 0.0, 1.0),
                (-0.07, 0.07, 0.22, 0.22, 1.0, 1.0),
                (0.07, 0.42, 0.22, 0.22, 1.0, 0.0),
            ],
        );
        // Fill: a glow fading inwards from the outline.
        band(m, fill, &[(-3.2, 0.0, 0.2, 0.2, 0.0, 1.0)]);
        // Wall: a curtain of light standing on the outline, fading upwards.
        band(m, wall, &[(0.0, 0.0, 0.05, 2.2, 1.0, 0.0)]);
        // Wash: the whole lot inside the outline, laid over what is under it (its colour as strong as it is past 1).
        if let Some((lin, a)) = washed {
            let v = lin.map(|v| v * a.max(1.0));
            let hot = v.iter().any(|v| *v > 1.0);
            let colour = rgba(from_linear(v, hot), a.min(1.0));
            let slot = beat | if hot { wash | shape::HOT } else { wash };
            let first = m.vertices.len() as u32;
            for p in &path {
                m.vertex(at(*p, 0.0, 0.2), colour, [0.0, 0.0], slot);
            }
            for i in 1..n as u32 - 1 {
                m.indices
                    .extend_from_slice(&[first, first + i, first + i + 1]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The town's first lot: twice the test lot's size, so its ring is drawn halved.
    const FIRST: [f64; 2] = [30.0, 38.0];

    fn lot(states: [f64; 5]) -> LitLot {
        LitLot {
            rect: [10.0, 20.0, 15.0, 19.0],
            y: 2.0,
            public: false,
            states,
        }
    }

    #[test]
    fn a_lot_lit_is_ringed_on_its_pad_and_one_not_lit_is_not_drawn() {
        let mut m = Mesh::default();
        lot_lit(&mut m, &[lot([0.0; 5])], 0.0, FIRST);
        assert!(m.is_empty());
        // Hovered, near: a ring, a glow and a wall (no wash), all added, inside the lot and at its pad.
        lot_lit(
            &mut m,
            &[lot(states(0, (Some(0), None), true, false, false))],
            0.0,
            FIRST,
        );
        let n = 4 * (SEG + 1);
        assert_eq!(m.vertices.len(), 4 * n * 5);
        for v in &m.vertices {
            let [x, y, z] = v.position;
            assert!(
                (9.5..=25.5).contains(&x) && (19.5..=39.5).contains(&z),
                "{x} {z}"
            );
            assert!((2.04..=4.21).contains(&y));
            assert_ne!(v.slot & shape::ADD, 0);
        }
        // Far out a marked lot is washed over too (laid over, not added); a dear one more faintly.
        let mut far = Mesh::default();
        lot_lit(
            &mut far,
            &[lot(states(0, (None, None), true, false, false))],
            1.0,
            FIRST,
        );
        let washed: Vec<_> = far
            .vertices
            .iter()
            .filter(|v| v.slot & shape::ADD == 0)
            .collect();
        assert_eq!(washed.len(), n);
        let mut dear = Mesh::default();
        lot_lit(
            &mut dear,
            &[lot(states(0, (None, None), true, true, false))],
            1.0,
            FIRST,
        );
        let faint = dear
            .vertices
            .iter()
            .find(|v| v.slot & shape::ADD == 0)
            .expect("a wash");
        assert!(faint.colour[3] < washed[0].colour[3]);
    }

    #[test]
    fn a_ring_is_the_first_lot_s_stretched_over_it() {
        let lit = lot(states(0, (Some(0), None), true, false, false));
        let (mut own, mut halved) = (Mesh::default(), Mesh::default());
        lot_lit(&mut own, std::slice::from_ref(&lit), 0.0, [15.0, 19.0]);
        lot_lit(&mut halved, &[lit], 0.0, FIRST);
        // (The same lot's outline, whichever first lot; the bands across it halved with the mesh: the ring's
        // outermost point, 0.42 m out of the outline, only 0.21 m out.)
        let max_x = |m: &Mesh| {
            m.vertices
                .iter()
                .map(|v| v.position[0])
                .fold(f32::MIN, f32::max)
        };
        assert!(
            (max_x(&own) - (25.0 - 0.55 + 0.42)).abs() < 1e-3,
            "{}",
            max_x(&own)
        );
        assert!(
            (max_x(&halved) - (25.0 - 0.55 / 2.0 + 0.21)).abs() < 1e-3,
            "{}",
            max_x(&halved)
        );
    }

    #[test]
    fn only_the_chosen_lots_light_beats() {
        let mut m = Mesh::default();
        lot_lit(&mut m, &[lot([0.0, 0.0, 1.0, 0.0, 0.0])], 1.0, FIRST);
        assert!(!m.is_empty() && m.vertices.iter().all(|v| v.slot & shape::BEAT != 0));
        let mut m = Mesh::default();
        lot_lit(&mut m, &[lot([0.0, 1.0, 0.0, 0.0, 0.0])], 1.0, FIRST);
        assert!(!m.is_empty() && m.vertices.iter().all(|v| v.slot & shape::BEAT == 0));
    }

    #[test]
    fn the_states_follow_what_is_hovered_and_chosen() {
        // A marked lot under the pointer is lit as hovered, not marked; the one chosen as chosen, not hovered.
        assert_eq!(
            states(3, (Some(3), None), true, false, false),
            [0.0, 1.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            states(3, (Some(3), Some(3)), true, true, true),
            [1.0, 0.0, 1.0, 0.0, 0.0]
        );
        assert_eq!(
            states(4, (Some(3), None), true, true, false),
            [0.0, 0.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(reach(100.0), 0.0);
        assert_eq!(reach(1300.0), 1.0);
    }
}
