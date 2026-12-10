//! Bed quilts (residents sleep under the covers), engine-neutral: the quilt's shape, draped over a body's lying pose,
//! and its tint per bed. One quilt mesh per body type, drawn with one instance
//! per resident asleep in a bed (none at all while nobody is), in that bed's colours (`residents` `writeBlanket`); the
//! engines make the mesh and its material.
//!
//! The quilt is a height field draped over the actual lying pose (the body skinned once on the CPU at load): heights
//! are tented and blurred so the cloth bridges between the feet, knees, hips and the hands resting on the belly, then
//! it drapes over both sides and the foot end and has a turned-down sheet band and a thick edge at the chest. Local
//! frame: the Sim's slot on the mattress (x across, y up from the mattress top, z towards the feet; scale 1); the
//! instance matrix fits it to the Sim's size, the slot width and the bed's foot end.

/// Nominal width (m) of the quilt's top; instances scale it to the slot.
pub const BLANKET_WIDTH: f64 = 1.0;
/// Length (m) of the quilt past the toes before it is stretched to the bed.
pub const STRETCH: f64 = 0.32;
/// Lowest quilt height above the mattress top (clears the bed model's foot runner).
const FLOOR: f64 = 0.1;
const CELL: f64 = 0.02;
pub const DROP: f64 = 0.32;

