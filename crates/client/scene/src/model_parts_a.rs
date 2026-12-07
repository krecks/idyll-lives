//! Primitive part builders: a port of web/src/render/shared/modelParts.ts:1-625 (W0-072).
//! Holds code ported from Babylon.js 9.30 (Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and
//! notice are in crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt).

use client_base::js;
use client_base::noise::clamp;

use crate::math::{
    Mat4, multiply, rotation_y, rotation_z, transform_normal, transform_point, translation,
};
use crate::model_entry::hash3;

/// Vertex values: a file's (32-bit), or a builder's (64-bit, as the original builders keep theirs: a box-projected UV's axis then ties the same way).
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

/// A mesh's vertex arrays (as the original `VertexData`): positions, normals, UVs, RGBA colours, tangents (4 each), triangles.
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

/// Rounds a matrix to 32 bits (the TS keeps these in `Float32Array`s).
fn round32(m: &mut [f64]) {
    for x in m.iter_mut() {
        *x = js::fround(*x);
    }
}

fn transform_arrays(data: &mut VData, m: &[f64], unit: bool) {
    let p = &mut data.positions;
    let mut i = 0;
    while i < p.len() {
        let v = transform_point(m, p.get(i), p.get(i + 1), p.get(i + 2));
        p.set(i, v[0]);
        p.set(i + 1, v[1]);
        p.set(i + 2, v[2]);
        i += 3;
    }
    for (values, stride) in [(&mut data.normals, 3), (&mut data.tangents, 4)] {
        let Some(values) = values else { continue };
        let mut i = 0;
        while i < values.len() {
            let mut v = transform_normal(m, values.get(i), values.get(i + 1), values.get(i + 2));
            if unit {
                normalize3(&mut v);
            }
            values.set(i, v[0]);
            values.set(i + 1, v[1]);
            values.set(i + 2, v[2]);
            i += stride;
        }
    }
    if determinant(m) < 0.0 {
        flip_faces(data.indices.as_mut_slice());
    }
}

/// Transforms vertex arrays (`VertexData.transform`): positions through `m`, normals and tangents
/// through its rotation and scale (not normalised), and the triangles turned round when `m` mirrors.
pub fn transform_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData {
    transform_arrays(data, m, false);
    data
}

/// Bakes a transform into the vertices (`Mesh.bakeTransformIntoVertices`): as `transformData`, the normals (and tangents) normalised.
pub fn bake_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData {
    transform_arrays(data, m, true);
    data
}

/// Turns every triangle round (`VertexData._FlipFaces`).
pub fn flip_faces<T>(indices: &mut [T]) {
    let mut i = 0;
    while i + 2 < indices.len() {
        indices.swap(i + 1, i + 2);
        i += 3;
    }
}

/// One mesh of several (`Mesh.MergeMeshes`): their vertices one after the other. An attribute some lack is filled with zeros.
pub fn merge_data(list: &[VData]) -> VData {
    if list.len() == 1 {
        return list[0].clone();
    }
    let count: usize = list.iter().map(|d| d.positions.len() / 3).sum();
    let join = |get: fn(&VData) -> &Option<Floats>, size: usize| -> Option<Floats> {
        if !list.iter().any(|d| get(d).is_some()) {
            return None;
        }
        let mut out = vec![0f32; count * size];
        let mut at = 0;
        for d in list {
            if let Some(values) = get(d) {
                for i in 0..values.len() {
                    if at + i < out.len() {
                        out[at + i] = values.get(i) as f32;
                    }
                }
            }
            at += (d.positions.len() / 3) * size;
        }
        Some(Floats::F32(out))
    };
    let mut positions = vec![0f32; count * 3];
    let mut indices = Vec::new();
    let mut base = 0usize;
    for d in list {
        for i in 0..d.positions.len() {
            positions[base * 3 + i] = d.positions.get(i) as f32;
        }
        indices.extend(d.indices.iter().map(|&i| i + base as u32));
        base += d.positions.len() / 3;
    }
    VData {
        positions: Floats::F32(positions),
        normals: join(|d| &d.normals, 3),
        uvs: join(|d| &d.uvs, 2),
        colors: join(|d| &d.colors, 4),
        tangents: join(|d| &d.tangents, 4),
        indices,
    }
}

