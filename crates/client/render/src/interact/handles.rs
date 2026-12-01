//! The resize handles (`pc/handles.ts` `ResizeHandles`; inventory tools.md 4): blue arrows round the thing picked in
//! Buy mode (or a door or window in Build mode), one a side it can grow towards and one up or down for its height.
//! Floor arrows lie flat, wall arrows stand in the wall's plane, the height arrow turns about y to the camera. Drawn
//! over everything (`over`), unlit, about the same size on screen; picked by distance on screen (`handle_at`).
//! The land brush's cursor (`pc/landCursor.ts`, tools.md 8) is here too: two rings draped over the ground.

use super::mesh::{Mesh, hex, rgba, shape};
use client_base::render_types::{LandCursor, LandCursorTone, ResizeHandle, UseKind};
use std::f64::consts::PI;

/// Arrow length (m) at the reference distance, and that distance (m).
pub const LENGTH: f64 = 0.42;
pub const REFERENCE: f64 = 9.0;
/// A press this close (CSS px) to an arrow's middle takes it.
pub const REACH: f64 = 26.0;
const BLUE: &str = "#4FA7E8";
const HOT: &str = "#9AD4FF";

/// The arrow's outline in its own space (along, across): the shaft from the tail to the head's base, then the head.
const OUTLINE: [[f64; 2]; 7] = [
    [-LENGTH / 2.0, -0.06],
    [LENGTH * 0.05, -0.06],
    [LENGTH * 0.05, -0.15],
    [LENGTH / 2.0, 0.0],
    [LENGTH * 0.05, 0.15],
    [LENGTH * 0.05, 0.06],
    [-LENGTH / 2.0, 0.06],
];
const ARROW: [u32; 9] = [0, 1, 5, 0, 5, 6, 2, 3, 4];

/// The arrows of `handles` at the game-space points `at` (render rows), from `eye`; `hot` brighter.
pub fn arrows(
    out: &mut Mesh,
    handles: &[ResizeHandle],
    at: &[[f64; 3]],
    hot: Option<&str>,
    eye: [f64; 3],
) {
    for (h, p) in handles.iter().zip(at) {
        let s = ((eye[0] - p[0]).hypot(eye[1] - p[1]).hypot(eye[2] - p[2]) / REFERENCE)
            .clamp(0.55, 2.6);
        let up = h.dir[1] != 0.0;
        // The arrow's own axes in the world: `a` along it, `b` across it.
        let (a, b): ([f64; 3], [f64; 3]) = if up {
            // Pointing up or down, its face turned about y to the camera (+z of the arrow's xy plane at the eye).
            let yaw = (eye[0] - p[0]).atan2(eye[2] - p[2]);
            let across = [yaw.cos(), 0.0, -yaw.sin()];
            ([0.0, h.dir[1].signum(), 0.0], across)
        } else {
            // +x turned onto the direction (a turn about y); flat (the xz plane) or standing (xy).
            let yaw = (-h.dir[2]).atan2(h.dir[0]);
            let (c, sn) = (yaw.cos(), yaw.sin());
            let along = [c, 0.0, -sn];
            let across = if h.wall == Some(true) {
                [0.0, 1.0, 0.0]
            } else {
                [sn, 0.0, c]
            };
            (along, across)
        };
        let colour = rgba(
            hex(if hot == Some(h.id.as_str()) {
                HOT
            } else {
                BLUE
            }),
            1.0,
        );
        let positions: Vec<[f64; 3]> = OUTLINE
            .iter()
            .map(|&[u, v]| std::array::from_fn(|k| p[k] + (a[k] * u + b[k] * v) * s))
            .collect();
        out.triangles(&positions, &ARROW, &IDENTITY, |_| colour, shape::NO_FOG);
    }
}

pub const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// The handle within `REACH` of screen point (`sx`, `sy`) of those at `at`, by `project` (game space to CSS px).
pub fn handle_at<'a>(
    sx: f64,
    sy: f64,
    handles: &'a [ResizeHandle],
    at: &[[f64; 3]],
    project: impl Fn([f64; 3]) -> Option<[f64; 2]>,
) -> Option<&'a str> {
    let mut best = (REACH, None);
    for (h, p) in handles.iter().zip(at) {
        let Some([x, y]) = project(*p) else { continue };
        let d = (x - sx).hypot(y - sy);
        if d < best.0 {
            best = (d, Some(h.id.as_str()));
        }
    }
    best.1
}

