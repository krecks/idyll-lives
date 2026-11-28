//! The selection marker over the selected resident (`pc/selectionMarker.ts`; inventory tools.md 5): `model.marker`,
//! a soft four-point star, unlit, its faces shaded by vertex colours (a hot core, deeper towards the ray tips), a
//! thin deeper outline (an inverted hull: pushed out along the normals and wound the other way round, so its front
//! faces are the ones culled) and a faint added glow disc behind it. All three face the camera, float clear of the
//! head with a slow bob and a breathing pulse (none with reduced motion), grow a little with the camera's distance
//! and take the resident's mood colour (`LOOK.marker`, by `EMOTION_MOOD`). Today's `HOT` (PlayCanvas clamps an
//! emissive vertex colour to 1) is dropped: the colours past 1 go through `shape::HOT`.

use super::mesh::{Mesh, from_linear, hex, rgba, shape};
use crate::lot::Part;
use client_scene::look::LOOK;

/// How far the outline stands off the star (m, along its normals).
const OUTLINE: f64 = 0.009;

/// The marker colour slot (0 great .. 4 bad) of an emotion id; none or another: 1.
pub fn emotion_mood(id: &str) -> usize {
    match id {
        "happy" | "flirty" | "confident" | "focused" | "inspired" | "energized" | "relaxed" => 0,
        "embarrassed" | "sad" | "tense" => 3,
        "angry" => 4,
        _ => 1,
    }
}

/// The camera's axes in game space: right, up, forward (the way it looks).
pub type Axes = [[f64; 3]; 3];

/// Where the marker stands this frame: the star's matrix and the glow's (column-major), and the breath.
pub fn pose(
    head: [f64; 3],
    eye: [f64; 3],
    axes: &Axes,
    now_ms: f64,
    still: bool,
) -> ([f64; 16], [f64; 16], f64) {
    let [x, head_y, z] = head;
    let t = if still { 0.0 } else { now_ms * 0.001 };
    let breath = (t * 2.4).sin();
    let dist = (eye[0] - x).hypot(eye[1] - head_y).hypot(eye[2] - z);
    let grow = 1.0 + ((dist - 5.0).max(0.0) * 0.06).min(2.2);
    let s = grow * (1.0 + breath * 0.05);
    // Clear of the head: the lower ray's tip stays ~8 cm above it at any size.
    let by = head_y + 0.07 + 0.19 * grow + (t * 1.5).sin() * 0.03;
    let hs = 0.62 * s * (1.0 + breath * 0.06);
    let (mut m, mut hm) = ([0.0; 16], [0.0; 16]);
    for (r, a) in axes.iter().enumerate() {
        for k in 0..3 {
            m[r * 4 + k] = a[k] * s;
            hm[r * 4 + k] = a[k] * hs;
        }
    }
    let f = axes[2];
    (m[12], m[13], m[14], m[15]) = (x, by, z, 1.0);
    // The glow nudged just behind the star (away from the camera).
    (hm[12], hm[13], hm[14], hm[15]) = (x + f[0] * 0.04, by + f[1] * 0.04, z + f[2] * 0.04, 1.0);
    (m, hm, breath)
}

/// The marker over `head` in mood `slot`'s colour: the star and its outline into `solid` (the `marker` list), the
/// glow into `veil`. Without the star's file (`star` empty) the glow alone.
#[allow(clippy::too_many_arguments)]
pub fn marker(
    solid: &mut Mesh,
    veil: &mut Mesh,
    star: &[Part],
    head: [f64; 3],
    slot: usize,
    eye: [f64; 3],
    axes: &Axes,
    now_ms: f64,
    still: bool,
) {
    let (m, hm, breath) = pose(head, eye, axes, now_ms, still);
    let palette = &LOOK.marker;
    let c = hex(palette
        .get(slot)
        .or(palette.first())
        .map_or("#FFFFFF", |s| s.as_str()))
    .map(|v| v.powf(2.2) * 1.2);
    let glow = 1.0 + breath * 0.12;
    let outline = [c[0] * 0.16, c[1] * 0.13, c[2] * 0.12];
    let h = 0.22 * (1.0 + breath * 0.25);
    for part in star {
        let p: Vec<[f64; 3]> = part
            .vertices
            .iter()
            .map(|v| v.position.map(f64::from))
            .collect();
        let n: Vec<[f64; 3]> = part
            .vertices
            .iter()
            .map(|v| v.normal.map(|x| f64::from(x) / 32767.0))
            .collect();
        // The outline first: pushed out, wound the other way (its back faces drawn), the mood's colour much deeper.
        let hull: Vec<[f64; 3]> = p
            .iter()
            .zip(&n)
            .map(|(p, n)| std::array::from_fn(|k| p[k] + n[k] * OUTLINE))
            .collect();
        let back: Vec<u32> = part
            .indices
            .chunks(3)
            .flat_map(|t| [t[0], t[2], t[1]])
            .collect();
        let deep = rgba(from_linear(outline, false), 1.0);
        solid.triangles(&hull, &back, &m, |_| deep, shape::NO_FOG);
        // Pillowy: a hot core that blooms, brightest on the faces turned to the viewer, deeper towards the tips.
        solid.triangles(
            &p,
            &part.indices,
            &m,
            |i| {
                let r = p[i][0].hypot(p[i][1]);
                let face = n[i][2].abs() * 0.75 + n[i][1].max(0.0) * 0.25;
                let k = (0.7 + 0.3 * face) * (1.45 - 0.6 * (r / 0.16).min(1.0));
                rgba(from_linear(c.map(|v| v * glow * k), true), 1.0)
            },
            shape::NO_FOG | shape::HOT,
        );
    }
    let corner = |u: f64, v: f64| {
        std::array::from_fn(|k| hm[k] * (u - 0.5) + hm[4 + k] * (v - 0.5) + hm[12 + k])
    };
    veil.quad(
        [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ],
        rgba(from_linear(c.map(|v| v * h), false), 1.0),
        shape::GLOW | shape::ADD | shape::NO_FOG,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_floats_clear_of_the_head_growing_with_the_distance() {
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let (m, hm, _) = pose([1.0, 1.7, 2.0], [1.0, 1.7, -8.0], &axes, 0.0, true);
        // 10 m off: grows by 0.3; still, no bob nor breath.
        assert!((m[0] - 1.3).abs() < 1e-12 && (m[13] - (1.7 + 0.07 + 0.19 * 1.3)).abs() < 1e-12);
        assert!((hm[0] - 0.62 * 1.3).abs() < 1e-12 && (hm[14] - 2.04).abs() < 1e-12);
        let (far, ..) = pose([0.0; 3], [0.0, 0.0, 100.0], &axes, 0.0, true);
        assert!((far[0] - 3.2).abs() < 1e-12);
        assert_eq!(
            (
                emotion_mood("angry"),
                emotion_mood("sad"),
                emotion_mood("?")
            ),
            (4, 3, 1)
        );
    }
}