/// Vertex normals (`VertexData.ComputeNormals`, no options): each vertex's faces' normals, averaged.
pub fn compute_normals(positions: &[f64], indices: &[u32], normals: &mut Vec<f64>) {
    if normals.len() < positions.len() {
        normals.resize(positions.len(), 0.0);
    }
    for i in 0..positions.len() {
        normals[i] = 0.0;
    }
    let faces = indices.len() / 3;
    for f in 0..faces {
        let v1 = indices[f * 3] as usize * 3;
        let v2 = indices[f * 3 + 1] as usize * 3;
        let v3 = indices[f * 3 + 2] as usize * 3;
        let ax = positions[v1] - positions[v2];
        let ay = positions[v1 + 1] - positions[v2 + 1];
        let az = positions[v1 + 2] - positions[v2 + 2];
        let bx = positions[v3] - positions[v2];
        let by = positions[v3 + 1] - positions[v2 + 1];
        let bz = positions[v3 + 2] - positions[v2 + 2];
        let mut nx = ay * bz - az * by;
        let mut ny = az * bx - ax * bz;
        let mut nz = ax * by - ay * bx;
        let mut length = (nx * nx + ny * ny + nz * nz).sqrt();
        length = if length == 0.0 { 1.0 } else { length };
        nx /= length;
        ny /= length;
        nz /= length;
        for v in [v1, v2, v3] {
            normals[v] += nx;
            normals[v + 1] += ny;
            normals[v + 2] += nz;
        }
    }
    let mut i = 0;
    while i + 2 < normals.len() {
        let mut length = (normals[i] * normals[i]
            + normals[i + 1] * normals[i + 1]
            + normals[i + 2] * normals[i + 2])
            .sqrt();
        length = if length == 0.0 { 1.0 } else { length };
        normals[i] /= length;
        normals[i + 1] /= length;
        normals[i + 2] /= length;
        i += 3;
    }
}

// ---- the shapes (the ported builders) -----------------------------------------------

/// JavaScript's `x || d`.
fn or(x: f64, d: f64) -> f64 {
    if x == 0.0 || x.is_nan() { d } else { x }
}

/// `CreateCylinderVertexData` for `height`, `diameterTop`, `diameterBottom`, `tessellation` (one ring, both caps).
pub fn cylinder_data(
    height: f64,
    diameter_top: f64,
    diameter_bottom: f64,
    tessellation: f64,
) -> VData {
    let height = or(height, 2.0);
    let mut top = if diameter_top == 0.0 {
        0.0
    } else {
        or(diameter_top, 1.0)
    };
    let mut bottom = if diameter_bottom == 0.0 {
        0.0
    } else {
        or(diameter_bottom, 1.0)
    };
    top = or(top, 0.00001);
    bottom = or(bottom, 0.00001);
    let tessellation = js::to_int32(or(tessellation, 24.0)) as i64;
    let tess = tessellation as f64;
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    let angle_step = (std::f64::consts::PI * 2.0) / tess;
    let tan = (bottom - top) / 2.0 / height;
    let mut n = [0.0f64; 3];
    for i in 0..=1 {
        let h = i as f64;
        let radius = (h * (top - bottom) + bottom) / 2.0;
        for j in 0..=tessellation {
            let angle = j as f64 * angle_step;
            let x = libm::cos(-angle) * radius;
            let y = -height / 2.0 + h * height;
            let z = libm::sin(-angle) * radius;
            n[0] = x;
            n[2] = z;
            n[1] = (x * x + z * z).sqrt() * tan;
            normalize3(&mut n);
            positions.extend_from_slice(&[x, y, z]);
            normals.extend_from_slice(&n);
        }
    }
    for j in 0..tessellation {
        let i0 = j;
        let i1 = tessellation + 1 + j;
        let i2 = j + 1;
        let i3 = tessellation + 1 + (j + 1);
        indices.extend([i0, i1, i2, i3, i2, i1].map(|v| v as usize));
    }
    let mut cap = |is_top: bool| {
        let radius = if is_top { top / 2.0 } else { bottom / 2.0 };
        if radius == 0.0 {
            return;
        }
        let base = positions.len() / 3;
        let offset = if is_top { height / 2.0 } else { -height / 2.0 };
        let ny = if is_top { 1.0 } else { -1.0 };
        positions.extend_from_slice(&[0.0, offset, 0.0]);
        normals.extend_from_slice(&[0.0, ny, 0.0]);
        for i in 0..=tessellation {
            let angle = (std::f64::consts::PI * 2.0 * i as f64) / tess;
            positions.extend_from_slice(&[
                libm::cos(-angle) * radius,
                offset,
                libm::sin(-angle) * radius,
            ]);
            normals.extend_from_slice(&[0.0, ny, 0.0]);
        }
        for i in 0..tessellation as usize {
            if is_top {
                indices.extend([base, base + (i + 2), base + (i + 1)]);
            } else {
                indices.extend([base, base + (i + 1), base + (i + 2)]);
            }
        }
    };
    cap(false);
    cap(true);
    vdata(&positions, &normals, &indices, false)
}

