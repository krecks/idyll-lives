//! Mesh vertex data (`VData`) and its helpers, and the sphere builder.

use client_base::js;

use crate::math::{Mat4, transform_normal, transform_point};

/// Vertex values: a file's (32-bit), or a builder's (64-bit: a box-projected UV's axis then ties the same way).
#[derive(Debug, Clone, PartialEq)]
pub enum Floats {
    F32(Vec<f32>),
    F64(Vec<f64>),
}

impl Floats {
    pub fn len(&self) -> usize {
        match self {
            Floats::F32(v) => v.len(),
            Floats::F64(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> f64 {
        match self {
            Floats::F32(v) => v[i] as f64,
            Floats::F64(v) => v[i],
        }
    }

    /// Stores `x` (rounded to 32 bits in a 32-bit array, as a `Float32Array` does).
    pub fn set(&mut self, i: usize, x: f64) {
        match self {
            Floats::F32(v) => v[i] = x as f32,
            Floats::F64(v) => v[i] = x,
        }
    }

    pub fn to_vec(&self) -> Vec<f64> {
        (0..self.len()).map(|i| self.get(i)).collect()
    }
}

/// A mesh's vertex arrays: positions, normals, UVs, RGBA colours, tangents (4 each), triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct VData {
    pub positions: Floats,
    pub normals: Option<Floats>,
    pub uvs: Option<Floats>,
    pub colors: Option<Floats>,
    pub tangents: Option<Floats>,
    pub indices: Vec<u32>,
}

/// The arrays of `data`, copied.
pub fn copy_data(data: &VData) -> VData {
    data.clone()
}

/// `data` from plain arrays (a builder's): in 64-bit floats as a builder keeps them, or 32-bit as an updatable mesh's are (`f32`).
fn vdata(positions: &[f64], normals: &[f64], indices: &[usize], f32_: bool) -> VData {
    let make = |a: &[f64]| {
        if f32_ {
            Floats::F32(a.iter().map(|&x| x as f32).collect())
        } else {
            Floats::F64(a.to_vec())
        }
    };
    VData {
        positions: make(positions),
        normals: Some(make(normals)),
        uvs: None,
        colors: None,
        tangents: None,
        indices: indices.iter().map(|&i| i as u32).collect(),
    }
}

fn transform_arrays(data: &mut VData, m: &[f64], unit: bool) {
    let p = &mut data.positions;
    for i in (0..p.len() / 3 * 3).step_by(3) {
        let v = transform_point(m, p.get(i), p.get(i + 1), p.get(i + 2));
        (0..3).for_each(|k| p.set(i + k, v[k]));
    }
    // Directions through `m`'s own 3x3 (not its inverse transpose): normals in 3s, tangents' xyz in 4s.
    for (a, stride) in [(&mut data.normals, 3), (&mut data.tangents, 4)] {
        let Some(a) = a else { continue };
        for i in (0..a.len() / stride * stride).step_by(stride) {
            let mut v = transform_normal(m, a.get(i), a.get(i + 1), a.get(i + 2));
            if unit {
                normalize3(&mut v);
            }
            (0..3).for_each(|k| a.set(i + k, v[k]));
        }
    }
    // A mirror turns the triangles inside out: turn them back.
    if determinant(m) < 0.0 {
        flip_faces(&mut data.indices);
    }
}

/// Transforms vertex arrays: positions through `m`, normals and tangents
/// through its rotation and scale (not normalised), and the triangles turned round when `m` mirrors.
pub fn transform_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData {
    transform_arrays(data, m, false);
    data
}

/// Turns every triangle round.
pub fn flip_faces<T>(indices: &mut [T]) {
    for tri in indices.as_chunks_mut::<3>().0 {
        tri.swap(1, 2);
    }
}

/// Vertex normals: each vertex's faces' unit normals, averaged.
pub fn compute_normals(positions: &[f64], indices: &[u32], normals: &mut Vec<f64>) {
    let n = positions.len();
    if normals.len() < n {
        normals.resize(n, 0.0);
    }
    normals[..n].fill(0.0);
    let at = |v: usize| [positions[v * 3], positions[v * 3 + 1], positions[v * 3 + 2]];
    for tri in indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|v| v as usize);
        let (p1, p2, p3) = (at(a), at(b), at(c));
        let e1 = [p1[0] - p2[0], p1[1] - p2[1], p1[2] - p2[2]];
        let e2 = [p3[0] - p2[0], p3[1] - p2[1], p3[2] - p2[2]];
        let mut face = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        normalize3(&mut face);
        for v in [a, b, c] {
            (0..3).for_each(|k| normals[v * 3 + k] += face[k]);
        }
    }
    for v in normals[..n].as_chunks_mut::<3>().0 {
        normalize3(v);
    }
}

// ---- the shapes -----------------------------------------------

/// JavaScript's `x || d`.
fn or(x: f64, d: f64) -> f64 {
    if x == 0.0 || x.is_nan() { d } else { x }
}

