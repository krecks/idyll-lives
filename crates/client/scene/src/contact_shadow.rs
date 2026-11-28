//! Contact shadow shapes: a port of web/src/render/shared/contactShadow.ts (W0-074).
//!
//! Contact shadows shaped like what casts them: a model's darkness on the floor, worked out once
//! from its geometry at rest (`contact_shape`), and an atlas of those (`contact_atlas`) that one
//! instanced draw reads, each copy its own tile.
//!
//! The shape is how near the model comes to the floor, seen from above: every triangle laid flat
//! on a grid round its outline, each cell keeping the lowest point over it. What touches the floor
//! (a cabinet's plinth, a chair's feet) is darkest; a seat or a table top above it darkens less, the
//! higher it is (`HALF`); a lamp's shade hardly at all. Softened by two box blurs, so the shadow
//! spills past the model's edge as the round blob did, and its opacity the shade's square root: the
//! spill, half the shade at the edge and fading out, is what shows round the model.
//!
//! A tile is `CONTACT_TILE` texels a side (one byte each: the shadow's opacity), its outermost ring
//! left clear so that the tiles sampled side by side in the atlas don't run into each other. Rows
//! go along +z and columns along +x of the model's space (the quad's v and u: `contactBlob`).

use std::sync::LazyLock;

use client_base::js;
use serde_json::json;

use crate::model_parts_a::Floats;
use crate::model_parts_b::data_box;
use crate::tune::tuned;

/// Texels a side of a tile.
pub const CONTACT_TILE: usize = 32;
/// Cells a side of the grid the triangles are laid on, per texel (thin legs fall between cells less).
const SUPERSAMPLE: usize = 4;

struct Shape {
    margin: f64,
    blur: f64,
    half: f64,
    peak: f64,
}

/// The shadow's shape (`?tune=contactShadow.…` on the dev server):
/// - `margin`: room round the model's outline (m), where the blur spills;
/// - `blur`: radius of each of the two box blurs (m; a texel at least);
/// - `half`: height above the model's bottom (m) at which something over the floor shades it half as dark as touching it;
/// - `peak`: the shadow's opacity where the model touches the floor (0.6 until 2026-11-18: from the play camera a
///   sofa and a table sat lightly on the floor, most of all on Low, which has no contact shading; at 1 the slot
///   under a low shelf is black).
static TUNED: LazyLock<Shape> = LazyLock::new(|| {
    let base = json!({ "margin": 0.3, "blur": 0.12, "half": 0.5, "peak": 0.8 });
    let v = tuned("contactShadow", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    Shape {
        margin: n("margin"),
        blur: n("blur"),
        half: n("half"),
        peak: n("peak"),
    }
});

/// A model's contact shadow: its tile, and the rectangle of model space (m, x and z) it covers.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactShape {
    pub min_x: f64,
    pub max_x: f64,
    pub min_z: f64,
    pub max_z: f64,
    /// `CONTACT_TILE`² opacities, rows along +z.
    pub alpha: Vec<u8>,
}

/// Geometry to lay flat: positions (x, y, z) and triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactPiece {
    pub positions: Floats,
    pub indices: Vec<u32>,
}