/// `CreateSphereVertexData` for `diameterX`, `diameterY`, `diameterZ` and `segments` (whole, no slice).
pub fn sphere_data(diameter_x: f64, diameter_y: f64, diameter_z: f64, segments: f64) -> VData {
    let segments = js::to_int32(or(segments, 32.0)) as i64;
    let rx = or(diameter_x, 1.0) / 2.0;
    let ry = or(diameter_y, 1.0) / 2.0;
    let rz = or(diameter_z, 1.0) / 2.0;
    let z_steps = 2 + segments;
    let y_steps = 2 * z_steps;
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    let mut mz = [0.0f64; 16];
    let mut my = [0.0f64; 16];
    for zi in 0..=z_steps {
        let angle_z = (zi as f64 / z_steps as f64) * std::f64::consts::PI;
        for yi in 0..=y_steps {
            let angle_y = (yi as f64 / y_steps as f64) * std::f64::consts::PI * 2.0;
            rotation_z(-angle_z, &mut mz);
            round32(&mut mz);
            rotation_y(angle_y, &mut my);
            round32(&mut my);
            let a = transform_point(&mz, 0.0, 1.0, 0.0);
            let c = transform_point(&my, a[0], a[1], a[2]);
            positions.extend_from_slice(&[c[0] * rx, c[1] * ry, c[2] * rz]);
            let mut n = [c[0] / rx, c[1] / ry, c[2] / rz];
            normalize3(&mut n);
            normals.extend_from_slice(&n);
        }
        if zi > 0 {
            let count = (positions.len() / 3) as i64;
            let mut first = count - 2 * (y_steps + 1);
            while first + y_steps + 2 < count {
                indices.extend(
                    [
                        first,
                        first + 1,
                        first + y_steps + 1,
                        first + y_steps + 1,
                        first + 1,
                        first + y_steps + 2,
                    ]
                    .map(|v| v as usize),
                );
                first += 1;
            }
        }
    }
    vdata(&positions, &normals, &indices, false)
}

/// `CreateTorusVertexData` for `diameter`, `thickness` and `tessellation`.
pub fn torus_data(diameter: f64, thickness: f64, tessellation: f64) -> VData {
    let diameter = or(diameter, 1.0);
    let thickness = or(thickness, 0.5);
    let tessellation = js::to_int32(or(tessellation, 16.0)) as i64;
    let tess = tessellation as f64;
    let stride = tessellation + 1;
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    let mut t = [0.0f64; 16];
    let mut r = [0.0f64; 16];
    let mut m = [0.0f64; 16];
    for i in 0..=tessellation {
        let outer = (i as f64 * std::f64::consts::PI * 2.0) / tess - std::f64::consts::PI / 2.0;
        translation(diameter / 2.0, 0.0, 0.0, &mut t);
        round32(&mut t);
        rotation_y(outer, &mut r);
        round32(&mut r);
        multiply(&t, &r, &mut m);
        round32(&mut m);
        for j in 0..=tessellation {
            let inner = (j as f64 * std::f64::consts::PI * 2.0) / tess + std::f64::consts::PI;
            let dx = libm::cos(inner);
            let dy = libm::sin(inner);
            let p = transform_point(&m, dx * (thickness / 2.0), dy * (thickness / 2.0), 0.0);
            let n = transform_normal(&m, dx, dy, 0.0);
            positions.extend_from_slice(&p);
            normals.extend_from_slice(&n);
            let ni = (i + 1) % stride;
            let nj = (j + 1) % stride;
            indices.extend(
                [
                    i * stride + j,
                    i * stride + nj,
                    ni * stride + j,
                    i * stride + nj,
                    ni * stride + nj,
                    ni * stride + j,
                ]
                .map(|v| v as usize),
            );
        }
    }
    vdata(&positions, &normals, &indices, false)
}

/// One ring of a capsule: pushes its vertices and the row of their indices.
#[allow(clippy::too_many_arguments)]
fn capsule_ring(
    positions: &mut Vec<f64>,
    normals: &mut Vec<f64>,
    rows: &mut Vec<Vec<usize>>,
    index: &mut usize,
    radial: i64,
    radius_at: f64,
    y: f64,
    normal: impl Fn(f64, f64) -> [f64; 3],
) {
    let mut row = Vec::new();
    for x in 0..=radial {
        let theta = (x as f64 / radial as f64) * 2.0 * std::f64::consts::PI;
        let s = libm::sin(theta);
        let c = libm::cos(theta);
        positions.extend_from_slice(&[radius_at * s, y, radius_at * c]);
        normals.extend_from_slice(&normal(s, c));
        row.push(*index);
        *index += 1;
    }
    rows.push(row);
}

