//! The overlays' geometry (`wgsl/unlit.wgsl`): triangles in the static vertex, their colour sRGB with its alpha,
//! the slot their shape and bits. Written on the CPU (a few thousand vertices at most) into three lists drawn in
//! order: `marker`, `veil`, `over`.

use crate::gpu::meshes::Vertex;

/// The shapes (`SHAPE_*` in `unlit.wgsl`).
pub mod shape {
    pub const PLAIN: u16 = 0;
    pub const GRID: u16 = 1;
    pub const RING: u16 = 2;
    pub const SPARKLE: u16 = 3;
    pub const PUFF: u16 = 4;
    pub const GLOW: u16 = 5;
    /// Added on top (alpha 0 out).
    pub const ADD: u16 = 1 << 8;
    /// Clear of the haze.
    pub const NO_FOG: u16 = 1 << 9;
    /// The colour times 4 (past 1).
    pub const HOT: u16 = 1 << 10;
    /// Beats between 0.82 and 1 of its strength by the wind's clock (the chosen lot's light, `overview.ts`'s `beat`).
    pub const BEAT: u16 = 1 << 11;
}

/// One list of triangles.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// An sRGB colour (0..1) and its alpha as a vertex colour.
pub fn rgba(c: [f64; 3], a: f64) -> [u8; 4] {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [q(c[0]), q(c[1]), q(c[2]), q(a)]
}

/// `#rrggbb` as sRGB 0..1.
pub fn hex(h: &str) -> [f64; 3] {
    let v = u32::from_str_radix(h.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    [16, 8, 0].map(|s| f64::from((v >> s) & 255) / 255.0)
}

/// A linear colour as the vertex's sRGB (decoded by pow 2.2 in the shader); over 1 it needs `shape::HOT`.
pub fn from_linear(c: [f64; 3], hot: bool) -> [f64; 3] {
    let k = if hot { 0.25 } else { 1.0 };
    c.map(|v| (v * k).max(0.0).powf(1.0 / 2.2))
}

impl Mesh {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// A vertex; its index.
    pub fn vertex(&mut self, p: [f64; 3], colour: [u8; 4], uv: [f64; 2], slot: u16) -> u32 {
        self.vertices.push(Vertex {
            position: p.map(|x| x as f32),
            normal: [0, 32767, 0],
            slot,
            colour,
            uv: uv.map(|x| x as f32),
        });
        self.vertices.len() as u32 - 1
    }

    /// A quad of four corners (in order round it), its uvs the unit square's.
    pub fn quad(&mut self, c: [[f64; 3]; 4], colour: [u8; 4], slot: u16) {
        const UV: [[f64; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        self.quad_uv(c, UV, colour, slot);
    }

    pub fn quad_uv(&mut self, c: [[f64; 3]; 4], uv: [[f64; 2]; 4], colour: [u8; 4], slot: u16) {
        let i: Vec<u32> = (0..4)
            .map(|k| self.vertex(c[k], colour, uv[k], slot))
            .collect();
        self.indices
            .extend_from_slice(&[i[0], i[1], i[2], i[0], i[2], i[3]]);
    }

    /// A flat square over the ground: `x0..x1`, `z0..z1` at height `y`, the uv `uv` wide and deep.
    pub fn ground(
        &mut self,
        [x0, z0, x1, z1]: [f64; 4],
        y: f64,
        uv: [f64; 2],
        colour: [u8; 4],
        slot: u16,
    ) {
        self.quad_uv(
            [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
            [[0.0, 0.0], [uv[0], 0.0], [uv[0], uv[1]], [0.0, uv[1]]],
            colour,
            slot,
        );
    }

    /// The unit box (−0.5..0.5) through `m` (column-major), every face (a film seen through).
    pub fn boxed(&mut self, m: &[f64; 16], colour: [u8; 4], slot: u16) {
        let at = |x: f64, y: f64, z: f64| {
            [0, 1, 2].map(|r| m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r])
        };
        let h = 0.5;
        let c: [[f64; 3]; 8] = std::array::from_fn(|i| {
            at(
                if i & 1 != 0 { h } else { -h },
                if i & 2 != 0 { h } else { -h },
                if i & 4 != 0 { h } else { -h },
            )
        });
        for f in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            self.quad(f.map(|k| c[k]), colour, slot);
        }
    }

    /// An axis box from its middle and size.
    pub fn slab(&mut self, mid: [f64; 3], size: [f64; 3], colour: [u8; 4], slot: u16) {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (size[0], size[1], size[2], 1.0);
        (m[12], m[13], m[14]) = (mid[0], mid[1], mid[2]);
        self.boxed(&m, colour, slot);
    }

    /// Triangles of `positions` and `indices` through `m` (column-major), each vertex its colour.
    pub fn triangles(
        &mut self,
        positions: &[[f64; 3]],
        indices: &[u32],
        m: &[f64; 16],
        colour: impl Fn(usize) -> [u8; 4],
        slot: u16,
    ) {
        let base = self.vertices.len() as u32;
        for (i, p) in positions.iter().enumerate() {
            let w = [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
            self.vertex(w, colour(i), [0.0, 0.0], slot);
        }
        self.indices.extend(indices.iter().map(|i| base + i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_six_faces_round_its_middle() {
        let mut m = Mesh::default();
        m.slab([1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [255; 4], 0);
        assert_eq!((m.vertices.len(), m.indices.len()), (24, 36));
        let lo = m.vertices.iter().fold([f32::MAX; 3], |a, v| {
            std::array::from_fn(|k| a[k].min(v.position[k]))
        });
        let hi = m.vertices.iter().fold([f32::MIN; 3], |a, v| {
            std::array::from_fn(|k| a[k].max(v.position[k]))
        });
        assert_eq!((lo, hi), ([0.0, 0.0, 0.0], [2.0, 4.0, 6.0]));
        assert_eq!(hex("#4FA7E8"), [79.0 / 255.0, 167.0 / 255.0, 232.0 / 255.0]);
    }
}