/// A quilt's mesh (`quilt_geometry`) and where its edges are.
#[derive(Clone, Debug)]
pub struct QuiltGeometry {
    /// Vertices (x, y, z), its texture coordinates (u across, v metres from the top edge) and triangles (facing up,
    /// the game's winding); normals are the engine's to compute (smooth, from the triangles).
    pub positions: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    /// Local z of the foot edge (where the foot drape starts), for fitting to the bed.
    pub foot_z: f64,
    /// Local z just past the toes: the quilt beyond it stretches to the bed's foot end (`blanketExt`).
    pub toe_z: f64,
    /// Local z of the top (chest) edge.
    pub top_z: f64,
}

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// JavaScript's `Math.round`.
fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// Builds the quilt from lying-pose vertex positions (x, y above the mattress, z; scale 1). `chest_z` is where the top
/// edge goes (just below the armpits), `feet_z` the tips of the toes; `past`, how far (m) the quilt reaches past them,
/// and `drop`, how far its sides and foot end hang down past the top (a curled-up sleeper's throw on a sofa: short of
/// its arm, and just over the seat cushion's front edge); `tucked`, its top edge tucked down to the mattress (a bed's),
/// else lying over the body there (a throw pulled up to the neck).
pub fn quilt_geometry(
    lying: &[f32],
    chest_z: f64,
    feet_z: f64,
    past: f64,
    drop: f64,
    tucked: bool,
) -> QuiltGeometry {
    let top_z = chest_z;
    let toe_z = feet_z + 0.05;
    let foot_z = feet_z + past;
    let half = BLANKET_WIDTH / 2.0;
    let nx = round(BLANKET_WIDTH / CELL) as usize + 1;
    let nz = round((foot_z - top_z) / CELL) as usize + 1;
    let mut h = vec![0f32; nx * nz];
    // Splat the body (max height per cell, a little dilated).
    for v in (0..lying.len()).step_by(3) {
        let (x, y, z) = (f(lying[v]), f(lying[v + 1]), f(lying[v + 2]));
        if z < top_z - 0.05 || y <= 0.0 {
            continue;
        }
        let ci = round((x + half) / CELL) as i64;
        let cj = round((z - top_z) / CELL) as i64;
        for dj in -2..=2i64 {
            for di in -2..=2i64 {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx as i64 || j >= nz as i64 {
                    continue;
                }
                let k = j as usize * nx + i as usize;
                if y > f(h[k]) {
                    h[k] = y as f32;
                }
            }
        }
    }
    let splat_h = h.clone();
    // Tent: the cloth hangs between high points (gentle along the body, steeper across it).
    let mut tent = |stride: usize, count: usize, lines: usize, line_stride: usize, slope: f64| {
        for l in 0..lines {
            let base = l * line_stride;
            for a in 1..count {
                h[base + a * stride] = f(h[base + a * stride])
                    .max(f(h[base + (a - 1) * stride]) - slope * CELL)
                    as f32;
            }
            for a in (0..count - 1).rev() {
                h[base + a * stride] = f(h[base + a * stride])
                    .max(f(h[base + (a + 1) * stride]) - slope * CELL)
                    as f32;
            }
        }
    };
    tent(nx, nz, nx, 1, 0.45);
    tent(1, nx, nz, nx, 0.9);
    // Blur (separable box, 3 passes) and lift by the clearance / thickness.
    let mut tmp = vec![0f32; h.len()];
    for _pass in 0..3 {
        for j in 0..nz {
            for i in 0..nx {
                let (mut s, mut n) = (0.0, 0.0);
                for d in -2..=2i64 {
                    let ii = i as i64 + d;
                    if ii >= 0 && ii < nx as i64 {
                        s += f(h[j * nx + ii as usize]);
                        n += 1.0;
                    }
                }
                tmp[j * nx + i] = (s / n) as f32;
            }
        }
        for j in 0..nz {
            for i in 0..nx {
                let (mut s, mut n) = (0.0, 0.0);
                for d in -2..=2i64 {
                    let jj = j as i64 + d;
                    if jj >= 0 && jj < nz as i64 {
                        s += f(tmp[jj as usize * nx + i]);
                        n += 1.0;
                    }
                }
                h[j * nx + i] = (s / n) as f32;
            }
        }
    }
    // Clearance (shoes, breathing); past the toes the cloth falls to the mattress, then lies flat.
    // Enforce the unblurred dilated body peak height so narrow knees/toes never poke through after box blur.
    let toe_row = round((toe_z - top_z) / CELL).max(0.0).min((nz - 1) as f64) as usize;
    for j in 0..nz {
        let z = top_z + j as f64 * CELL;
        for i in 0..nx {
            let k = j * nx + i;
            let body_clear = f(splat_h[k]) + 0.035;
            let surface_h = f(h[k]).max(f(splat_h[k]) + 0.01);
            let mut v = surface_h + 0.04;
            if z > toe_z {
                let toe_base =
                    f(h[toe_row * nx + i]).max(f(splat_h[toe_row * nx + i]) + 0.01) + 0.04;
                v = v.min(toe_base - 1.1 * (z - toe_z)).max(body_clear);
            } else {
                v = v.max(body_clear);
            }
            // Floor: over the bed's own throw / runner at the foot end.
            h[k] = v.max(FLOOR) as f32;
        }
    }
    // Edges: the quilt rounds off over the mattress edge before it drops.
    for j in 0..nz {
        for i in 0..nx {
            let e = i.min(nx - 1 - i) as f64 * CELL;
            if e < 0.08 {
                let k = j * nx + i;
                h[k] = (FLOOR * 0.6)
                    .max(f(h[k]) * (0.35 + 0.65 * (e / 0.08)) + 0.012 * (1.0 - e / 0.08))
                    as f32;
            }
        }
    }

    // Grid with drapes: columns [drop, rounded edge, top..., edge, drop], rows [lip, top..., foot edge, drop].
    let mut xs: Vec<f64> = vec![-half - 0.03, -half - 0.012];
    for i in 0..nx {
        xs.push(-half + i as f64 * CELL);
    }
    xs.push(half + 0.012);
    xs.push(half + 0.03);
    let mut zs: Vec<f64> = vec![top_z + 0.004];
    for j in 0..nz {
        zs.push(top_z + j as f64 * CELL);
    }
    zs.push(foot_z + 0.012);
    zs.push(foot_z + 0.03);
    let (w, d) = (xs.len(), zs.len());
    let mut pos = vec![0f32; w * d * 3];
    let mut uv = vec![0f32; w * d * 2];
    let h_at = |c: i64, r: i64| {
        f(h[(r.max(0).min(nz as i64 - 1)) as usize * nx + (c.max(0).min(nx as i64 - 1)) as usize])
    };
    for r in 0..d {
        for c in 0..w {
            let gi = c as i64 - 2;
            let gj = r as i64 - 1;
            let mut y = h_at(gi, gj);
            let side_drop = if c == 0 || c == w - 1 {
                drop
            } else if c == 1 || c == w - 2 {
                0.05
            } else {
                0.0
            };
            let foot_drop = if r == d - 1 {
                drop
            } else if r == d - 2 {
                0.05
            } else {
                0.0
            };
            y -= side_drop.max(foot_drop);
            if r == 0 {
                // Thick top edge, tucked to the mattress (or sagging over the shoulder).
                y = if tucked { 0.012 } else { y * 0.35 };
            }
            let k = r * w + c;
            pos[k * 3] = xs[c] as f32;
            pos[k * 3 + 1] = y as f32;
            pos[k * 3 + 2] = zs[r] as f32;
            // u: across (0..1 over the top, beyond on the drapes); v: metres from the top edge.
            uv[k * 2] = ((xs[c] + half) / BLANKET_WIDTH) as f32;
            uv[k * 2 + 1] = (zs[r] - top_z + if r == 0 { -0.02 } else { 0.0 } + foot_drop) as f32;
        }
    }
    let mut idx: Vec<u32> = Vec::new();
    for r in 0..d - 1 {
        for c in 0..w - 1 {
            let a = (r * w + c) as u32;
            let b = a + 1;
            let cc = a + w as u32 + 1;
            let dd = a + w as u32;
            // Facing up (the game's winding: clockwise seen from above with z towards the viewer's bottom).
            idx.extend([a, dd, cc, a, cc, b]);
        }
    }
    QuiltGeometry {
        positions: pos,
        uvs: uv,
        indices: idx,
        foot_z,
        toe_z,
        top_z,
    }
}