/// `CreateCapsuleVertexData` for `height`, `radius`, `tessellation` and `capSubdivisions` (two subdivisions, upright).
pub fn capsule_data(height: f64, radius: f64, tessellation: f64, cap_subdivisions: f64) -> VData {
    let height_segments: i64 = 2;
    let radial = js::to_int32(or(tessellation, 16.0).max(3.0)) as i64;
    let height = or(height, 1.0).max(0.0);
    let radius = or(radius, 0.25).max(0.0);
    let cap_detail = js::to_int32(or(cap_subdivisions, 6.0).max(1.0)) as i64;
    let (r_top, r_bottom) = (radius, radius);
    let half_height = (height - (r_top + r_bottom)) * 0.5;
    let alpha = libm::acos((r_bottom - r_top) / height);
    let cos_alpha = libm::cos(alpha);
    let sin_alpha = libm::sin(alpha);
    let pi2 = std::f64::consts::PI * 0.5;
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut index = 0usize;
    for y in 0..=cap_detail {
        let a = pi2 - alpha * (y as f64 / cap_detail as f64);
        let cos_a = libm::cos(a);
        let sin_a = libm::sin(a);
        capsule_ring(
            &mut positions,
            &mut normals,
            &mut rows,
            &mut index,
            radial,
            cos_a * r_top,
            half_height + sin_a * r_top,
            |s, c| [cos_a * s, sin_a, cos_a * c],
        );
    }
    let cone_height = height - r_top - r_bottom + cos_alpha * r_top - cos_alpha * r_bottom;
    let slope = (sin_alpha * (r_bottom - r_top)) / cone_height;
    for y in 1..=height_segments {
        let r = sin_alpha * ((y as f64 * (r_bottom - r_top)) / height_segments as f64 + r_top);
        capsule_ring(
            &mut positions,
            &mut normals,
            &mut rows,
            &mut index,
            radial,
            r,
            half_height + cos_alpha * r_top - (y as f64 * cone_height) / height_segments as f64,
            |s, c| {
                let mut n = [s, slope, c];
                normalize3(&mut n);
                n
            },
        );
    }
    for y in 1..=cap_detail {
        let a = pi2 - alpha - (std::f64::consts::PI - alpha) * (y as f64 / cap_detail as f64);
        let cos_a = libm::cos(a);
        let sin_a = libm::sin(a);
        capsule_ring(
            &mut positions,
            &mut normals,
            &mut rows,
            &mut index,
            radial,
            cos_a * r_bottom,
            -half_height + sin_a * r_bottom,
            |s, c| [cos_a * s, sin_a, cos_a * c],
        );
    }
    let mut indices: Vec<usize> = Vec::new();
    for x in 0..radial as usize {
        for y in 0..(cap_detail + height_segments + cap_detail) as usize {
            let i1 = rows[y][x];
            let i2 = rows[y + 1][x];
            let i3 = rows[y + 1][x + 1];
            let i4 = rows[y][x + 1];
            indices.extend([i1, i2, i4, i2, i3, i4]);
        }
    }
    indices.reverse();
    vdata(&positions, &normals, &indices, false)
}

