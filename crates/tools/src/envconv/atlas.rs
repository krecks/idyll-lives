// `lighting_source`, `atlas` and the sample tables are ported from PlayCanvas 2.23.3
// (`EnvLighting.generateLightingSource` and `generateAtlas`, `reprojectTexture` and its `reprojectPS` shader,
// `random.radicalInverse`), moved from the GPU to the CPU. PlayCanvas: Copyright 2011-2026 PlayCanvas Ltd., MIT
// licence (in a build's THIRD-PARTY-LICENSES.txt).
//! The Rust client's sky file (T-04): the sky's reflections pre-filtered offline, in game space.
//!
//! The TS client hands the `.pcenv`'s faces to PlayCanvas, which makes its environment atlas from them on the GPU
//! at every start (`render/pc/env.ts`): a 128² lighting source of 16-bit floats with mipmaps (each texel the mean
//! of 32 × 32 nearest reads of the faces over its footprint), then a 512² RGBP atlas of equirect pictures: six
//! "shiny" levels (the source read once a texel, its mipmap by the footprint) along the diagonal, and six rough
//! levels (GGX of specular powers 512, 128, 32, 8, 2 and 1, 1024 importance samples each, weighted by n·l) down the
//! left. A surface reads them by its gloss (`reflectionEnvPS`). This is the same atlas, made here once:
//!
//! - in game space: PlayCanvas looks its atlas up at `(-d.x, d.y, d.z)` of its world direction `d`, and its world
//!   is the game's mirrored in z, so texel direction `g` (game space) shows what PlayCanvas's atlas shows at
//!   `(-g.x, g.y, -g.z)`: the client looks up `g` itself (`lit.wgsl` `reflected_sky`);
//! - its texels RGBP as PlayCanvas writes them (`encodeRGBP`), read and filtered encoded, as it reads them;
//! - without the atlas' ambient rectangle, which the game never reads (its ambient is the harmonics).
//!
//! The file (`.sky`): gzip of an 8-byte magic `IDLLSKY1`, the header's length (u32, little endian), the header
//! (JSON: `version`, `size`, `encoding` "rgbp", `sh` the `.pcenv`'s harmonics as they are, `source`), then
//! `size`² RGBA texels, row 0 the top (v = 0: straight up in the equirect pictures).

use super::{Cube, PcEnv, dir_face, face_dir, read_pcenv};
use std::f64::consts::PI;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SKY_MAGIC: &[u8; 8] = b"IDLLSKY1";
/// The atlas' side (PlayCanvas's `generateAtlas` default, and `envAtlasPS`'s `atlasSize`).
pub const ATLAS: usize = 512;
/// The lighting source's face side (`generateLightingSource`'s default).
pub const SOURCE: usize = 128;
/// Its reads a texel (`numSamples: 1024`, a 32 × 32 grid).
const SOURCE_GRID: usize = 32;
/// The rough levels' samples (`numReflectionSamples`).
const REFLECTION_SAMPLES: usize = 1024;
/// The shiny levels (`calcLevels(256) - calcLevels(4)`).
pub const SHINY_LEVELS: usize = 6;

pub fn sky_path() -> PathBuf {
    crate::repo_root().join("web/public/assets/env/belfast_open_field.sky")
}

/// The sky file made from a `.pcenv`'s bytes (its faces decoded as PlayCanvas decodes them).
pub fn sky_file_from_pcenv(pcenv: &[u8], source: &str) -> Result<Vec<u8>, String> {
    let env = read_pcenv(pcenv)?;
    write_sky(&atlas(&env.cube), &env, source)
}

