//! Primitive part builders: a port of web/src/render/shared/modelParts.ts:1-625 (W0-072).

use client_base::js;
use client_base::noise::clamp;

use crate::math::{Mat4, transform_normal, transform_point};
use crate::model_entry::hash3;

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

/// Bakes a transform into the vertices: as `transform_data`, the normals (and tangents) normalised.
pub fn bake_data<'a>(data: &'a mut VData, m: &[f64]) -> &'a mut VData {
    transform_arrays(data, m, true);
    data
}

/// Turns every triangle round.
pub fn flip_faces<T>(indices: &mut [T]) {
    for tri in indices.chunks_exact_mut(3) {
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
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|v| v as usize);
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
    for v in normals[..n].chunks_exact_mut(3) {
        normalize3(v);
    }
}

// ---- the shapes -----------------------------------------------

/// JavaScript's `x || d`.
fn or(x: f64, d: f64) -> f64 {
    if x == 0.0 || x.is_nan() { d } else { x }
}

/// A capped cylinder or cone on y, centred: `height`, the diameters, `tessellation` (one ring, both caps).
pub fn cylinder_data(
    height: f64,
    diameter_top: f64,
    diameter_bottom: f64,
    tessellation: f64,
) -> VData {
    let height = or(height, 2.0);
    let diameter = |d: f64| {
        if d.is_nan() {
            1.0
        } else if d == 0.0 {
            1e-5
        } else {
            d
        }
    };
    let (rt, rb) = (
        diameter(diameter_top) / 2.0,
        diameter(diameter_bottom) / 2.0,
    );
    let t = js::to_int32(or(tessellation, 24.0)).max(0) as usize;
    let (half, slope) = (height / 2.0, (rb - rt) / height);
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let azimuth = |j: usize| {
        let a = 2.0 * std::f64::consts::PI * j as f64 / t as f64;
        (a.cos(), -a.sin())
    };
    for (r, y) in [(rb, -half), (rt, half)] {
        for j in 0..=t {
            let (c, s) = azimuth(j);
            positions.extend([r * c, y, r * s]);
            let mut n = [c, slope, s];
            normalize3(&mut n);
            normals.extend(n);
        }
    }
    for (r, y) in [(rb, -half), (rt, half)] {
        let ny = y.signum();
        positions.extend([0.0, y, 0.0]);
        normals.extend([0.0, ny, 0.0]);
        for j in 0..=t {
            let (c, s) = azimuth(j);
            positions.extend([r * c, y, r * s]);
            normals.extend([0.0, ny, 0.0]);
        }
    }
    let ring = t + 1;
    let mut indices = Vec::new();
    for j in 0..t {
        let (b0, t0) = (j, ring + j);
        indices.extend([b0, t0, b0 + 1, t0 + 1, b0 + 1, t0]);
    }
    let (bottom, top) = (2 * ring, 3 * ring + 1);
    for i in 0..t {
        indices.extend([bottom, bottom + 1 + i, bottom + 2 + i]);
    }
    for i in 0..t {
        indices.extend([top, top + 2 + i, top + 1 + i]);
    }
    vdata(&positions, &normals, &indices, false)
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

/// A torus round y of `diameter`, tube `thickness` and `tessellation`.
pub fn torus_data(diameter: f64, thickness: f64, tessellation: f64) -> VData {
    use std::f64::consts::PI;
    let (ring, tube) = (or(diameter, 1.0) / 2.0, or(thickness, 0.5) / 2.0);
    let t = js::to_int32(or(tessellation, 16.0)).max(0) as usize;
    let s = t + 1;
    let mut positions = Vec::with_capacity(s * s * 3);
    let mut normals = Vec::with_capacity(s * s * 3);
    for i in 0..s {
        let a = 2.0 * PI * i as f64 / t as f64 - PI / 2.0;
        let radial = [a.cos(), 0.0, -a.sin()];
        for j in 0..s {
            let b = PI + 2.0 * PI * j as f64 / t as f64;
            let (cb, sb) = (b.cos(), b.sin());
            positions.extend([
                radial[0] * (ring + cb * tube),
                sb * tube,
                radial[2] * (ring + cb * tube),
            ]);
            normals.extend([radial[0] * cb, sb, radial[2] * cb]);
        }
    }
    let mut indices = Vec::with_capacity(2 * s * s * 3);
    for i in 0..s {
        let i2 = (i + 1) % s;
        for j in 0..s {
            let j2 = (j + 1) % s;
            indices.extend([
                i * s + j,
                i * s + j2,
                i2 * s + j,
                i * s + j2,
                i2 * s + j2,
                i2 * s + j,
            ]);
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
    // (This shape's azimuth: 0 is +z, then towards +x.)
    let mut row = Vec::with_capacity(radial as usize + 1);
    for x in 0..=radial {
        let a = 2.0 * std::f64::consts::PI * x as f64 / radial as f64;
        let (s, c) = (a.sin(), a.cos());
        positions.extend([radius_at * s, y, radius_at * c]);
        normals.extend(normal(s, c));
        row.push(*index);
        *index += 1;
    }
    rows.push(row);
}

/// An upright capsule of `height` (tip to tip), `radius`, `tessellation` and `cap_subdivisions`.
pub fn capsule_data(height: f64, radius: f64, tessellation: f64, cap_subdivisions: f64) -> VData {
    use std::f64::consts::FRAC_PI_2;
    let height = or(height, 1.0).max(0.0);
    let radius = or(radius, 0.25).max(0.0);
    let radial = js::to_int32(or(tessellation, 16.0).max(3.0)) as i64;
    let caps = js::to_int32(or(cap_subdivisions, 6.0).max(1.0)) as i64;
    let half = (height - 2.0 * radius) / 2.0;
    let (mut positions, mut normals, mut rows, mut index) = (Vec::new(), Vec::new(), Vec::new(), 0);
    let mut ring = |r: f64, y: f64, normal: &dyn Fn(f64, f64) -> [f64; 3]| {
        capsule_ring(
            &mut positions,
            &mut normals,
            &mut rows,
            &mut index,
            radial,
            r,
            y,
            normal,
        );
    };
    let round = |a: f64| move |s: f64, c: f64| [a.cos() * s, a.sin(), a.cos() * c];
    for k in 0..=caps {
        let a = FRAC_PI_2 - FRAC_PI_2 * k as f64 / caps as f64;
        ring(radius * a.cos(), half + radius * a.sin(), &round(a));
    }
    for y in [0.0, -half] {
        ring(radius, y, &|s, c| [s, 0.0, c]);
    }
    for k in 1..=caps {
        let a = -FRAC_PI_2 * k as f64 / caps as f64;
        ring(radius * a.cos(), -half + radius * a.sin(), &round(a));
    }
    let mut indices = Vec::new();
    for x in 0..radial as usize {
        for y in 0..rows.len() - 1 {
            let (i1, i2, i3, i4) = (
                rows[y][x],
                rows[y + 1][x],
                rows[y + 1][x + 1],
                rows[y][x + 1],
            );
            indices.extend([i1, i2, i4, i2, i3, i4]);
        }
    }
    indices.reverse();
    vdata(&positions, &normals, &indices, false)
}

/// A geodesic sphere (subdivided icosahedron) of `radius` and `subdivisions`, smooth.
pub fn ico_sphere_data(radius: f64, subdivisions: f64) -> VData {
    let radius = or(radius, 1.0);
    let s = js::to_int32(or(subdivisions, 4.0)).max(1) as usize;
    // The regular icosahedron: the cyclic permutations of (0, ±1, ±φ), on the unit sphere.
    let phi = (1.0 + 5f64.sqrt()) / 2.0;
    let mut corners = Vec::with_capacity(12);
    for a in [1.0, -1.0] {
        for b in [1.0, -1.0] {
            for mut v in [[0.0, a, b * phi], [a, b * phi, 0.0], [b * phi, 0.0, a]] {
                normalize3(&mut v);
                corners.push(v);
            }
        }
    }
    const FACES: [[usize; 3]; 20] = [
        [7, 11, 3],
        [7, 3, 1],
        [7, 1, 0],
        [7, 0, 5],
        [7, 5, 11],
        [1, 3, 8],
        [3, 11, 9],
        [11, 5, 10],
        [5, 0, 6],
        [0, 1, 2],
        [4, 8, 9],
        [4, 9, 10],
        [4, 10, 6],
        [4, 6, 2],
        [4, 2, 8],
        [9, 8, 3],
        [10, 9, 11],
        [6, 10, 5],
        [2, 6, 0],
        [8, 2, 1],
    ];
    let lerp = |a: [f64; 3], b: [f64; 3], t: f64| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
    let (mut positions, mut normals) = (Vec::new(), Vec::new());
    for [c0, c1, c2] in FACES.map(|f| f.map(|i| corners[i])) {
        let at = |i1: usize, i2: usize| {
            if i2 == s {
                return c2;
            }
            let t = i2 as f64 / s as f64;
            let mut p = lerp(
                lerp(c0, c2, t),
                lerp(c1, c2, t),
                i1 as f64 / (s - i2) as f64,
            );
            normalize3(&mut p);
            p
        };
        let mut emit = |p: [f64; 3]| {
            positions.extend(p.map(|v| v * radius));
            normals.extend(p);
        };
        for i2 in 0..s {
            for i1 in 0..s - i2 {
                [at(i1, i2), at(i1 + 1, i2), at(i1, i2 + 1)]
                    .into_iter()
                    .for_each(&mut emit);
                if i1 + i2 + 1 < s {
                    [at(i1 + 1, i2), at(i1 + 1, i2 + 1), at(i1, i2 + 1)]
                        .into_iter()
                        .for_each(&mut emit);
                }
            }
        }
    }
    let indices: Vec<usize> = (0..positions.len() / 3).collect();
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

/// Normalises `v` in place (a zero or unit vector as it is).
pub fn normalize3(v: &mut [f64]) -> &mut [f64] {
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
        serde_json::from_str(include_str!("../tests/golden/babylon/modelParts.json")).unwrap()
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
        for unit in [false, true] {
            let mut d = cylinder_data(1.0, 1.0, 1.0, 3.0);
            if unit {
                bake_data(&mut d, &mirror)
            } else {
                transform_data(&mut d, &mirror)
            };
            assert_eq!(d.positions.to_vec()[..3], [2.0, 1.5, 3.0]);
            assert_eq!(
                d.normals.unwrap().to_vec()[..3],
                [if unit { 1.0 } else { 2.0 }, 0.0, 0.0]
            );
            assert_eq!(d.indices[..6], [0, 1, 4, 5, 4, 1]);
        }
    }

    // not ported: modelParts.test.ts "primitive parts match the Babylon renderer" (every part case and "mirror faces") needs
    // model_parts_b (`partData`, `mirrorSurface`).
}