/// `CreateIcoSphereVertexData` for `radius` and `subdivisions`, smooth (`flat: false`).
pub fn ico_sphere_data(radius: f64, subdivisions: f64) -> VData {
    let radius = or(radius, 1.0);
    let subdivisions = js::to_int32(or(subdivisions, 4.0)) as i64;
    let sub = subdivisions as f64;
    let t = (1.0 + 5.0f64.sqrt()) / 2.0;
    let ico: [f64; 36] = [
        -1.0, t, -0.0, 1.0, t, 0.0, -1.0, -t, 0.0, 1.0, -t, 0.0, 0.0, -1.0, -t, 0.0, 1.0, -t, 0.0,
        -1.0, t, 0.0, 1.0, t, t, 0.0, 1.0, t, 0.0, -1.0, -t, 0.0, 1.0, -t, 0.0, -1.0,
    ];
    let faces: [usize; 60] = [
        0, 11, 5, 0, 5, 1, 0, 1, 7, 0, 7, 10, 12, 22, 23, 1, 5, 20, 5, 11, 4, 23, 22, 13, 22, 18,
        6, 7, 1, 8, 14, 21, 4, 14, 4, 2, 16, 13, 6, 15, 6, 19, 3, 8, 9, 4, 21, 5, 13, 17, 23, 6,
        13, 22, 19, 6, 18, 9, 8, 1,
    ];
    let unalias: [usize; 24] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 2, 3, 3, 3, 4, 7, 8, 9, 9, 10, 11,
    ];
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    let mut current = 0usize;
    let mut corner = [[0.0f64; 3]; 3];
    let lerp = |a: &[f64; 3], b: &[f64; 3], k: f64| -> [f64; 3] {
        [
            a[0] + (b[0] - a[0]) * k,
            a[1] + (b[1] - a[1]) * k,
            a[2] + (b[2] - a[2]) * k,
        ]
    };
    for face in 0..20 {
        for v in 0..3 {
            let id = unalias[faces[3 * face + v]];
            corner[v] = [ico[3 * id], ico[3 * id + 1], ico[3 * id + 2]];
            normalize3(&mut corner[v]);
        }
        let mut vertex = |i1: i64, i2: i64| {
            let x0 = lerp(&corner[0], &corner[2], i2 as f64 / sub);
            let x1 = lerp(&corner[1], &corner[2], i2 as f64 / sub);
            // (The corner itself, normalised again in place, as the original builder does.)
            let p: [f64; 3] = if subdivisions == i2 {
                normalize3(&mut corner[2]);
                corner[2]
            } else {
                let mut p = lerp(&x0, &x1, i1 as f64 / (sub - i2 as f64));
                normalize3(&mut p);
                p
            };
            let mut n = [p[0] / radius, p[1] / radius, p[2] / radius];
            normalize3(&mut n);
            positions.extend_from_slice(&[p[0] * radius, p[1] * radius, p[2] * radius]);
            normals.extend_from_slice(&n);
            indices.push(current);
            current += 1;
        };
        for i2 in 0..subdivisions {
            let mut i1 = 0;
            while i1 + i2 < subdivisions {
                vertex(i1, i2);
                vertex(i1 + 1, i2);
                vertex(i1, i2 + 1);
                if i1 + i2 + 1 < subdivisions {
                    vertex(i1 + 1, i2);
                    vertex(i1 + 1, i2 + 1);
                    vertex(i1, i2 + 1);
                }
                i1 += 1;
            }
        }
    }
    vdata(&positions, &normals, &indices, false)
}