/// `cargo envconv --atlas [in.pcenv] [out.sky]`: the sky file again from the committed `.pcenv` (no download).
pub fn convert_pcenv(input: &Path, output: &Path) -> Result<usize, String> {
    let bytes = std::fs::read(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let name = input
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let out = sky_file_from_pcenv(&bytes, &name)?;
    std::fs::write(output, &out).map_err(|e| format!("{}: {e}", output.display()))?;
    Ok(out.len())
}

pub fn write_sky(atlas: &[[u8; 4]], env: &PcEnv, source: &str) -> Result<Vec<u8>, String> {
    let sh: Vec<f64> = env
        .sh
        .iter()
        .flatten()
        .map(|v| (v * 1e7).round() / 1e7)
        .collect();
    let header = serde_json::json!({ "version": 1, "size": ATLAS, "encoding": "rgbp", "sh": sh, "source": source });
    let header = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
    let mut raw = Vec::with_capacity(12 + header.len() + atlas.len() * 4);
    raw.extend_from_slice(SKY_MAGIC);
    raw.extend_from_slice(&(header.len() as u32).to_le_bytes());
    raw.extend_from_slice(&header);
    raw.extend_from_slice(bytemuck::cast_slice(atlas));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(&raw).map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

/// A sky file's atlas texels and harmonics.
pub fn read_sky(bytes: &[u8]) -> Result<(Vec<[u8; 4]>, Vec<f64>), String> {
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(bytes), &mut raw)
        .map_err(|e| format!(".sky: {e}"))?;
    if raw.len() < 12 || &raw[..8] != SKY_MAGIC {
        return Err(".sky: magic".into());
    }
    let len = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let header: serde_json::Value =
        serde_json::from_slice(raw.get(12..12 + len).ok_or(".sky: header")?)
            .map_err(|e| e.to_string())?;
    let sh = header["sh"]
        .as_array()
        .ok_or(".sky: sh")?
        .iter()
        .filter_map(|v| v.as_f64())
        .collect();
    let texels = raw.get(12 + len..).ok_or(".sky: texels")?;
    if texels.len() != ATLAS * ATLAS * 4 {
        return Err(".sky: texel data size".into());
    }
    Ok((bytemuck::cast_slice(texels).to_vec(), sh))
}

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(v: V3) -> V3 {
    let l = dot(v, v).sqrt();
    if l > 0.0 { mul(v, 1.0 / l) } else { v }
}

/// The lighting source: its mipmaps, largest first (128² down to 1², linear RGB).
pub struct Source {
    pub levels: Vec<Cube>,
}

impl Source {
    /// `textureSampleLevel` of the source: trilinear, and seamless (`seamless`).
    pub fn sample_lod(&self, d: V3, lod: f64) -> V3 {
        let lod = lod.clamp(0.0, (self.levels.len() - 1) as f64);
        let l0 = lod.floor() as usize;
        let f = lod - l0 as f64;
        let a = seamless(&self.levels[l0], d);
        if f == 0.0 {
            return a;
        }
        let b = seamless(&self.levels[(l0 + 1).min(self.levels.len() - 1)], d);
        add(mul(a, 1.0 - f), mul(b, f))
    }
}

/// A cube's bilinear read along `d` as WebGPU's cubes filter: across a face's edge the taps are the next face's
/// texels (each outside tap the texel its centre's direction meets). It matters on the small mipmaps, where the
/// edges are much of each face.
fn seamless(cube: &Cube, d: V3) -> V3 {
    let (face, s, t) = dir_face(d);
    let n = cube.size as f64;
    let (fx, fy) = ((s + 1.0) * 0.5 * n - 0.5, (t + 1.0) * 0.5 * n - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (wx, wy) = (fx - x0, fy - y0);
    let tap = |x: f64, y: f64| {
        if x >= 0.0 && y >= 0.0 && x < n && y < n {
            let c = cube.faces[face][y as usize * cube.size + x as usize];
            [c[0] as f64, c[1] as f64, c[2] as f64]
        } else {
            let st = |i: f64| (i + 0.5) / n * 2.0 - 1.0;
            nearest(cube, face_dir(face, st(x), st(y)))
        }
    };
    let top = add(mul(tap(x0, y0), 1.0 - wx), mul(tap(x0 + 1.0, y0), wx));
    let bottom = add(
        mul(tap(x0, y0 + 1.0), 1.0 - wx),
        mul(tap(x0 + 1.0, y0 + 1.0), wx),
    );
    add(mul(top, 1.0 - wy), mul(bottom, wy))
}

/// The nearest texel of `cube` along `d` (the source faces' `FILTER_NEAREST`).
fn nearest(cube: &Cube, d: V3) -> V3 {
    let (face, s, t) = dir_face(d);
    let n = cube.size;
    let at = |c: f64| (((c + 1.0) * 0.5 * n as f64).floor() as usize).min(n - 1);
    let c = cube.faces[face][at(t) * n + at(s)];
    [c[0] as f64, c[1] as f64, c[2] as f64]
}

/// Face `face`'s texel (x, y) direction (`getDirectionCubemap` at its centre), of a face `n` texels wide.
fn texel_dir(face: usize, n: usize, x: usize, y: usize) -> V3 {
    let st = |i: usize| (i as f64 + 0.5) / n as f64 * 2.0 - 1.0;
    face_dir(face, st(x), st(y))
}

/// Runs `f` over `rows` rows on every core, a row at a time; the rows' outputs in order.
fn par_rows<T: Send>(rows: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, T)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let r = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if r >= rows {
                            return mine;
                        }
                        mine.push((r, f(r)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a worker"))
            .collect()
    });
    out.sort_by_key(|(r, _)| *r);
    out.into_iter().map(|(_, t)| t).collect()
}

/// `generateLightingSource(faces)`: each texel the mean of a 32 × 32 grid of nearest reads over its footprint
/// (`reproject`: the direction plus its screen derivatives times (u / 32 − 0.5), within each 2 × 2 quad as the GPU
/// takes them), then mipmaps of 2 × 2 means.
pub fn lighting_source(faces: &Cube) -> Source {
    let n = SOURCE;
    let grid = SOURCE_GRID as f64;
    let rows = par_rows(6 * n, |row| {
        let (face, y) = (row / n, row % n);
        (0..n)
            .map(|x| source_texel(faces, face, x, y, grid))
            .collect::<Vec<_>>()
    });
    let mut level = Cube {
        size: n,
        faces: Default::default(),
    };
    for (row, texels) in rows.into_iter().enumerate() {
        level.faces[row / n].extend(texels);
    }
    let mut levels = vec![level];
    while levels.last().map_or(0, |c| c.size) > 1 {
        let up = levels.last().expect("a level");
        let m = up.size / 2;
        let mut down = Cube {
            size: m,
            faces: Default::default(),
        };
        for (f, face) in down.faces.iter_mut().enumerate() {
            let at = |x: usize, y: usize| up.faces[f][y * up.size + x];
            for y in 0..m {
                for x in 0..m {
                    let q = [
                        at(2 * x, 2 * y),
                        at(2 * x + 1, 2 * y),
                        at(2 * x, 2 * y + 1),
                        at(2 * x + 1, 2 * y + 1),
                    ];
                    face.push(std::array::from_fn(|c| {
                        (q[0][c] + q[1][c] + q[2][c] + q[3][c]) * 0.25
                    }));
                }
            }
        }
        levels.push(down);
    }
    Source { levels }
}

fn source_texel(faces: &Cube, face: usize, x: usize, y: usize, grid: f64) -> [f32; 3] {
    let n = SOURCE;
    let t = texel_dir(face, n, x, y);
    let (xb, yb) = (x & !1, y & !1);
    let tu = sub(texel_dir(face, n, xb + 1, y), texel_dir(face, n, xb, y));
    let tv = sub(texel_dir(face, n, x, yb + 1), texel_dir(face, n, x, yb));
    let mut sum = [0.0; 3];
    for u in 0..SOURCE_GRID {
        for v in 0..SOURCE_GRID {
            let d = add(
                t,
                add(
                    mul(tu, u as f64 / grid - 0.5),
                    mul(tv, v as f64 / grid - 0.5),
                ),
            );
            sum = add(sum, nearest(faces, unit(d)));
        }
    }
    let k = 1.0 / (grid * grid);
    [
        (sum[0] * k) as f32,
        (sum[1] * k) as f32,
        (sum[2] * k) as f32,
    ]
}

/// `random.radicalInverse`: the bits of `i` reversed, over 2³².
pub fn radical_inverse(i: u32) -> f64 {
    i.reverse_bits() as f64 * 2.328_306_436_538_696_3e-10
}

/// `requiredSamplesGGX`: how many samples to draw for `samples` that reflect above the surface.
fn required_ggx(samples: usize, power: u32) -> usize {
    let row: &[(u32, usize)] = match samples {
        16 => &[(2, 26), (8, 20), (32, 17), (128, 16), (512, 16)],
        32 => &[(2, 53), (8, 40), (32, 34), (128, 32), (512, 32)],
        128 => &[(2, 214), (8, 163), (32, 139), (128, 130), (512, 128)],
        1024 => &[(2, 1722), (8, 1310), (32, 1114), (128, 1041), (512, 1025)],
        _ => &[],
    };
    row.iter()
        .find(|(p, _)| *p == power)
        .map_or(samples, |(_, n)| *n)
}

/// `packFloat32ToRGBA8` then the shader's `dot(texel, unpackFloat)`: a sample table's value as the GPU reads it.
fn packed(value: f64) -> f64 {
    let bytes = if value <= 0.0 {
        [0u8; 4]
    } else if value >= 1.0 {
        [255, 0, 0, 0]
    } else {
        let (mut x, mut y, mut z) = (value % 1.0, (255.0 * value) % 1.0, (65025.0 * value) % 1.0);
        let w = (16_581_375.0 * value) % 1.0;
        x -= y / 255.0;
        y -= z / 255.0;
        z -= w / 255.0;
        let b = |v: f64| (v * 256.0).floor().min(255.0) as u8;
        [b(x), b(y), b(z), b(w)]
    };
    let f = |i: usize| bytes[i] as f64 / 255.0;
    f(0) + f(1) / 255.0 + f(2) / 65025.0 + f(3) / 16_581_375.0
}

/// `generateGGXSamples(samples, power, source texels)` as the shader unpacks them: `(l, mip level)` each, the
/// padding's zero entries included (they weigh nothing).
pub fn ggx_samples(samples: usize, power: u32, source_texels: usize) -> Vec<(V3, f64)> {
    let per_sample = source_texels as f64 / samples as f64;
    let roughness = 1.0 - (power as f64).log2() / 11.0;
    let a = roughness * roughness;
    let required = required_ggx(samples, power);
    let mut out = Vec::with_capacity(samples);
    for i in 0..required {
        let (x, y) = (i as f64 / required as f64, radical_inverse(i as u32));
        let phi = y * 2.0 * PI;
        let cos_t = ((1.0 - x) / (1.0 + (a * a - 1.0) * x)).sqrt();
        let sin_t = (1.0 - cos_t * cos_t).sqrt();
        let h = unit([phi.cos() * sin_t, phi.sin() * sin_t, cos_t]);
        let noh = h[2];
        let l = sub(mul(h, 2.0 * noh), [0.0, 0.0, 1.0]);
        if l[2] > 0.0 {
            // D_GGX(min(1, NoH), a) / 4 + 1e-3
            let nh = noh.min(1.0);
            let k = a / (1.0 - nh * nh + (nh * a) * (nh * a));
            let pdf = k * k / PI / 4.0 + 1e-3;
            out.push((l, 0.5 * (per_sample / pdf).log2()));
        }
    }
    out.resize(samples.max(out.len()), ([0.0; 3], 0.0));
    out.truncate(samples);
    out.into_iter()
        .map(|(l, mip)| {
            let l = l.map(|c| packed(c * 0.5 + 0.5) * 2.0 - 1.0);
            (l, packed(mip / 8.0) * 8.0)
        })
        .collect()
}

/// `matrixFromVectorSlow(n)`: the frame round `n` (x, y, n).
fn frame_of(n: V3) -> [V3; 3] {
    let up = if n[1].abs() > 1e-7 {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, if n[1] > 0.0 { 1.0 } else { -1.0 }]
    };
    let x = unit(cross(up, n));
    [x, cross(n, x), n]
}

