//! Box UVs, restyle, resize, placement.

use client_base::assets_types::{PartShape, PrimitivePart};
use client_base::js;
use client_base::noise::smoothstep;

use crate::math::{
    Mat4, compose, identity, invert, multiply, quat_from_euler, rotation_x, rotation_y, scaling,
    transform_normal, transform_point, translation,
};
use crate::model_entry::{Align, ExtraShapes, MaterialOverride, MirrorSide, Resize};
use crate::model_parts_a::{
    Floats, VData, bake_data, blob_data, capsule_data, compute_normals, cylinder_data, has_uvs,
    lathe_data, normalize3, push_tri, rounded_box_data, sphere_data, torus_data, transform_data,
    transpose,
};

/// Rounds a matrix to 32 bits (the game's matrices are 32-bit).
fn round32(m: &mut [f64]) {
    for x in m.iter_mut() {
        *x = js::fround(*x);
    }
}

/// JavaScript's `x || 1` for a length.
fn or_one(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() { 1.0 } else { x }
}

/// `Math.hypot(x, y, z)`.
fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    libm::hypot(libm::hypot(x, y), z)
}

/// World-aligned planar UVs (metres) by dominant normal axis, so textures keep their scale.
pub fn box_project_uvs(data: &mut VData) {
    let Some(nor) = &data.normals else { return };
    let pos = &data.positions;
    let n = pos.len() / 3 * 2;
    let mut uvs = match pos {
        Floats::F64(_) => Floats::F64(vec![0.0; n]),
        Floats::F32(_) => Floats::F32(vec![0.0; n]),
    };
    let (mut i, mut j) = (0, 0);
    while i < pos.len() {
        let ax = nor.get(i).abs();
        let ay = nor.get(i + 1).abs();
        let az = nor.get(i + 2).abs();
        if ax >= ay && ax >= az {
            uvs.set(j, pos.get(i + 2));
            uvs.set(j + 1, pos.get(i + 1));
        } else if ay >= az {
            uvs.set(j, pos.get(i));
            uvs.set(j + 1, pos.get(i + 2));
        } else {
            uvs.set(j, pos.get(i));
            uvs.set(j + 1, pos.get(i + 1));
        }
        i += 3;
        j += 2;
    }
    data.uvs = Some(uvs);
}

// ---- primitive parts ----------------------------------------------------------------

/// A part's shape including the two beyond the manifest schema (`torus` and `lathe`, see `ExtraShapes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartShapeX {
    Box,
    Cylinder,
    Cone,
    Sphere,
    Capsule,
    Blob,
    Torus,
    Lathe,
}

impl From<PartShape> for PartShapeX {
    fn from(s: PartShape) -> Self {
        match s {
            PartShape::Box => PartShapeX::Box,
            PartShape::Cylinder => PartShapeX::Cylinder,
            PartShape::Cone => PartShapeX::Cone,
            PartShape::Sphere => PartShapeX::Sphere,
            PartShape::Capsule => PartShapeX::Capsule,
            PartShape::Blob => PartShapeX::Blob,
        }
    }
}

/// A part's turn (`rotate`, degrees about x, y, z) as Euler angles (`quatFromEuler`).
fn part_turn(p: &PrimitivePart) -> [f64; 4] {
    let r = p.rotate.unwrap_or([0.0, 0.0, 0.0]);
    let [rx, ry, rz] = r.map(|d| (d * std::f64::consts::PI) / 180.0);
    quat_from_euler(rx, ry, rz)
}