/// Segments a ring of the land cursor, and how high it hangs (m).
const SEGMENTS: usize = 64;
const CURSOR_Y: f64 = 0.15;

/// The cursor's colours (sRGB) by what the brush does (`landCursor.ts` `TONES`, step 2's in `uses.ts`).
pub fn tone(t: LandCursorTone) -> &'static str {
    match t {
        LandCursorTone::Up => "#FFD166",
        LandCursorTone::Down => "#B39DDB",
        LandCursorTone::Water => "#4FC3F7",
        LandCursorTone::Cover => "#8BD48B",
        LandCursorTone::Bad => "#EF5350",
        LandCursorTone::Erase => "#ECEFF1",
        LandCursorTone::Use(u) => match u {
            UseKind::Homes => "#F2C94C",
            UseKind::Rows => "#F2994A",
            UseKind::Shops => "#9B6BDF",
            UseKind::Green => "#5DBB63",
            UseKind::Public => "#E05C9A",
        },
    }
}

/// The land cursor: its reach and (where it works at full strength) its inner ring, each a flat band draped over
/// `height` (left out where it is no smaller than the reach less a band, or not above 0). Unlit, clear of the haze.
pub fn land_cursor(out: &mut Mesh, c: &LandCursor, height: impl Fn(f64, f64) -> f64) {
    let band = (c.radius * 0.025).clamp(if c.radius < 2.0 { 0.12 } else { 0.25 }, 3.0);
    let inner = if c.inner > 0.0 && c.inner < c.radius - band {
        c.inner
    } else {
        0.0
    };
    let colour = rgba(hex(tone(c.tone)), 1.0);
    for r in [c.radius, inner] {
        if r <= 0.0 {
            continue;
        }
        let base = out.vertices.len() as u32;
        for s in 0..=SEGMENTS {
            let a = s as f64 / SEGMENTS as f64 * PI * 2.0;
            for rr in [(r - band / 2.0).max(0.0), r + band / 2.0] {
                let (x, z) = (c.x + a.cos() * rr, c.z + a.sin() * rr);
                out.vertex(
                    [x, height(x, z) + CURSOR_Y, z],
                    colour,
                    [0.0, 0.0],
                    shape::NO_FOG,
                );
            }
        }
        for s in 0..SEGMENTS as u32 {
            let [a, b, cc, d] = [0, 1, 2, 3].map(|k| base + s * 2 + k);
            out.indices.extend_from_slice(&[a, cc, b, b, cc, d]);
        }
    }
}