/// `prefilterSamples`: the samples round `n`, weighted by their n·l.
fn prefiltered(source: &Source, n: V3, samples: &[(V3, f64)]) -> V3 {
    let [bx, by, bz] = frame_of(n);
    let mut sum = [0.0; 3];
    let mut weight = 0.0;
    for &(l, mip) in samples {
        if l[2] <= 0.0 {
            continue;
        }
        let d = add(add(mul(bx, l[0]), mul(by, l[1])), mul(bz, l[2]));
        sum = add(sum, mul(source.sample_lod(d, mip), l[2]));
        weight += l[2];
    }
    mul(sum, 1.0 / weight)
}

/// `encodeRGBP`, as an 8-bit target stores it.
pub fn to_rgbp(c: V3) -> [u8; 4] {
    let g = c.map(|v| v.max(0.0).sqrt());
    let max = g[0].max(g[1]).max(g[2]).clamp(1.0, 8.0);
    let v = ((1.0 - (max - 1.0) / 7.0) * 255.0).ceil() / 255.0;
    let q = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let s = 1.0 / (-v * 7.0 + 8.0);
    [q(g[0] * s), q(g[1] * s), q(g[2] * s), q(v)]
}

/// `decodeRGBP`.
pub fn from_rgbp(p: [u8; 4]) -> V3 {
    let a = p[3] as f64 / 255.0;
    let k = -a * 7.0 + 8.0;
    [0, 1, 2].map(|i| (p[i] as f64 / 255.0 * k).powi(2))
}