/// The contact shadow of `pieces` (model space, at rest), or None when they have no triangles.
pub fn contact_shape(pieces: &[ContactPiece]) -> Option<ContactShape> {
    if !pieces.iter().any(|p| p.indices.len() >= 3) {
        return None;
    }
    let Shape {
        margin,
        blur,
        half,
        peak,
    } = *TUNED;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pieces {
        let b = data_box(&p.positions);
        for k in 0..3 {
            lo[k] = lo[k].min(b.lo[k]);
            hi[k] = hi[k].max(b.hi[k]);
        }
    }
    if !(lo[0] + lo[1] + lo[2] + hi[0] + hi[2]).is_finite() {
        return None;
    }
    let [lo_x, lo_y, lo_z] = lo;
    let [hi_x, _, hi_z] = hi;
    let min_x = lo_x - margin;
    let min_z = lo_z - margin;
    let w = hi_x - lo_x + 2.0 * margin;
    let d = hi_z - lo_z + 2.0 * margin;
    let n = CONTACT_TILE * SUPERSAMPLE;
    // The lowest point over each cell (its centre), above the model's bottom.
    let mut near = vec![f32::INFINITY; n * n];
    let sx = n as f64 / w;
    let sz = n as f64 / d;
    for piece in pieces {
        let p = &piece.positions;
        let indices = &piece.indices;
        let mut t = 0;
        while t + 2 < indices.len() {
            let a = indices[t] as usize * 3;
            let b = indices[t + 1] as usize * 3;
            let c = indices[t + 2] as usize * 3;
            t += 3;
            // In cells, a cell's centre at whole numbers.
            let (ax, az) = (
                (p.get(a) - min_x) * sx - 0.5,
                (p.get(a + 2) - min_z) * sz - 0.5,
            );
            let (bx, bz) = (
                (p.get(b) - min_x) * sx - 0.5,
                (p.get(b + 2) - min_z) * sz - 0.5,
            );
            let (cx, cz) = (
                (p.get(c) - min_x) * sx - 0.5,
                (p.get(c + 2) - min_z) * sz - 0.5,
            );
            let area = (bx - ax) * (cz - az) - (cx - ax) * (bz - az);
            // (Upright faces cover no floor.)
            if area.abs() < 1e-9 {
                continue;
            }
            let inv = 1.0 / area;
            let ay = p.get(a + 1) - lo_y;
            let by = p.get(b + 1) - lo_y;
            let cy = p.get(c + 1) - lo_y;
            let i0 = f64::max(0.0, ax.min(bx).min(cx).ceil());
            let i1 = f64::min((n - 1) as f64, ax.max(bx).max(cx).floor());
            let j0 = f64::max(0.0, az.min(bz).min(cz).ceil());
            let j1 = f64::min((n - 1) as f64, az.max(bz).max(cz).floor());
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    // Barycentric weights (either winding: the signed areas share the triangle's sign).
                    let wa = ((bx - i) * (cz - j) - (cx - i) * (bz - j)) * inv;
                    let wb = ((cx - i) * (az - j) - (ax - i) * (cz - j)) * inv;
                    let wc = 1.0 - wa - wb;
                    if !(wa < -1e-6 || wb < -1e-6 || wc < -1e-6) {
                        let y = wa * ay + wb * by + wc * cy;
                        let k = j as usize * n + i as usize;
                        if y < near[k] as f64 {
                            near[k] = y as f32;
                        }
                    }
                    i += 1.0;
                }
                j += 1.0;
            }
        }
    }
    // Each texel: the shade of its cells, averaged.
    let tl = CONTACT_TILE;
    let mut shade = vec![0f32; tl * tl];
    for j in 0..n {
        for i in 0..n {
            let h = near[j * n + i];
            if h == f32::INFINITY {
                continue;
            }
            let r = h as f64 / half;
            let k = (j / SUPERSAMPLE) * tl + i / SUPERSAMPLE;
            shade[k] =
                (shade[k] as f64 + 1.0 / (1.0 + r * r) / (SUPERSAMPLE * SUPERSAMPLE) as f64) as f32;
        }
    }
    let rx = f64::max(1.0, js::round(blur / (w / tl as f64))) as usize;
    let rz = f64::max(1.0, js::round(blur / (d / tl as f64))) as usize;
    for _ in 0..2 {
        shade = box_blur(&box_blur(&shade, rx, 1, tl), rz, tl, tl);
    }
    let mut alpha = vec![0u8; tl * tl];
    for j in 1..tl - 1 {
        for i in 1..tl - 1 {
            let s = (shade[j * tl + i] as f64).min(1.0);
            alpha[j * tl + i] = js::round(255.0 * peak * s.sqrt()) as u8;
        }
    }
    Some(ContactShape {
        min_x,
        max_x: min_x + w,
        min_z,
        max_z: min_z + d,
        alpha,
    })
}

/// `src` (a `size`² grid) blurred by a box `r` texels each way along one axis (`step`: 1 along rows, `size` across them); past the edge is clear.
fn box_blur(src: &[f32], r: usize, step: usize, size: usize) -> Vec<f32> {
    let mut out = vec![0f32; src.len()];
    let across = if step == 1 { size } else { 1 };
    for line in 0..size {
        let base = line * across;
        let mut sum = 0f64;
        for k in 0..r {
            // (past the grid reads undefined in the TS: NaN)
            sum += src.get(base + k * step).map_or(f64::NAN, |v| *v as f64);
        }
        for k in 0..size {
            if k + r < size {
                sum += src[base + (k + r) * step] as f64;
            }
            if k >= r + 1 {
                sum -= src[base + (k - r - 1) * step] as f64;
            }
            out[base + k * step] = (sum / (2 * r + 1) as f64) as f32;
        }
    }
    out
}

/// Tiles side by side: the atlas's size and texels (a byte each), and each tile's rectangle in it (u, v, width, height; 0 to 1).
#[derive(Debug, Clone, PartialEq)]
pub struct ContactAtlas {
    pub width: usize,
    pub height: usize,
    pub texels: Vec<u8>,
    pub rects: Vec<[f32; 4]>,
}