/// A mountain's ghost (`TownStage`'s `svg.ghost path`): `lines` (m) drawn over everything as the TS's SVG strokes
/// them, a line 1.4 CSS px wide in white at 0.85 over its drop shadow (`drop-shadow(0 0 1.5px rgba(40, 46, 90,
/// 0.7))`, a soft band about 3 px each side). Each segment a band facing the camera at `eye` looking along `ahead`
/// (a unit vector), `px` m a CSS pixel at 1 m ahead.
pub fn ghost_lines(
    out: &mut Mesh,
    lines: &[Vec<[f64; 3]>],
    eye: [f64; 3],
    ahead: [f64; 3],
    px: f64,
) {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let shadow = rgba([40.0 / 255.0, 46.0 / 255.0, 90.0 / 255.0], 0.7);
    let white = rgba([1.0; 3], 0.85);
    // (The shadows first: the lines go over every one.)
    for (width, colour, kind) in [(7.4, shadow, shape::GLOW), (1.4, white, shape::PLAIN)] {
        for line in lines {
            for pair in line.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let d = sub(b, a);
                let corner = |p: [f64; 3], s: f64| {
                    let v = sub(p, eye);
                    let side = [
                        d[1] * v[2] - d[2] * v[1],
                        d[2] * v[0] - d[0] * v[2],
                        d[0] * v[1] - d[1] * v[0],
                    ];
                    let k = s * width / 2.0 * px * dot(v, ahead).max(0.0)
                        / dot(side, side).sqrt().max(1e-9);
                    [p[0] + side[0] * k, p[1] + side[1] * k, p[2] + side[2] * k]
                };
                // (Across the band v runs 0 to 1: the shadow's glow is strongest on its middle.)
                out.quad_uv(
                    [
                        corner(a, -1.0),
                        corner(b, -1.0),
                        corner(b, 1.0),
                        corner(a, 1.0),
                    ],
                    [[0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [0.5, 1.0]],
                    colour,
                    kind | shape::NO_FOG,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(id: &str, dir: [f64; 3], wall: bool) -> ResizeHandle {
        ResizeHandle {
            id: id.into(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            dir,
            wall: Some(wall),
        }
    }

    #[test]
    fn arrows_point_their_way_and_keep_their_size_on_screen() {
        let mut m = Mesh::default();
        let eye = [0.0, 9.0, 0.0];
        arrows(
            &mut m,
            &[handle("e", [1.0, 0.0, 0.0], false)],
            &[[0.0, 0.0, 0.0]],
            None,
            eye,
        );
        // 9 m away: its own length, along +x, flat.
        let tip = m.vertices[3].position;
        assert!(
            (tip[0] - (LENGTH / 2.0) as f32).abs() < 1e-6 && tip[1] == 0.0 && tip[2].abs() < 1e-6
        );
        m.clear();
        arrows(
            &mut m,
            &[handle("s", [0.0, 0.0, 1.0], true)],
            &[[0.0, 0.0, 0.0]],
            Some("s"),
            [0.0, 0.0, 90.0],
        );
        // 90 m away: 2.6 times as long, along +z, standing (its head's width up).
        let tip = m.vertices[3].position;
        assert!(
            (tip[2] - (LENGTH / 2.0 * 2.6) as f32).abs() < 1e-5,
            "{tip:?}"
        );
        assert!((m.vertices[2].position[1] - (-0.15 * 2.6) as f32).abs() < 1e-5);
        assert_eq!(m.vertices[0].colour, rgba(hex(HOT), 1.0));
    }

    #[test]
    fn a_press_takes_the_nearest_handle_in_reach() {
        let hs = [
            handle("a", [1.0, 0.0, 0.0], false),
            handle("b", [0.0, 1.0, 0.0], false),
        ];
        let at = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let project = |p: [f64; 3]| Some([100.0 + p[0] * 30.0, 100.0]);
        assert_eq!(handle_at(112.0, 100.0, &hs, &at, project), Some("a"));
        assert_eq!(handle_at(125.0, 100.0, &hs, &at, project), Some("b"));
        assert_eq!(handle_at(100.0, 140.0, &hs, &at, project), None);
    }

    #[test]
    fn the_land_cursor_drops_an_inner_ring_too_wide_or_none() {
        let mut m = Mesh::default();
        let c = LandCursor {
            x: 0.0,
            z: 0.0,
            radius: 10.0,
            inner: 4.0,
            tone: LandCursorTone::Up,
        };
        land_cursor(&mut m, &c, |_, _| 1.0);
        assert_eq!(m.vertices.len(), 2 * 65 * 2);
        // (The reach's band: 0.25 m wide at 10 m.)
        assert!(
            (m.vertices[1].position[0] - 10.125).abs() < 1e-6 && m.vertices[0].position[1] == 1.15
        );
        m.clear();
        land_cursor(&mut m, &LandCursor { inner: 9.9, ..c }, |_, _| 0.0);
        assert_eq!(m.vertices.len(), 130);
    }

    #[test]
    fn a_ghosts_line_is_its_width_on_screen_and_faces_the_camera() {
        let mut m = Mesh::default();
        // A line across, 10 m ahead of an eye looking along +z, 0.001 m a pixel at 1 m: its shadow, then the line.
        let lines = vec![vec![[-1.0, 0.0, 10.0], [1.0, 0.0, 10.0]]];
        ghost_lines(&mut m, &lines, [0.0; 3], [0.0, 0.0, 1.0], 0.001);
        assert_eq!(m.vertices.len(), 8);
        let across = |k: usize| (m.vertices[k + 3].position[1] - m.vertices[k].position[1]).abs();
        assert!((across(4) - 0.014).abs() < 1e-6, "{}", across(4));
        assert!((across(0) - 0.074).abs() < 1e-6, "{}", across(0));
        assert!(m.vertices.iter().all(|v| v.position[2] == 10.0));
        assert_eq!(m.vertices[4].colour, [255, 255, 255, 217]);
    }
}
