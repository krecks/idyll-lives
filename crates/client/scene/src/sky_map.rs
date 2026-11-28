//! The sky dome colour at a direction: a port of web/src/render/shared/skyMap.ts (W0-061).

use client_base::noise::smoothstep;
use std::f64::consts::PI;

/// The dome's sphere's segments (`sphereData`).
pub const SKY_SEGMENTS: usize = 32;
/// The dome's rows of vertices, top to bottom, and the vertices round each (its first again at its end).
pub const SKY_ROWS: usize = SKY_SEGMENTS + 3;
pub const SKY_COLUMNS: usize = 2 * (SKY_SEGMENTS + 2) + 1;

/// The dome's colour goes from `low` at the horizon to `high` over this band of the direction's height (its sine).
pub const SKY_BAND: [f64; 2] = [0.02, 0.75];
/// The glow round the sun: these shares of its colour at these powers of the cosine from it, from this height up.
pub const SKY_GLOW: [f64; 4] = [0.55, 6.0, 0.6, 48.0];
pub const GLOW_FROM: f64 = -0.05;

/// What the dome's colour is made of: the horizon's and the zenith's (linear), the way to the sun, and its glow's colour (its strength in it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DomeSky {
    pub low: [f64; 3],
    pub high: [f64; 3],
    pub sun: [f64; 3],
    pub glow: [f64; 3],
}

/// The dome's vertex colour for a direction (`dx`, `dy`, `dz`, a unit vector in the space `sky.sun` is in), into `out`:
/// the horizon's colour to the zenith's, and the glow round the sun, linearised twice (`Sky`: the look's colours as it
/// was tuned with them).
pub fn dome_colour(sky: &DomeSky, dx: f64, dy: f64, dz: f64, out: &mut [f64; 3]) {
    let t = smoothstep(SKY_BAND[0], SKY_BAND[1], dy);
    let d = (dx * sky.sun[0] + dy * sky.sun[1] + dz * sky.sun[2]).max(0.0);
    let g = if dy > GLOW_FROM {
        libm::pow(d, SKY_GLOW[1]) * SKY_GLOW[0] + libm::pow(d, SKY_GLOW[3]) * SKY_GLOW[2]
    } else {
        0.0
    };
    for c in 0..3 {
        out[c] = libm::pow(
            libm::pow(
                sky.low[c] + (sky.high[c] - sky.low[c]) * t + sky.glow[c] * g,
                2.2,
            ),
            2.2,
        );
    }
}

/// Where a direction (`dx`, `dy`, `dz`, PlayCanvas space: the dome's own, game space, mirrored in z) falls among the
/// dome's vertices (into `out`): its column, from 0 to `SKY_COLUMNS` - 1, and its row, from 0 (up) to `SKY_ROWS` - 1
/// (down), between whole ones read between the vertices. As the shaders work it out.
pub fn sky_cell(dx: f64, dy: f64, dz: f64, out: &mut [f64; 2]) {
    let h = libm::hypot(libm::hypot(dx, dy), dz);
    let l = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    // (A vertex's direction in the dome's space: (sin a cos b, cos a, -sin a sin b), a down from the top, b round.)
    let row = libm::acos((dy / l).clamp(-1.0, 1.0)) * (SKY_ROWS - 1) as f64 / PI;
    let mut col = libm::atan2(dz, dx) * (SKY_COLUMNS - 1) as f64 / (2.0 * PI);
    if col < 0.0 {
        col += (SKY_COLUMNS - 1) as f64;
    }
    out[0] = col;
    out[1] = row;
}

/// The direction (PlayCanvas space) of the dome's vertex at `col`, `row` (whole), into `out`.
pub fn sky_vertex(col: f64, row: f64, out: &mut [f64; 3]) {
    let a = row * PI / (SKY_ROWS - 1) as f64;
    let b = col * 2.0 * PI / (SKY_COLUMNS - 1) as f64;
    out[0] = libm::sin(a) * libm::cos(b);
    out[1] = libm::cos(a);
    out[2] = libm::sin(a) * libm::sin(b);
}