/// The cover's grey in the texture (sRGB byte): a quilt's tint is its bed's colour over it (`quilt_tint`).
pub const COVER: f64 = 230.0;

/// An sRGB hex colour channel (`#rrggbb`, from `at`) in linear light: the byte / 255, to the power 2.2 (the game's decoding).
fn hex_linear(hex: &str, at: usize) -> f64 {
    if !hex.starts_with('#') || hex.len() != 7 {
        return 0.0;
    }
    (f64::from(i32::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0)) / 255.0).powf(2.2)
}

/// A quilt's `blanketTint` (linear rgb) for a bed's bedding colour (sRGB hex): that colour where the cover is plain.
pub fn quilt_tint(hex: &str, out: &mut [f32], o: usize) {
    let k = 1.0 / (COVER / 255.0).powf(2.2);
    out[o] = (hex_linear(hex, 1) * k) as f32;
    out[o + 1] = (hex_linear(hex, 3) * k) as f32;
    out[o + 2] = (hex_linear(hex, 5) * k) as f32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quilt_clears_sharp_knee_and_foot_peaks_without_clipping() {
        let mut lying = Vec::new();
        // Flat torso baseline, narrow tall knee peak (z = 0.60, y = 0.34), and toe peak (z = 1.05, y = 0.24).
        for z_step in 0..24 {
            let z = 0.10 + f64::from(z_step) * 0.04;
            for x in [-0.12_f32, 0.0, 0.12] {
                lying.extend_from_slice(&[x, 0.18, z as f32]);
            }
        }
        lying.extend_from_slice(&[-0.08, 0.34, 0.60, 0.08, 0.34, 0.60]);
        lying.extend_from_slice(&[-0.06, 0.24, 1.05, 0.06, 0.24, 1.05]);

        let q = quilt_geometry(&lying, 0.0, 1.05, STRETCH, DROP, true);
        let clear_above = |tx: f32, tz: f32, peak_y: f32| {
            let max_q = q
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|p| (p[0] - tx).abs() <= 0.03 && (p[2] - tz).abs() <= 0.03)
                .map(|p| p[1])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(
                max_q >= peak_y + 0.034,
                "quilt height {max_q} clipped peak ({tx}, {tz}, {peak_y})"
            );
        };
        clear_above(-0.08, 0.60, 0.34);
        clear_above(0.08, 0.60, 0.34);
        clear_above(-0.06, 1.05, 0.24);
        clear_above(0.06, 1.05, 0.24);
    }
}