/// The atlas of `tiles` (`CONTACT_TILE`² each), in rows as square as they go.
pub fn contact_atlas(tiles: &[Vec<u8>]) -> ContactAtlas {
    let t = CONTACT_TILE;
    let cols = usize::max(1, (tiles.len() as f64).sqrt().ceil() as usize);
    let rows = usize::max(1, (tiles.len() as f64 / cols as f64).ceil() as usize);
    let width = cols * t;
    let height = rows * t;
    let mut texels = vec![0u8; width * height];
    let rects = tiles
        .iter()
        .enumerate()
        .map(|(n, tile)| {
            let (c, r) = (n % cols, n / cols);
            for j in 0..t {
                let at = (r * t + j) * width + c * t;
                texels[at..at + t].copy_from_slice(&tile[j * t..j * t + t]);
            }
            [
                ((c * t) as f64 / width as f64) as f32,
                ((r * t) as f64 / height as f64) as f32,
                (t as f64 / width as f64) as f32,
                (t as f64 / height as f64) as f32,
            ]
        })
        .collect();
    ContactAtlas {
        width,
        height,
        texels,
        rects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: usize = CONTACT_TILE;

    /// A flat quad from (x0, z0) to (x1, z1) at height y.
    fn quad(x0: f64, z0: f64, x1: f64, z1: f64, y: f64) -> ContactPiece {
        ContactPiece {
            positions: Floats::F64(vec![x0, y, z0, x1, y, z0, x1, y, z1, x0, y, z1]),
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    /// The texel of a shape's tile over model point (x, z).
    fn at(shape: &ContactShape, x: f64, z: f64) -> u8 {
        let i = (((x - shape.min_x) / (shape.max_x - shape.min_x)) * T as f64).floor() as usize;
        let j = (((z - shape.min_z) / (shape.max_z - shape.min_z)) * T as f64).floor() as usize;
        shape.alpha[j * T + i]
    }

    #[test]
    fn nothing_to_lay_flat_no_shape() {
        assert!(contact_shape(&[]).is_none());
        let p = ContactPiece {
            positions: Floats::F64(vec![0.0, 0.0, 0.0]),
            indices: vec![],
        };
        assert!(contact_shape(&[p]).is_none());
    }

    #[test]
    fn covers_the_outline_with_room_round_it_its_edge_clear() {
        let shape = contact_shape(&[quad(-0.5, -0.3, 0.5, 0.3, 0.0)]).unwrap();
        assert!(shape.min_x < -0.5);
        assert!(shape.max_z > 0.3);
        for k in 0..T {
            assert_eq!(shape.alpha[k], 0);
            assert_eq!(shape.alpha[(T - 1) * T + k], 0);
            assert_eq!(shape.alpha[k * T], 0);
            assert_eq!(shape.alpha[k * T + T - 1], 0);
        }
    }

    #[test]
    fn darkest_where_it_touches_the_floor_lighter_the_higher_it_is() {
        let floor = contact_shape(&[quad(-0.5, -0.5, 0.5, 0.5, 0.0)]).unwrap();
        // (The model's bottom is its lowest point: a foot under the raised top.)
        let table = contact_shape(&[
            quad(-0.5, -0.5, 0.5, 0.5, 0.75),
            quad(0.4, 0.4, 0.45, 0.45, 0.0),
        ])
        .unwrap();
        assert!(at(&floor, 0.0, 0.0) > 140);
        assert!((at(&table, 0.0, 0.0) as f64) < at(&floor, 0.0, 0.0) as f64 * 0.6);
        assert!(at(&table, 0.0, 0.0) > 0);
    }

    #[test]
    fn keeps_its_shape_rows_along_z_columns_along_x() {
        // An L: a long arm along x at the near z, a short one up z at the low x.
        let shape = contact_shape(&[
            quad(-1.0, -1.0, 1.0, -0.6, 0.0),
            quad(-1.0, -0.6, -0.6, 1.0, 0.0),
        ])
        .unwrap();
        assert!(at(&shape, 0.8, -0.8) > 100);
        assert!(at(&shape, -0.8, 0.8) > 100);
        assert_eq!(at(&shape, 0.6, 0.6), 0);
    }

    #[test]
    fn either_winding() {
        let q = quad(-0.5, -0.5, 0.5, 0.5, 0.0);
        let flipped = ContactPiece {
            positions: q.positions.clone(),
            indices: vec![0, 2, 1, 0, 3, 2],
        };
        assert_eq!(
            contact_shape(&[flipped]).unwrap().alpha,
            contact_shape(&[q]).unwrap().alpha
        );
    }

    #[test]
    fn atlas_tiles_side_by_side_each_where_its_rectangle_says() {
        let tiles = vec![vec![5u8; T * T], vec![7u8; T * T], vec![9u8; T * T]];
        let atlas = contact_atlas(&tiles);
        assert_eq!((atlas.width, atlas.height), (2 * T, 2 * T));
        assert_eq!(atlas.rects.len(), tiles.len());
        for (n, rect) in atlas.rects.iter().enumerate() {
            let x = js::round(rect[0] as f64 * atlas.width as f64) as usize;
            let y = js::round(rect[1] as f64 * atlas.height as f64) as usize;
            assert_eq!([rect[2], rect[3]], [0.5, 0.5]);
            assert_eq!(
                atlas.texels[(y + 5) * atlas.width + x + 3],
                tiles[n][5 * T + 3]
            );
        }
    }
}