/// A primitive part's geometry in model space, sized, turned and placed, with box-projected UVs and
/// its colour (sRGB) per vertex, `alpha` the vertex alpha (the plain finish's roughness and
/// metalness, `encodeFinish`). `lod` 1 is the coarser one for far copies; `index` seeds a blob's lumps.
///
/// `shape` is the part's shape (`PartShapeX::from(p.shape)`, or `Torus` / `Lathe`, which the manifest schema
/// lacks) and `ext` its `ExtraShapes` (a lathe's profile).
pub fn part_data(
    p: &PrimitivePart,
    shape: PartShapeX,
    ext: &ExtraShapes,
    lod: u8,
    index: f64,
    alpha: f64,
) -> VData {
    let [sx, sy, sz] = p.size;
    let lo = lod == 1;
    let mut scale = [1.0, 1.0, 1.0];
    let mut shade = false;
    let seg = |lo_n: f64, hi_n: f64| p.segments.unwrap_or(if lo { lo_n } else { hi_n });
    let mut data = match shape {
        PartShapeX::Torus => {
            // size: [outer diameter x, tube thickness, outer diameter z].
            scale = [1.0, 1.0, sz / sx];
            torus_data((sx - sy).max(1e-3), sy, seg(12.0, 24.0))
        }
        PartShapeX::Lathe => {
            scale = [sx, sy, sz];
            let default = [[0.0, -0.5], [0.5, -0.5], [0.5, 0.5], [0.0, 0.5]];
            lathe_data(ext.profile.as_deref().unwrap_or(&default), seg(12.0, 24.0))
        }
        PartShapeX::Cylinder | PartShapeX::Cone => {
            let cone = shape == PartShapeX::Cone;
            let top = if cone {
                p.taper.unwrap_or(0.0)
            } else {
                p.taper.unwrap_or(1.0)
            };
            scale = [sx, 1.0, sz];
            cylinder_data(sy, top, 1.0, seg(8.0, if cone { 16.0 } else { 20.0 }))
        }
        PartShapeX::Sphere => sphere_data(sx, sy, sz, seg(6.0, 12.0)),
        PartShapeX::Capsule => {
            scale = [1.0, 1.0, sz / sx];
            capsule_data(sy, sx / 2.0, 16.0, 6.0)
        }
        PartShapeX::Blob => {
            // Fake ambient occlusion: undersides and the inner canopy are darker.
            shade = true;
            blob_data(
                sx,
                sy,
                sz,
                p.noise.unwrap_or(0.18),
                seg(1.0, 2.0),
                index * 7.31 + sx * 3.7,
            )
        }
        PartShapeX::Box => {
            let r = p
                .radius
                .unwrap_or_else(|| (0.012f64).min(sx.min(sy).min(sz) * 0.25));
            rounded_box_data(sx, sy, sz, if lo { 0.0 } else { r })
        }
    };
    let q = if p.rotate.is_some() {
        part_turn(p)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    let mut m = [0.0f64; 16];
    compose(
        scale[0], scale[1], scale[2], &q, p.at[0], p.at[1], p.at[2], &mut m,
    );
    round32(&mut m);
    bake_data(&mut data, &m);
    box_project_uvs(&mut data);

    let [cr, cg, cb] = hex_color(&p.color);
    let count = data.positions.len() / 3;
    let mut colors = vec![0.0f32; count * 4];
    let positions = &data.positions;
    for i in 0..count {
        let mut k = 1.0;
        if shade {
            // Use the direction from the part centre (not the bumpy normal) for smooth occlusion.
            let dx = (positions.get(i * 3) - p.at[0]) / (sx / 2.0);
            let dy = (positions.get(i * 3 + 1) - p.at[1]) / (sy / 2.0);
            let dz = (positions.get(i * 3 + 2) - p.at[2]) / (sz / 2.0);
            let len = or_one(hypot3(dx, dy, dz));
            // (the shade depends on ny only)
            k = 0.55 + 0.45 * smoothstep(-0.7, 0.75, dy / len);
        }
        colors[i * 4] = (cr * k) as f32;
        colors[i * 4 + 1] = (cg * k) as f32;
        colors[i * 4 + 2] = (cb * k) as f32;
        colors[i * 4 + 3] = alpha as f32;
    }
    data.colors = Some(Floats::F32(colors));
    data
}

/// The box (`lo`, `hi`: corners along x, y, z) of a mesh's positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DataBox {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

/// A part's bounds in model space (`lo`, `hi`: along x, y, z) as it is drawn: the box of the mesh
/// `partData` makes for it at `lod` 0 (`index` seeds a blob's lumps), so a round or turned part is
/// bounded by its own vertices, never bigger or smaller than its mesh.
pub fn part_box(p: &PrimitivePart, shape: PartShapeX, ext: &ExtraShapes, index: f64) -> DataBox {
    data_box(&part_data(p, shape, ext, 0, index, 1.0).positions)
}

/// A mirror's reflecting face in model space: `matrix` takes the unit square (or, `round`, the
/// unit-diameter disc) in the xy plane, facing +z, onto the face, just in front of the glass.
/// The game's matrix layout (`math`: a point times the matrix); its values are 32-bit.
#[derive(Debug, Clone, PartialEq)]
pub struct MirrorFace {
    pub round: bool,
    pub matrix: Mat4,
}

fn unit(k: usize, v: f64) -> [f64; 3] {
    [
        if k == 0 { v } else { 0.0 },
        if k == 1 { v } else { 0.0 },
        if k == 2 { v } else { 0.0 },
    ]
}

/// The index of the first smallest of `a` (`a.indexOf(Math.min(...a))`).
fn index_of_min(a: &[f64]) -> usize {
    let min = a.iter().copied().fold(f64::INFINITY, f64::min);
    a.iter().position(|&x| x == min).unwrap_or(0)
}

/// `m = m * b`, rounded to 32 bits.
fn mul32(m: &mut Mat4, b: &[f64]) {
    let a = *m;
    multiply(&a, b, m);
    round32(m);
}

/// The reflecting face of a mirror part (see `MirrorFace`), placed as `partData` places the part.
pub fn mirror_surface(p: &PrimitivePart) -> MirrorFace {
    let [sx, sy, sz] = p.size;
    let round = p.shape == PartShape::Cylinder;
    // The face's normal before the part turns: a disc's axis (y), a box's thinnest side.
    let axis = if round {
        1
    } else {
        index_of_min(&[sx, sy, sz])
    };
    let turn = part_turn(p);
    let mut ct = [0.0f64; 16];
    compose(1.0, 1.0, 1.0, &turn, 0.0, 0.0, 0.0, &mut ct);
    round32(&mut ct);
    let u = unit(axis, 1.0);
    let turned = transform_point(&ct, u[0], u[1], u[2]);
    let front = p
        .mirror
        .is_none_or(|m| m == client_base::assets_types::MirrorFace::Front);
    let sign = if (turned[2] >= 0.0) == front {
        1.0
    } else {
        -1.0
    };
    // Unit square / disc in xy facing +z -> sized, onto the face on `axis` (a hair in front), turned and placed.
    let [w, h] = match axis {
        0 => [sz, sy],
        1 => [sx, sz],
        _ => [sx, sy],
    };
    let offset = unit(axis, (p.size[axis] / 2.0 + 0.002) * sign);
    let mut m = [0.0f64; 16];
    let mut s = [0.0f64; 16];
    scaling(w, h, 1.0, &mut s);
    round32(&mut s);
    multiply(&s, &face_turn(axis, sign), &mut m);
    round32(&mut m);
    let mut t = [0.0f64; 16];
    translation(offset[0], offset[1], offset[2], &mut t);
    round32(&mut t);
    mul32(&mut m, &t);
    let mut c = [0.0f64; 16];
    compose(1.0, 1.0, 1.0, &turn, p.at[0], p.at[1], p.at[2], &mut c);
    round32(&mut c);
    mul32(&mut m, &c);
    MirrorFace { round, matrix: m }
}

/// Turns the unit face (facing +z) to face `sign` along `axis`.
fn face_turn(axis: usize, sign: f64) -> Mat4 {
    let mut m = [0.0f64; 16];
    if axis == 0 {
        rotation_y((sign * std::f64::consts::PI) / 2.0, &mut m);
    } else if axis == 1 {
        rotation_x((-sign * std::f64::consts::PI) / 2.0, &mut m);
    } else if sign > 0.0 {
        identity(&mut m);
    } else {
        rotation_y(std::f64::consts::PI, &mut m);
    }
    round32(&mut m);
    m
}

/// The reflecting face of a file's mirror glass (`MaterialOverride.mirror`), as `mirrorSurface` of a
/// primitive part: across the glass's thinnest side, a hair in front of the face towards `side`
/// (front: +z, or +x / +y for glass turned that way). Round if its triangles facing that way cover
/// well under its box (a disc covers π/4 of its square).
pub fn file_mirror(data: &VData, b: &DataBox, side: MirrorSide) -> MirrorFace {
    let (lo, hi) = (b.lo, b.hi);
    let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let axis = index_of_min(&size);
    let sign = if side == MirrorSide::Front { 1.0 } else { -1.0 };
    let [w, h] = match axis {
        0 => [size[2], size[1]],
        1 => [size[0], size[2]],
        _ => [size[0], size[1]],
    };
    // How much of the box the face covers: the triangles facing `side`, measured across `axis`.
    let pos = &data.positions;
    let nor = data
        .normals
        .clone()
        .unwrap_or_else(|| Floats::F32(vec![0.0; pos.len()]));
    let idx = &data.indices;
    let uv: Vec<usize> = (0..3).filter(|&k| k != axis).collect();
    let (u, v) = (uv[0], uv[1]);
    let mut area = 0.0;
    let mut t = 0;
    while t + 2 < idx.len() {
        let (a, bb, c) = (
            idx[t] as usize * 3,
            idx[t + 1] as usize * 3,
            idx[t + 2] as usize * 3,
        );
        t += 3;
        if (nor.get(a + axis) + nor.get(bb + axis) + nor.get(c + axis)) * sign <= 0.0 {
            continue;
        }
        area += ((pos.get(bb + u) - pos.get(a + u)) * (pos.get(c + v) - pos.get(a + v))
            - (pos.get(c + u) - pos.get(a + u)) * (pos.get(bb + v) - pos.get(a + v)))
        .abs()
            / 2.0;
    }
    let round = w > 0.0 && h > 0.0 && area / (w * h) < 0.9;
    let mut centre = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    centre[axis] += (size[axis] / 2.0 + 0.002) * sign;
    let mut m = [0.0f64; 16];
    let mut s = [0.0f64; 16];
    scaling(w, h, 1.0, &mut s);
    round32(&mut s);
    multiply(&s, &face_turn(axis, sign), &mut m);
    round32(&mut m);
    let mut t = [0.0f64; 16];
    translation(centre[0], centre[1], centre[2], &mut t);
    round32(&mut t);
    mul32(&mut m, &t);
    MirrorFace { round, matrix: m }
}

// ---- resizing and fitting -----------------------------------------------------------

/// Share of a model's height above which everything rises with it (seats, tops, backs; sim-core `Top::of`).
const RISE_FROM: f64 = 0.4;
/// Along the floor: the band at each edge (m, at most this share of half the width) that moves with the edge unstretched.
const EDGE_BAND: f64 = 0.35;
const EDGE_SHARE: f64 = 0.4;

/// Whether `resize` changes a model of `from` tiles.
pub fn resizes(from: [f64; 2], resize: &Resize) -> bool {
    resize.size[0] != from[0]
        || resize.size[1] != from[1]
        || (resize.tall != 0.0 && !resize.tall.is_nan())
}

/// A map of one axis: where a point goes, or its slope there.
pub type AxisFn = Box<dyn Fn(f64) -> f64>;

/// The result of `resize_maps`: per axis (x, y, z) where a point goes (`maps`) and its slope there (`slopes`).
pub struct ResizeMaps {
    pub maps: Vec<AxisFn>,
    pub slopes: Vec<AxisFn>,
    pub span: f64,
}

/// `Math.sign`.
fn sign_of(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// The resizing of a model of `from` tiles whose height runs from `bottom` to `top`, as a map per
/// axis (x, y, z) of where a point goes, and its slope there (how much the axis stretches).
pub fn resize_maps(from: [f64; 2], resize: &Resize, bottom: f64, top: f64) -> ResizeMaps {
    let [tw, td] = resize.size;
    let dy = resize.tall / 100.0;
    let span = (top - bottom).max(1e-3);
    let ceiling = resize.ceiling.unwrap_or(false);
    // Upward (or, from the ceiling, downward): what lies past the line moves by `dy`.
    let line = if ceiling {
        top - RISE_FROM * span
    } else {
        bottom + RISE_FROM * span
    };
    let lift = move |v: f64| {
        if ceiling {
            if v < line { v - dy } else { v }
        } else if v > line {
            v + dy
        } else {
            v
        }
    };
    // Along the floor: a band at each edge moves with it; the middle scales to fill.
    let across = |half: f64, half2: f64| -> (AxisFn, AxisFn) {
        let band = EDGE_BAND.min(EDGE_SHARE * half);
        let band2 = band.min(EDGE_SHARE * half2);
        let inner = half - band;
        let inner2 = half2 - band2;
        let map = move |v: f64| {
            let a = v.abs();
            let mapped = if a <= inner {
                (a * inner2) / inner.max(1e-6)
            } else {
                inner2 + ((a - inner) * band2) / band
            };
            sign_of(v) * mapped
        };
        let slope = move |v: f64| {
            if v.abs() <= inner {
                inner2 / inner.max(1e-6)
            } else {
                band2 / band
            }
        };
        (Box::new(map), Box::new(slope))
    };
    let (xm, xs) = across(from[0] / 2.0, tw / 2.0);
    let (zm, zs) = across(from[1] / 2.0, td / 2.0);
    ResizeMaps {
        maps: vec![xm, Box::new(lift), zm],
        slopes: vec![xs, Box::new(|_| 1.0), zs],
        span,
    }
}

/// Geometry resized by `resizeMaps`, point by point: the edges move out keeping their thickness, the
/// middle stretches, and what lies above the rise line rises (a triangle across it stretches).
/// Normals follow the stretch.
pub fn resize_data(
    positions: &mut Floats,
    mut normals: Option<&mut Floats>,
    maps: &[AxisFn],
    slopes: &[AxisFn],
) {
    let mut i = 0;
    while i < positions.len() {
        let (x, y, z) = (positions.get(i), positions.get(i + 1), positions.get(i + 2));
        if let Some(nor) = normals.as_deref_mut() {
            // A normal scales by the inverse of the stretch.
            let n = [
                nor.get(i) / slopes[0](x),
                nor.get(i + 1) / slopes[1](y),
                nor.get(i + 2) / slopes[2](z),
            ];
            let l = or_one(hypot3(n[0], n[1], n[2]));
            for k in 0..3 {
                nor.set(i + k, n[k] / l);
            }
        }
        positions.set(i, maps[0](x));
        positions.set(i + 1, maps[1](y));
        positions.set(i + 2, maps[2](z));
        i += 3;
    }
}

/// The box (`lo`, `hi`: corners along x, y, z) of `positions`.
pub fn data_box(positions: &Floats) -> DataBox {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut i = 0;
    while i < positions.len() {
        for k in 0..3 {
            let v = positions.get(i + k);
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
        i += 3;
    }
    DataBox { lo, hi }
}

/// Scales and moves geometry so its joint bounds fill `size`, bottom on y = 0; the matrix it did that with.
pub fn fit_into(
    pieces: &mut [VData],
    [w, h, d]: [f64; 3],
    align: Align,
    [ox, oy, oz]: [f64; 3],
) -> Mat4 {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for data in pieces.iter() {
        let b = data_box(&data.positions);
        for k in 0..3 {
            min[k] = min[k].min(b.lo[k]);
            max[k] = max[k].max(b.hi[k]);
        }
    }
    let sx = w / (max[0] - min[0]).max(1e-6);
    let sy = h / (max[1] - min[1]).max(1e-6);
    let sz = d / (max[2] - min[2]).max(1e-6);
    let cx = (min[0] + max[0]) / 2.0;
    let back = align == Align::Back;
    let cz = if back {
        min[2]
    } else {
        (min[2] + max[2]) / 2.0
    };
    let tz = if back { -0.5 + oz } else { oz };
    let mut s = [0.0f64; 16];
    scaling(sx, sy, sz, &mut s);
    round32(&mut s);
    let mut t = [0.0f64; 16];
    translation(ox - cx * sx, oy - min[1] * sy, tz - cz * sz, &mut t);
    round32(&mut t);
    let mut m = [0.0f64; 16];
    multiply(&s, &t, &mut m);
    round32(&mut m);
    for data in pieces.iter_mut() {
        transform_data(data, &m);
    }
    m
}

/// Sets `data`'s normals to `local` (a node's own) taken to model space by `world`'s inverse
/// transpose, as a normal goes (a part scaled to nothing at rest: its normals lean towards the grow
/// axis, and the instance's pose turns them back into the grown shape's).
pub fn rest_normals(data: &mut VData, local: Option<&[f64]>, world: &[f64]) {
    let Some(local) = local else { return };
    if data.normals.is_none() {
        return;
    }
    let mut m = [0.0f64; 16];
    invert(world, &mut m);
    round32(&mut m);
    transpose(&mut m);
    let mut normals: Vec<f32> = local.iter().map(|&x| x as f32).collect();
    let mut i = 0;
    while i + 2 < normals.len() {
        let mut v = transform_normal(
            &m,
            normals[i] as f64,
            normals[i + 1] as f64,
            normals[i + 2] as f64,
        );
        normalize3(&mut v);
        normals[i] = v[0] as f32;
        normals[i + 1] = v[1] as f32;
        normals[i + 2] = v[2] as f32;
        i += 3;
    }
    data.normals = Some(Floats::F32(normals));
}

/// A copy of a file's geometry as a primitive part (positions, normals, metre UVs, vertex colour
/// carrying the finish), so it merges with primitive parts of the same finish: in `ov`'s colour, or
/// `base` (the file material's, sRGB) without one, times the shading the file bakes into its vertex
/// colours. `full`, the same geometry where a part grown from nothing is grown, gives the normals,
/// winding and UVs its flat rest shape can't (a textured finish's normal map draws nothing on UVs
/// collapsed along an axis). `file_uvs`: the finish is textured, so the file's UVs (if it has them) are kept.
pub fn restyled_data(
    data: &VData,
    base: [f64; 3],
    ov: &MaterialOverride,
    alpha: f64,
    full: Option<&VData>,
    file_uvs: bool,
) -> VData {
    let shape = full.unwrap_or(data);
    let positions = shape.positions.to_vec();
    let indices = &data.indices;
    let normals = match &shape.normals {
        Some(n) => n.to_vec(),
        None => {
            let mut n = vec![0.0; positions.len()];
            compute_normals(&positions, indices, &mut n);
            // (32-bit normals)
            n.iter().map(|&x| js::fround(x)).collect()
        }
    };
    // The source winding depends on the file's handedness and the baked transform; re-wind every
    // triangle to match its vertex normals the way the finish materials expect (see `pushTri`).
    let mut wound: Vec<usize> = Vec::new();
    let mut i = 0;
    while i + 2 < indices.len() {
        push_tri(
            &positions,
            &normals,
            &mut wound,
            indices[i] as usize,
            indices[i + 1] as usize,
            indices[i + 2] as usize,
        );
        i += 3;
    }
    let f32s = |a: &[f64]| Floats::F32(a.iter().map(|&x| x as f32).collect());
    let mut out = VData {
        positions: f32s(&positions),
        normals: Some(f32s(&normals)),
        uvs: None,
        colors: None,
        tangents: None,
        indices: wound.iter().map(|&i| i as u32).collect(),
    };
    // A textured finish takes the file's UVs where it has them (metres, made for each part in its own frame by
    // artkit's uv: the grain along a leg, bark round a trunk); else, or for a plain finish, they're projected here.
    if file_uvs && has_uvs(data, positions.len() / 3) {
        out.uvs = Some(f32s(&data.uvs.as_ref().unwrap().to_vec()));
    } else {
        box_project_uvs(&mut out);
    }
    if full.is_some() {
        out.positions = f32s(&data.positions.to_vec());
        // (Normals at rest that the instance's pose turns into the grown shape's: `restNormals`.)
        if let Some(n) = &data.normals {
            out.normals = Some(f32s(&n.to_vec()));
        }
    }
    let [r, g, b] = match ov.color.as_deref() {
        Some(c) if !c.is_empty() => hex_color(c),
        _ => base,
    };
    let count = positions.len() / 3;
    let mut colors = vec![0.0f32; count * 4];
    // The file's grey vertex colour is the shading baked into its creases (artkit's shade), linear: the
    // colour here is sRGB (the finish shader raises it to 2.2), so it takes the shading's 1/2.2 power.
    let baked = data.colors.as_ref().filter(|c| c.len() >= count * 4);
    for i in 0..count {
        let k = match baked {
            Some(c) => {
                let v = c.get(i * 4);
                libm::pow(if v < 0.0 { 0.0 } else { v }, 1.0 / 2.2)
            }
            None => 1.0,
        };
        colors[i * 4] = (r * k) as f32;
        colors[i * 4 + 1] = (g * k) as f32;
        colors[i * 4 + 2] = (b * k) as f32;
        colors[i * 4 + 3] = alpha as f32;
    }
    out.colors = Some(Floats::F32(colors));
    out
}

/// A piece of the glowing faces: its geometry and glow colour (sRGB hex).
pub struct GlowPiece<'a> {
    pub data: &'a VData,
    pub color: &'a str,
}

/// The glowing faces (`MaterialOverride.glow`) as one mesh, each piece in its glow colour (linear).
pub fn glow_data(pieces: &[GlowPiece]) -> VData {
    let mut positions: Vec<f32> = Vec::new();
    let mut normals: Vec<f32> = Vec::new();
    let mut colors: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for GlowPiece { data, color } in pieces {
        let base = (positions.len() / 3) as u32;
        let pos = &data.positions;
        let c = hex_color(color).map(|v| libm::pow(v, 2.2));
        positions.extend((0..pos.len()).map(|i| pos.get(i) as f32));
        match &data.normals {
            Some(n) => normals.extend((0..n.len()).map(|i| n.get(i) as f32)),
            None => normals.extend(std::iter::repeat_n(0.0f32, pos.len())),
        }
        for _ in 0..pos.len() / 3 {
            colors.extend([c[0] as f32, c[1] as f32, c[2] as f32, 1.0]);
        }
        indices.extend(data.indices.iter().map(|&i| base + i));
    }
    VData {
        positions: Floats::F32(positions),
        normals: Some(Floats::F32(normals)),
        uvs: None,
        colors: Some(Floats::F32(colors)),
        tangents: None,
        indices,
    }
}

// ---- small math helpers -------------------------------------------------------------

/// A hex colour as 0..1 channels (sRGB; black for anything but `#rrggbb`).
pub fn hex_color(hex: &str) -> [f64; 3] {
    if hex.encode_utf16().count() != 7 || !hex.starts_with('#') {
        return [0.0; 3];
    }
    // (Seven UTF-16 units starting with '#': a non-ASCII char would make the slices below miss a boundary.)
    if !hex.is_ascii() {
        return [0.0; 3];
    }
    [1, 3, 5].map(|i| js::parse_int(&hex[i..i + 2], 16) / 255.0)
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

    /// A recorded run of numbers (`{ f32 }`, `{ f64 }`, `{ u32 }` base64, or a plain array).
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

    fn close(a: Option<&[f64]>, b: Option<&[f64]>) {
        assert_eq!(a.map(|x| x.len()), b.map(|x| x.len()));
        let (Some(a), Some(b)) = (a, b) else { return };
        let worst = a
            .iter()
            .zip(b)
            .fold(0.0f64, |w, (x, y)| w.max((x - y).abs()));
        assert!(worst < 1e-5, "worst {worst}");
    }

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../tests/golden/recorded/modelParts.json")).unwrap()
    }

    /// The part of a fixture case, with its shape (the manifest's lacks `torus` and `lathe`) and extras.
    fn part_of(v: &Value) -> (PrimitivePart, PartShapeX, ExtraShapes) {
        let shape = match v["shape"].as_str().unwrap() {
            "box" => PartShapeX::Box,
            "cylinder" => PartShapeX::Cylinder,
            "cone" => PartShapeX::Cone,
            "sphere" => PartShapeX::Sphere,
            "capsule" => PartShapeX::Capsule,
            "blob" => PartShapeX::Blob,
            "torus" => PartShapeX::Torus,
            _ => PartShapeX::Lathe,
        };
        let mut plain = v.clone();
        if matches!(shape, PartShapeX::Torus | PartShapeX::Lathe) {
            plain["shape"] = Value::from("box");
        }
        (
            serde_json::from_value(plain).unwrap(),
            shape,
            serde_json::from_value(v.clone()).unwrap(),
        )
    }

    #[test]
    fn primitive_parts_match_the_recorded_ones() {
        let f = fixture();
        for p in f["parts"].as_array().unwrap() {
            let (part, shape, ext) = part_of(&p["part"]);
            let lod = p["lod"].as_u64().unwrap() as u8;
            let ours = part_data(
                &part,
                shape,
                &ext,
                lod,
                p["index"].as_f64().unwrap(),
                p["alpha"].as_f64().unwrap(),
            );
            let or = |k: &str| (!p[k].is_null()).then(|| numbers(&p[k]));
            let get = |x: &Option<Floats>| x.as_ref().map(|x| x.to_vec());
            close(Some(&ours.positions.to_vec()), or("positions").as_deref());
            close(get(&ours.normals).as_deref(), or("normals").as_deref());
            close(get(&ours.uvs).as_deref(), or("uvs").as_deref());
            close(get(&ours.colors).as_deref(), or("colors").as_deref());
            let want: Vec<u32> = numbers(&p["indices"]).iter().map(|&x| x as u32).collect();
            assert_eq!(ours.indices, want);
        }
    }

    #[test]
    fn mirror_faces() {
        let f = fixture();
        let mirrors = f["mirrors"].as_array().unwrap();
        assert_eq!(mirrors.len(), 5);
        for m in mirrors {
            let part: PrimitivePart = serde_json::from_value(m["part"].clone()).unwrap();
            let ours = mirror_surface(&part);
            assert_eq!(ours.round, m["round"].as_bool().unwrap());
            close(Some(&ours.matrix), Some(&numbers(&m["matrix"])));
        }
    }

    #[test]
    fn hex_colours_and_what_is_black() {
        assert_eq!(hex_color("#ff8000"), [1.0, 0.5019607843137255, 0.0]);
        assert_eq!(hex_color("#FFFFFF"), [1.0; 3]);
        assert_eq!(
            hex_color("#12ab9z"),
            [18.0 / 255.0, 171.0 / 255.0, 9.0 / 255.0]
        );
        for black in ["ff8000", "#fff", "#00000000", "#ééé"] {
            assert_eq!(hex_color(black), [0.0; 3]);
        }
    }

    #[test]
    fn a_turned_mirrors_face_is_its_wide_sides_a_hair_out_of_its_thin_one() {
        // 1 m wide, 0.8 high, 4 cm thick along z, turned a quarter about y: the thin side looks along x
        let part: PrimitivePart = serde_json::from_value(serde_json::json!({
            "shape": "box", "size": [1.0, 0.8, 0.04], "at": [2.0, 1.0, 3.0], "color": "#ffffff",
            "rotate": [0.0, 90.0, 0.0]
        }))
        .unwrap();
        let face = mirror_surface(&part);
        assert!(!face.round);
        let m = &face.matrix;
        let o = crate::math::transform_point(m, 0.0, 0.0, 0.0);
        let at = |x, y, z| {
            let p = crate::math::transform_point(m, x, y, z);
            [p[0] - o[0], p[1] - o[1], p[2] - o[2]]
        };
        // the unit square's sides: 1 m along z, 0.8 m up; its normal (+z) a unit along x, pointing out of the part
        let (u, v, n) = (at(1.0, 0.0, 0.0), at(0.0, 1.0, 0.0), at(0.0, 0.0, 1.0));
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(
            near(u, [0.0, 0.0, u[2]]) && (u[2].abs() - 1.0).abs() < 1e-5,
            "{u:?}"
        );
        assert!(near(v, [0.0, 0.8, 0.0]), "{v:?}");
        assert!(
            near(n, [n[0], 0.0, 0.0]) && (n[0].abs() - 1.0).abs() < 1e-5,
            "{n:?}"
        );
        let out = [(o[0] - 2.0) / n[0], o[1] - 1.0, o[2] - 3.0];
        assert!(near(out, [0.022, 0.0, 0.0]), "{o:?}");
        // a round mirror's disc lies across its axis (y), on its top
        let disc: PrimitivePart = serde_json::from_value(serde_json::json!({
            "shape": "cylinder", "size": [0.6, 0.02, 0.6], "at": [0.0, 1.0, 0.0], "color": "#ffffff"
        }))
        .unwrap();
        let face = mirror_surface(&disc);
        let o = crate::math::transform_point(&face.matrix, 0.0, 0.0, 0.0);
        let n = crate::math::transform_point(&face.matrix, 0.0, 0.0, 1.0);
        assert!(
            face.round && near(o, [0.0, 1.012, 0.0]) && near(n, [0.0, 2.012, 0.0]),
            "{o:?} {n:?}"
        );
    }

    #[test]
    fn a_box_without_uvs_gets_each_faces_own_size_in_metres() {
        // 2 x 1 x 0.5 m, four corners a face with its normal, restyled without UVs of its own
        let half = [1.0, 0.5, 0.25];
        let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..3 {
            for s in [-1.0, 1.0] {
                let n = positions.len() as u32 / 3;
                for (da, db) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut p = [0.0; 3];
                    p[k] = s * half[k];
                    p[(k + 1) % 3] = da * half[(k + 1) % 3];
                    p[(k + 2) % 3] = db * half[(k + 2) % 3];
                    positions.extend(p);
                    normals.extend(unit(k, s));
                }
                indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
            }
        }
        let data = VData {
            positions: Floats::F64(positions),
            normals: Some(Floats::F64(normals)),
            uvs: None,
            colors: None,
            tangents: None,
            indices,
        };
        let out = restyled_data(
            &data,
            [1.0; 3],
            &MaterialOverride::default(),
            1.0,
            None,
            false,
        );
        let uvs = out.uvs.unwrap().to_vec();
        // a face across x spans z and y, across y x and z, across z x and y
        let sizes = [[0.5, 1.0], [2.0, 0.5], [2.0, 1.0]];
        for face in 0..6 {
            let span = |c: usize| {
                let t = (0..4).map(|i| uvs[(face * 4 + i) * 2 + c]);
                t.clone().fold(f64::MIN, f64::max) - t.fold(f64::MAX, f64::min)
            };
            let want = sizes[face / 2];
            assert!(
                (span(0) - want[0]).abs() < 1e-6 && (span(1) - want[1]).abs() < 1e-6,
                "face {face}"
            );
        }
    }
}