/// The dome's colour behind a direction (PlayCanvas space, `sky.sun` in it too) as `gameSkyAt` works it out: its four
/// vertices' colours round it (`dome_colour`), read between them. For the tests.
pub fn sky_colour_at(sky: &DomeSky, dx: f64, dy: f64, dz: f64) -> [f64; 3] {
    let mut cell = [0.0; 2];
    sky_cell(dx, dy, dz, &mut cell);
    let (col, row) = (cell[0], cell[1]);
    let i = col.floor().min((SKY_COLUMNS - 2) as f64);
    let j = row.floor().min((SKY_ROWS - 2) as f64);
    let (u, v) = (col - i, row - j);
    let at = |a: f64, b: f64| {
        let mut d = [0.0; 3];
        sky_vertex(a, b, &mut d);
        let mut o = [0.0; 3];
        dome_colour(sky, d[0], d[1], d[2], &mut o);
        o
    };
    let (p, q, r, s) = (
        at(i, j),
        at(i + 1.0, j),
        at(i, j + 1.0),
        at(i + 1.0, j + 1.0),
    );
    let mut out = [0.0; 3];
    for c in 0..3 {
        out[c] = (p[c] * (1.0 - u) + q[c] * u) * (1.0 - v) + (r[c] * (1.0 - u) + s[c] * u) * v;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: DomeSky = DomeSky {
        low: [0.66, 0.7, 0.77],
        high: [0.42, 0.55, 0.78],
        sun: [0.8, 0.12, -0.59],
        glow: [0.9, 0.6, 0.35],
    };
    fn engine() -> DomeSky {
        DomeSky {
            sun: [GAME.sun[0], GAME.sun[1], -GAME.sun[2]],
            ..GAME
        }
    }
    fn close(a: f64, b: f64, d: i32) -> bool {
        (a - b).abs() < 0.5 * 10f64.powi(-d)
    }
    fn vertex(c: f64, r: f64) -> [f64; 3] {
        let mut o = [0.0; 3];
        sky_vertex(c, r, &mut o);
        o
    }

    fn positions() -> Vec<f64> {
        crate::model_parts_a::sphere_data(2.0, 2.0, 2.0, SKY_SEGMENTS as f64)
            .positions
            .to_vec()
    }

    #[test]
    fn each_vertex_direction_falls_on_its_own_place_and_is_the_domes_vertex_there() {
        let positions = positions();
        assert_eq!(positions.len() / 3, SKY_ROWS * SKY_COLUMNS);
        let mut o = [0.0; 2];
        for row in 1..SKY_ROWS - 1 {
            for col in 0..SKY_COLUMNS {
                let k = (row * SKY_COLUMNS + col) * 3;
                // (Game space to PlayCanvas's: z mirrored.)
                let (x, y, z) = (positions[k], positions[k + 1], -positions[k + 2]);
                sky_cell(x, y, z, &mut o);
                assert!(close(o[1], row as f64, 6));
                // (The last column is the first again.)
                let cols: &[usize] = if col == SKY_COLUMNS - 1 {
                    &[0, SKY_COLUMNS - 1]
                } else {
                    &[col]
                };
                assert!(cols.iter().any(|&w| (o[0] - w as f64).abs() < 1e-6));
                let v = vertex(col as f64, row as f64);
                for (a, b) in [(v[0], x), (v[1], y), (v[2], z)] {
                    assert!(close(a, b, 6));
                }
            }
        }
        sky_cell(0.0, 1.0, 0.0, &mut o);
        assert_eq!(o[1], 0.0);
        sky_cell(0.0, -1.0, 0.0, &mut o);
        assert!(close(o[1], (SKY_ROWS - 1) as f64, 9));
    }

    #[test]
    fn colour_at_a_vertex_is_the_domes_and_between_them_read_between_the_four() {
        let positions = positions();
        let e = engine();
        for k in [
            SKY_COLUMNS * 17 + 5,
            SKY_COLUMNS * 16 + 40,
            SKY_COLUMNS * 3 + 67,
            SKY_COLUMNS * 20 + 10,
        ] {
            let (x, y, z) = (positions[k * 3], positions[k * 3 + 1], positions[k * 3 + 2]);
            // (The dome's colour of its vertex in its own space, game space; the haze's in PlayCanvas's.)
            let mut dome = [0.0; 3];
            dome_colour(&GAME, x, y, z, &mut dome);
            let haze = sky_colour_at(&e, x, y, -z);
            for c in 0..3 {
                assert!(close(haze[c], dome[c], 6));
            }
        }
        let (a, b) = (vertex(10.0, 17.0), vertex(11.0, 17.0));
        let m = vertex(10.5, 17.0);
        let mid = sky_colour_at(&e, m[0], m[1], m[2]);
        let (mut ca, mut cb) = ([0.0; 3], [0.0; 3]);
        dome_colour(&e, a[0], a[1], a[2], &mut ca);
        dome_colour(&e, b[0], b[1], b[2], &mut cb);
        for c in 0..3 {
            assert!(close(mid[c], (ca[c] + cb[c]) / 2.0, 6));
        }
    }

    #[test]
    fn below_the_band_it_is_the_hazes_own_colour() {
        let [r, g, b] = sky_colour_at(&engine(), -0.6, -0.4, 0.4);
        for (have, want) in [(r, GAME.low[0]), (g, GAME.low[1]), (b, GAME.low[2])] {
            assert!(close(have, libm::pow(libm::pow(want, 2.2), 2.2), 6));
        }
    }
}