/// `toSphericalUv`'s inverse: the direction (game space) at equirect (u, v), v = 0 straight up.
pub fn uv_dir(u: f64, v: f64) -> V3 {
    let (ang, lat) = ((u - 0.5) * 2.0 * PI, (0.5 - v) * PI);
    [lat.cos() * ang.sin(), lat.sin(), lat.cos() * ang.cos()]
}

/// What PlayCanvas's atlas shows at game direction `g`: its source read at `(-g.x, g.y, -g.z)` (see the module docs).
fn source_dir(g: V3) -> V3 {
    [-g[0], g[1], -g[2]]
}

/// An atlas rectangle (texels: x, y, width, height); its pictures leave a texel round them for the seam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    /// The equirect (u, v) of texel (px, py) inside it (`reprojectVS`'s `uvMod` with one seam texel).
    pub fn uv(&self, px: usize, py: usize) -> (f64, f64) {
        let inner = |p: usize, o: usize, len: usize| (p as f64 - o as f64 - 0.5) / (len - 2) as f64;
        (inner(px, self.x, self.w), inner(py, self.y, self.h))
    }
}

/// The shiny levels' rectangles (`mapShinyUv`), then the rough ones' (`mapRoughnessUv`, levels 1 to 6).
pub fn rects() -> (Vec<Rect>, Vec<Rect>) {
    let (mut shiny, mut rough) = (Vec::new(), Vec::new());
    let mut r = Rect {
        x: 0,
        y: 0,
        w: ATLAS,
        h: ATLAS / 2,
    };
    for _ in 0..SHINY_LEVELS {
        shiny.push(r);
        r = Rect {
            x: r.x + r.h,
            y: r.y + r.h,
            w: (r.w / 2).max(1),
            h: (r.h / 2).max(1),
        };
    }
    let mut r = Rect {
        x: 0,
        y: ATLAS / 2,
        w: ATLAS / 2,
        h: ATLAS / 4,
    };
    for _ in 1..7 {
        rough.push(r);
        r = Rect {
            x: 0,
            y: r.y + r.h,
            w: (r.w / 2).max(1),
            h: (r.h / 2).max(1),
        };
    }
    (shiny, rough)
}