/// Box with rounded edges and corners (radius `r`), centred on the origin. Each face is a grid
/// whose outer rows are bent around the edge, so normals are smooth across the bevel.
pub fn rounded_box_data(sx: f64, sy: f64, sz: f64, r: f64) -> VData {
    let half = [sx / 2.0, sy / 2.0, sz / 2.0];
    let mut radius = r;
    for h in half {
        radius = radius.min(h * 0.98);
    }
    let radius = radius.max(0.0);
    let steps: usize = if radius > 0.0 { 3 } else { 0 };
    // Grid coordinates along one axis: the bevel band is subdivided, the flat middle is one span.
    let axis = |h: f64| -> Vec<f64> {
        if steps == 0 {
            return vec![-h, h];
        }
        let inner = h - radius;
        let mut out = Vec::new();
        for i in 0..=steps {
            out.push(-h + (radius * i as f64) / steps as f64);
        }
        for i in 0..=steps {
            out.push(inner + (radius * i as f64) / steps as f64);
        }
        out
    };
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    let lim = half.map(|h| h - radius);
    // Faces: [normal axis, sign, u axis, v axis]
    let faces: [(usize, f64, usize, usize); 6] = [
        (0, 1.0, 2, 1),
        (0, -1.0, 2, 1),
        (1, 1.0, 0, 2),
        (1, -1.0, 0, 2),
        (2, 1.0, 0, 1),
        (2, -1.0, 0, 1),
    ];
    for (n, sign, ua, va) in faces {
        let us = axis(half[ua]);
        let vs = axis(half[va]);
        let base = positions.len() / 3;
        for &v in &vs {
            for &u in &us {
                let mut p = [0.0f64; 3];
                p[n] = sign * half[n];
                p[ua] = u;
                p[va] = v;
                let inner = [
                    clamp(p[0], -lim[0], lim[0]),
                    clamp(p[1], -lim[1], lim[1]),
                    clamp(p[2], -lim[2], lim[2]),
                ];
                let d = [p[0] - inner[0], p[1] - inner[1], p[2] - inner[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if radius > 0.0 && len > 1e-6 {
                    let k = 1.0 / len;
                    let (dx, dy, dz) = (d[0] * k, d[1] * k, d[2] * k);
                    positions.extend_from_slice(&[
                        inner[0] + dx * radius,
                        inner[1] + dy * radius,
                        inner[2] + dz * radius,
                    ]);
                    normals.extend_from_slice(&[dx, dy, dz]);
                } else {
                    let mut nn = [0.0f64; 3];
                    nn[n] = sign;
                    positions.extend_from_slice(&p);
                    normals.extend_from_slice(&nn);
                }
            }
        }
        let w = us.len();
        for j in 0..vs.len() - 1 {
            for i in 0..w - 1 {
                let a = base + j * w + i;
                let b = a + 1;
                let c = a + w;
                let e = c + 1;
                push_tri(&positions, &normals, &mut indices, a, b, c);
                push_tri(&positions, &normals, &mut indices, b, e, c);
            }
        }
    }
    vdata(&positions, &normals, &indices, true)
}

/// A lathe ring vertex: radius, height and its 2D normal.
struct RingVertex {
    r: f64,
    y: f64,
    nr: f64,
    ny: f64,
}

/// Surface of revolution from a profile (see `ExtraShapes.profile`), centred on the origin.
pub fn lathe_data(profile: &[[f64; 2]], segments: f64) -> VData {
    // Per profile point: one vertex ring (smooth) or two (hard edge), each with its 2D normal.
    let mut rings: Vec<Vec<RingVertex>> = Vec::new();
    let seg_normal = |a: [f64; 2], b: [f64; 2]| -> [f64; 2] {
        let dr = b[0] - a[0];
        let dy = b[1] - a[1];
        let l = or(libm::hypot(dr, dy), 1.0);
        [dy / l, -dr / l]
    };
    for i in 0..profile.len() {
        let [r, y] = profile[i];
        let prev = if i > 0 {
            Some(seg_normal(profile[i - 1], profile[i]))
        } else {
            None
        };
        let next = if i < profile.len() - 1 {
            Some(seg_normal(profile[i], profile[i + 1]))
        } else {
            None
        };
        let smooth = match (prev, next) {
            (Some(p), Some(n)) => {
                p[0] * n[0] + p[1] * n[1] > libm::cos((40.0 * std::f64::consts::PI) / 180.0)
            }
            _ => false,
        };
        if smooth {
            let (p, n) = (prev.unwrap(), next.unwrap());
            let nr = p[0] + n[0];
            let ny = p[1] + n[1];
            let l = or(libm::hypot(nr, ny), 1.0);
            rings.push(vec![RingVertex {
                r,
                y,
                nr: nr / l,
                ny: ny / l,
            }]);
        } else {
            let a = prev.or(next).unwrap();
            let b = next.or(prev).unwrap();
            rings.push(vec![
                RingVertex {
                    r,
                    y,
                    nr: a[0],
                    ny: a[1],
                },
                RingVertex {
                    r,
                    y,
                    nr: b[0],
                    ny: b[1],
                },
            ]);
        }
    }
    let mut positions: Vec<f64> = Vec::new();
    let mut normals: Vec<f64> = Vec::new();
    let mut indices: Vec<usize> = Vec::new();
    // Vertex rows: the incoming vertex of point i ends segment i-1, the outgoing one starts segment i.
    let mut row_start: Vec<(usize, usize)> = Vec::new();
    let seg_count = segments;
    for ring in &rings {
        let mut starts: Vec<usize> = Vec::new();
        for v in ring {
            starts.push(positions.len() / 3);
            let mut k = 0.0;
            while k <= seg_count {
                let a = (k / segments) * std::f64::consts::PI * 2.0;
                let c = libm::cos(a);
                let s = libm::sin(a);
                positions.extend_from_slice(&[v.r * c, v.y, v.r * s]);
                normals.extend_from_slice(&[v.nr * c, v.ny, v.nr * s]);
                k += 1.0;
            }
        }
        row_start.push((starts[0], starts[starts.len() - 1]));
    }
    let seg = segments as usize;
    for i in 0..rings.len().saturating_sub(1) {
        let a0 = row_start[i].1;
        let b0 = row_start[i + 1].0;
        for k in 0..seg {
            push_tri(
                &positions,
                &normals,
                &mut indices,
                a0 + k,
                a0 + k + 1,
                b0 + k,
            );
            push_tri(
                &positions,
                &normals,
                &mut indices,
                a0 + k + 1,
                b0 + k + 1,
                b0 + k,
            );
        }
    }
    vdata(&positions, &normals, &indices, true)
}

/// Lumpy sphere (foliage clumps, rocks): an icosphere displaced by smooth 3D noise.
pub fn blob_data(sx: f64, sy: f64, sz: f64, amount: f64, subdivisions: f64, seed: f64) -> VData {
    let mut data = ico_sphere_data(0.5, subdivisions);
    // (32-bit positions, as an updatable mesh has: the blob was built as one up to 0.3.2.)
    let mut pos = Floats::F32(data.positions.to_vec().iter().map(|&x| x as f32).collect());
    let mut i = 0;
    while i < pos.len() {
        let x = pos.get(i) * 2.0;
        let y = pos.get(i + 1) * 2.0;
        let z = pos.get(i + 2) * 2.0;
        let n = noise3(x * 1.7 + seed, y * 1.7, z * 1.7) * 0.7
            + noise3(x * 3.9, y * 3.9 + seed, z * 3.9) * 0.3;
        let k = 1.0 + (n - 0.5) * 2.0 * amount;
        let (px, py, pz) = (pos.get(i), pos.get(i + 1), pos.get(i + 2));
        pos.set(i, px * k * sx);
        pos.set(i + 1, py * k * sy);
        pos.set(i + 2, pz * k * sz);
        i += 3;
    }
    let pos = pos.to_vec();
    let mut normals: Vec<f64> = Vec::new();
    compute_normals(&pos, &data.indices, &mut normals);
    // The icosphere repeats vertices along its base faces' edges: average their normals so the
    // lumps shade smoothly instead of in facets.
    let mut shared: Vec<Vec<usize>> = Vec::new();
    let mut by_key: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut i = 0;
    while i < pos.len() {
        let key = format!(
            "{},{},{}",
            js::to_fixed(pos[i], 4),
            js::to_fixed(pos[i + 1], 4),
            js::to_fixed(pos[i + 2], 4)
        );
        match by_key.get(&key) {
            Some(&at) => shared[at].push(i),
            None => {
                by_key.insert(key, shared.len());
                shared.push(vec![i]);
            }
        }
        i += 3;
    }
    for list in &shared {
        if list.len() < 2 {
            continue;
        }
        let (mut nx, mut ny, mut nz) = (0.0, 0.0, 0.0);
        for &i in list {
            nx += normals[i];
            ny += normals[i + 1];
            nz += normals[i + 2];
        }
        let l = or(libm::hypot(libm::hypot(nx, ny), nz), 1.0);
        for &i in list {
            normals[i] = nx / l;
            normals[i + 1] = ny / l;
            normals[i + 2] = nz / l;
        }
    }
    data.positions = Floats::F32(pos.iter().map(|&x| x as f32).collect());
    data.normals = Some(Floats::F64(normals));
    data
}

/// Adds a triangle wound the way front faces are (the game's, which `computeNormals` derives):
/// (a - b) x (c - b) points along the vertex normal.
pub fn push_tri(pos: &[f64], nor: &[f64], out: &mut Vec<usize>, a: usize, b: usize, c: usize) {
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
pub fn has_uvs(data: &VData, count: usize) -> bool {
    let Some(uvs) = &data.uvs else { return false };
    if uvs.len() < count * 2 {
        return false;
    }
    (2..count * 2).any(|i| uvs.get(i) != uvs.get(i % 2))
}

/// Normalises `v` in place (`Vector3.normalize`: a zero or unit vector as it is).
pub fn normalize3(v: &mut [f64]) -> &mut [f64] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len == 0.0 || len == 1.0 {
        return v;
    }
    let k = 1.0 / len;
    v[0] *= k;
    v[1] *= k;
    v[2] *= k;
    v
}

/// The matrix's determinant (`Matrix.determinant`).
pub fn determinant(m: &[f64]) -> f64 {
    let [
        m00,
        m01,
        m02,
        m03,
        m10,
        m11,
        m12,
        m13,
        m20,
        m21,
        m22,
        m23,
        m30,
        m31,
        m32,
        m33,
    ] = [
        m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11], m[12], m[13],
        m[14], m[15],
    ];
    let d2233 = m22 * m33 - m32 * m23;
    let d2133 = m21 * m33 - m31 * m23;
    let d2132 = m21 * m32 - m31 * m22;
    let d2033 = m20 * m33 - m30 * m23;
    let d2032 = m20 * m32 - m22 * m30;
    let d2031 = m20 * m31 - m30 * m21;
    let c00 = m11 * d2233 - m12 * d2133 + m13 * d2132;
    let c01 = -(m10 * d2233 - m12 * d2033 + m13 * d2032);
    let c02 = m10 * d2133 - m11 * d2033 + m13 * d2031;
    let c03 = -(m10 * d2132 - m11 * d2032 + m12 * d2031);
    m00 * c00 + m01 * c01 + m02 * c02 + m03 * c03
}

/// `m` transposed, in place.
pub fn transpose(m: &mut Mat4) -> &mut Mat4 {
    for i in 0..4 {
        for j in (i + 1)..4 {
            m.swap(i * 4 + j, j * 4 + i);
        }
    }
    m
}

/// Smooth value noise in [0, 1].
pub fn noise3(x: f64, y: f64, z: f64) -> f64 {
    let xi = x.floor();
    let yi = y.floor();
    let zi = z.floor();
    let fx = x - xi;
    let fy = y - yi;
    let fz = z - zi;
    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);
    let w = fz * fz * (3.0 - 2.0 * fz);
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let c = |dx: f64, dy: f64, dz: f64| hash3(xi + dx, yi + dy, zi + dz);
    l(
        l(
            l(c(0.0, 0.0, 0.0), c(1.0, 0.0, 0.0), u),
            l(c(0.0, 1.0, 0.0), c(1.0, 1.0, 0.0), u),
            v,
        ),
        l(
            l(c(0.0, 0.0, 1.0), c(1.0, 0.0, 1.0), u),
            l(c(0.0, 1.0, 1.0), c(1.0, 1.0, 1.0), u),
            v,
        ),
        w,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn b64(s: &str) -> Vec<u8> {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        } as u32;
        let mut out = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0;
        for c in s.bytes().filter(|&c| c != b'=') {
            acc = (acc << 6) | val(c);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(((acc >> bits) & 0xff) as u8);
            }
        }
        out
    }

    /// `numbers` of tests/fixtures/babylon.ts.
    fn numbers(n: &Value) -> Vec<f64> {
        if let Some(a) = n.as_array() {
            return a.iter().map(|x| x.as_f64().unwrap()).collect();
        }
        if let Some(s) = n.get("f32") {
            return b64(s.as_str().unwrap())
                .chunks(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64)
                .collect();
        }
        if let Some(s) = n.get("f64") {
            return b64(s.as_str().unwrap())
                .chunks(8)
                .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
                .collect();
        }
        b64(n["u32"].as_str().unwrap())
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()) as f64)
            .collect()
    }

    fn close(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        let worst = a
            .iter()
            .zip(b)
            .fold(0.0f64, |w, (x, y)| w.max((x - y).abs()));
        assert!(worst < 1e-5, "worst {worst}");
    }

    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../tests/golden/babylon/modelParts.json"
        ))
        .unwrap()
    }

    fn same(ours: &VData, theirs: &Value) {
        close(&ours.positions.to_vec(), &numbers(&theirs["positions"]));
        close(
            &ours.normals.as_ref().unwrap().to_vec(),
            &numbers(&theirs["normals"]),
        );
        let want: Vec<u32> = numbers(&theirs["indices"])
            .iter()
            .map(|&x| x as u32)
            .collect();
        assert_eq!(ours.indices, want);
    }

    fn args(s: &Value) -> Vec<f64> {
        numbers(&s["args"])
    }

    #[test]
    fn cylinders_and_cones() {
        for s in fixture()["cylinders"].as_array().unwrap() {
            let a = args(s);
            same(&cylinder_data(a[0], a[1], a[2], a[3]), s);
        }
    }

    #[test]
    fn spheres() {
        for s in fixture()["spheres"].as_array().unwrap() {
            let a = args(s);
            same(&sphere_data(a[0], a[1], a[2], a[3]), s);
        }
    }

    #[test]
    fn tori() {
        for s in fixture()["tori"].as_array().unwrap() {
            let a = args(s);
            same(&torus_data(a[0], a[1], a[2]), s);
        }
    }

    #[test]
    fn capsules() {
        for s in fixture()["capsules"].as_array().unwrap() {
            let a = args(s);
            same(&capsule_data(a[0], a[1], a[2], a[3]), s);
        }
    }

    #[test]
    fn icospheres_and_their_normals() {
        let f = fixture();
        for s in f["icospheres"].as_array().unwrap() {
            let a = args(s);
            same(&ico_sphere_data(a[0], a[1]), s);
        }
        let c = &f["computeNormals"];
        let mut ours = Vec::new();
        let indices: Vec<u32> = numbers(&c["indices"]).iter().map(|&x| x as u32).collect();
        compute_normals(&numbers(&c["positions"]), &indices, &mut ours);
        close(&ours, &numbers(&c["normals"]));
    }

    // not ported: modelParts.test.ts "primitive parts match the Babylon renderer" (every part case and "mirror faces") needs
    // model_parts_b (`partData`, `mirrorSurface`).
}