/// A latitude/longitude ellipsoid of the diameters along x, y, z and `segments`.
pub fn sphere_data(diameter_x: f64, diameter_y: f64, diameter_z: f64, segments: f64) -> VData {
    let r = [
        or(diameter_x, 1.0) / 2.0,
        or(diameter_y, 1.0) / 2.0,
        or(diameter_z, 1.0) / 2.0,
    ];
    let segments = js::to_int32(or(segments, 32.0)).max(0) as usize;
    let z = segments + 2;
    let (rows, columns) = (segments + 3, 2 * z + 1);
    let mut positions = Vec::with_capacity(rows * columns * 3);
    let mut normals = Vec::with_capacity(rows * columns * 3);
    for k in 0..rows {
        let polar = std::f64::consts::PI * k as f64 / z as f64;
        for c in 0..columns {
            let azimuth = 2.0 * std::f64::consts::PI * c as f64 / (2 * z) as f64;
            let u = [
                polar.sin() * azimuth.cos(),
                polar.cos(),
                -polar.sin() * azimuth.sin(),
            ];
            positions.extend([u[0] * r[0], u[1] * r[1], u[2] * r[2]]);
            let mut n = [u[0] / r[0], u[1] / r[1], u[2] / r[2]];
            normalize3(&mut n);
            normals.extend(n);
        }
    }
    let mut indices = Vec::with_capacity(2 * 2 * z * (rows - 1) * 3);
    for k in 1..rows {
        for c in 0..2 * z {
            let (a, b) = ((k - 1) * columns + c, k * columns + c);
            indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
    vdata(&positions, &normals, &indices, false)
}

/// Adds a triangle wound the way front faces are (the game's, which `computeNormals` derives):
/// (a - b) x (c - b) points along the vertex normal.
pub(crate) fn push_tri(
    pos: &[f64],
    nor: &[f64],
    out: &mut Vec<usize>,
    a: usize,
    b: usize,
    c: usize,
) {
    let ax = pos[a * 3] - pos[b * 3];
    let ay = pos[a * 3 + 1] - pos[b * 3 + 1];
    let az = pos[a * 3 + 2] - pos[b * 3 + 2];
    let cx = pos[c * 3] - pos[b * 3];
    let cy = pos[c * 3 + 1] - pos[b * 3 + 1];
    let cz = pos[c * 3 + 2] - pos[b * 3 + 2];
    let fx = ay * cz - az * cy;
    let fy = az * cx - ax * cz;
    let fz = ax * cy - ay * cx;
    let nx = nor[a * 3] + nor[b * 3] + nor[c * 3];
    let ny = nor[a * 3 + 1] + nor[b * 3 + 1] + nor[c * 3 + 1];
    let nz = nor[a * 3 + 2] + nor[b * 3 + 2] + nor[c * 3 + 2];
    if fx * nx + fy * ny + fz * nz >= 0.0 {
        out.extend([a, b, c]);
    } else {
        out.extend([a, c, b]);
    }
}

/// Whether `data` has a UV for each of its `count` vertices, not one throughout (a plain part's, joined with textured ones).
pub(crate) fn has_uvs(data: &VData, count: usize) -> bool {
    let Some(uvs) = &data.uvs else { return false };
    if uvs.len() < count * 2 {
        return false;
    }
    (2..count * 2).any(|i| uvs.get(i) != uvs.get(i % 2))
}

/// Normalises `v` in place (a zero or unit vector as it is).
pub(crate) fn normalize3(v: &mut [f64]) -> &mut [f64] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len != 0.0 && len != 1.0 {
        let k = 1.0 / len;
        v[..3].iter_mut().for_each(|x| *x *= k);
    }
    v
}

/// The matrix's determinant.
pub fn determinant(m: &[f64]) -> f64 {
    // Laplace expansion by the 2x2 minors of rows 0-1 and rows 2-3.
    let minor = |r: usize, a: usize, b: usize| {
        m[r * 4 + a] * m[(r + 1) * 4 + b] - m[r * 4 + b] * m[(r + 1) * 4 + a]
    };
    minor(0, 0, 1) * minor(2, 2, 3) - minor(0, 0, 2) * minor(2, 1, 3)
        + minor(0, 0, 3) * minor(2, 1, 2)
        + minor(0, 1, 2) * minor(2, 0, 3)
        - minor(0, 1, 3) * minor(2, 0, 2)
        + minor(0, 2, 3) * minor(2, 0, 1)
}

/// `m` transposed, in place.
pub(crate) fn transpose(m: &mut Mat4) -> &mut Mat4 {
    for i in 0..4 {
        for j in (i + 1)..4 {
            m.swap(i * 4 + j, j * 4 + i);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_flip_normalise_measure_and_transform() {
        let mut ix: Vec<u32> = (0..7).collect();
        flip_faces(&mut ix);
        assert_eq!(ix, [0, 2, 1, 3, 5, 4, 6]);
        let mut v = [3.0, 0.0, 4.0];
        normalize3(&mut v);
        assert_eq!(v, [0.6000000000000001, 0.0, 0.8]);
        let mirror = [
            2.0, 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., 0., 1., 2., 3., 1.,
        ];
        assert_eq!(determinant(&mirror), -2.0);
        assert_eq!(
            determinant(&[
                2.0, 1., 0., 3., 0., 1., 4., 1., 1., 0., 2., 0., 3., 1., 1., 5.
            ]),
            14.0
        );
        let mut d = vdata(
            &[0.5, -0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5],
            &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            &[0, 1, 2],
            false,
        );
        transform_data(&mut d, &mirror);
        assert_eq!(d.positions.to_vec()[..3], [2.0, 1.5, 3.0]);
        assert_eq!(d.normals.unwrap().to_vec()[..3], [2.0, 0.0, 0.0]);
        assert_eq!(d.indices, [0, 2, 1]);
    }
}