/// The specular power of rough level `i` (1 to 6: 512, 128, 32, 8, 2, 1).
pub fn rough_power(i: usize) -> u32 {
    (2048u32 >> (i * 2)).max(1)
}

/// `e`'s coordinates (s, t) on cube face `face` (the plane through it: `dir_face`'s, whichever axis is largest).
fn face_st(face: usize, e: V3) -> (f64, f64) {
    let [x, y, z] = e;
    match face {
        0 => (-z / x, -y / x),
        1 => (-z / x, y / x),
        2 => (x / y, z / y),
        3 => (-x / y, z / y),
        4 => (x / z, -y / z),
        _ => (x / z, y / z),
    }
}

/// The level the GPU reads a cube at for `d`, whose neighbours across and down the target are `dx`, `dy`: the
/// larger step of the face coordinates in source texels, on `d`'s face.
fn implicit_lod(d: V3, dx: V3, dy: V3) -> f64 {
    let (face, s, t) = dir_face(d);
    let step = |e: V3| {
        let (es, et) = face_st(face, e);
        ((es - s).powi(2) + (et - t).powi(2)).sqrt() * SOURCE as f64 / 2.0
    };
    step(dx).max(step(dy)).max(1e-12).log2()
}

/// The atlas (RGBP texels, row 0 the top) of a `.pcenv`'s decoded faces.
pub fn atlas(faces: &Cube) -> Vec<[u8; 4]> {
    let source = lighting_source(faces);
    atlas_of(&source)
}

/// The atlas of a lighting source.
pub fn atlas_of(source: &Source) -> Vec<[u8; 4]> {
    let mut out = vec![[0u8; 4]; ATLAS * ATLAS];
    let (shiny, rough) = rects();
    let texels = 6 * SOURCE * SOURCE;
    let tables: Vec<_> = (1..7)
        .map(|i| ggx_samples(REFLECTION_SAMPLES, rough_power(i), texels))
        .collect();
    let mut jobs: Vec<(Rect, Option<usize>)> = shiny.into_iter().map(|r| (r, None)).collect();
    jobs.extend(rough.into_iter().enumerate().map(|(i, r)| (r, Some(i))));
    for (rect, table) in jobs {
        let rows = par_rows(rect.h, |row| {
            let py = rect.y + row;
            (rect.x..rect.x + rect.w)
                .map(|px| texel(source, rect, px, py, table.map(|t| tables[t].as_slice())))
                .collect::<Vec<_>>()
        });
        for (row, texels) in rows.into_iter().enumerate() {
            let at = (rect.y + row) * ATLAS + rect.x;
            out[at..at + rect.w].copy_from_slice(&texels);
        }
    }
    out
}

/// One atlas texel: a shiny level's (`samples` None) or a rough level's.
pub fn texel(
    source: &Source,
    rect: Rect,
    px: usize,
    py: usize,
    samples: Option<&[(V3, f64)]>,
) -> [u8; 4] {
    let dir = |px: usize, py: usize| {
        let (u, v) = rect.uv(px, py);
        source_dir(uv_dir(u, v))
    };
    let d = dir(px, py);
    let c = match samples {
        Some(samples) => prefiltered(source, d, samples),
        None => {
            // (The quad's derivatives, as for the source's footprint.)
            let (xb, yb) = (px & !1, py & !1);
            let dx = add(d, sub(dir(xb + 1, py), dir(xb, py)));
            let dy = add(d, sub(dir(px, yb + 1), dir(px, yb)));
            source.sample_lod(d, implicit_lod(d, dx, dy))
        }
    };
    to_rgbp(c)
}

#[cfg(test)]
mod tests;
