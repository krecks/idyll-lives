//! The trees' impostor cards (RUST-PLAN.md 2.2 "Impostors", R-15): each tree model's pictures baked on the CPU from
//! its template, in the layout `wgsl/impostor.wgsl` reads (H-06's contract): one 1024² layer, four bands from the top
//! (the colour by day, by night, the normals, the surface), each `COLUMNS` sides × `ROWS` heights of `TILE`² tiles.
//!
//! The port of `pc/impostors.ts`'s bake as a rasteriser: the template's triangles drawn orthographically from each
//! side and height (the TS drew them with the game's shaders in the diag views and read them back), with what those
//! views show worked out per vertex as `wgsl/surface.wgsl` and `lib/plants.wgsl` do it (the leaves' tint at the hash's
//! 0, by day and by night; a map's colour its mean, its smallest level). Framed as the TS's `fit`, bled into the
//! clear texels, mipmapped and written as BC7 (mode 6) for the maps' big array: no readback, no pipeline, no file.

use crate::lot::{Kind, Part, Surface};

/// Sides round the tree, heights (rad over the horizon), a tile's texels, the bands (`impostor.wgsl`; `IMPOSTOR`).
pub const COLUMNS: usize = 8;
pub const ROWS: usize = 2;
pub const ELEVATIONS: [f32; ROWS] = [0.6, 0.95];
pub const TILE: usize = 128;
pub const BANDS: usize = 4;
/// The layer's side: `COLUMNS` tiles across, `ROWS` × `BANDS` down.
pub const SIDE: usize = TILE * COLUMNS;
/// The picture's margin round the tree's outline; a first framing that needs less than `FRAMED` of its card is drawn
/// again framed to it; edges bled this far (texels) into the clear ones (`impostors.ts`).
const MARGIN: f32 = 1.06;
const FRAMED: f32 = 0.85;
const BLEED: usize = 4;
/// Samples a texel a side (the bake's anti-aliasing: a texel's opacity is its share of covered samples).
const SUPER: usize = 2;

/// `LEAVES` (`lib/plants.wgsl`).
const LEAF_WARM: [f32; 3] = [1.14, 1.04, 0.76];
const LEAF_VALUE: [f32; 2] = [0.86, 1.1];
const LEAF_TOP: [f32; 3] = [1.42, 1.38, 1.1];
const LEAF_UNDER: f32 = 0.8;
const LEAF_FACING: [f32; 2] = [-0.5, 0.9];
const LEAF_PETAL: [f32; 2] = [0.3, 0.7];
const LEAF_NEEDLE: [f32; 2] = [0.24, 0.36];
const LEAF_NEEDLES: f32 = 0.75;
const LEAF_NIGHT: f32 = 1.2;
const LEAF_PETAL_NIGHT: f32 = 0.85;

/// A model's card: half its side (m) and its middle's height (m) in the model's space, and the layer's levels as
/// BC7 blocks, the largest first.
pub struct Card {
    pub half: f32,
    pub middle: f32,
    pub levels: Vec<Vec<u8>>,
}

/// What a material slot shows the bake: its colour (linear, the entry's times its albedo map's mean), occlusion,
/// glossiness.
#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub colour: [f32; 3],
    pub ao: f32,
    pub gloss: f32,
}

impl Finish {
    /// `s` with its maps' means (`mean`: a map's mean RGBA, None: unknown, taken as white).
    pub fn of(s: &Surface, mean: &dyn Fn(&str) -> Option<[f32; 4]>) -> Finish {
        let map = |name: &Option<String>| name.as_deref().and_then(mean).unwrap_or([1.0; 4]);
        let albedo = map(&s.albedo);
        let arm = if s.arm.is_some() { map(&s.arm) } else { [1.0; 4] };
        Finish {
            colour: std::array::from_fn(|k| albedo[k].powf(2.2) * s.colour[k]),
            ao: arm[0],
            gloss: 1.0 - s.roughness * arm[1],
        }
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `lib/plants.wgsl` `leaf_tinted` at the hash's 0 (`LEAF_BAKED`): a vertex colour (sRGB, 0..1) and its normal's
/// height, by `daylight`; linear, and the leaf's share (what of its tree's tint it takes: the card's surface blue).
pub fn leaf_tinted(stored: [f32; 3], up: f32, daylight: f32) -> ([f32; 3], f32) {
    let c = stored.map(|x| x.max(0.0).powf(2.2));
    let leaf = 1.0 - smoothstep(LEAF_PETAL[0], LEAF_PETAL[1], c[0].max(c[1]).max(c[2]));
    let baked = LEAF_WARM.map(|w| w * LEAF_VALUE[0]);
    let up = smoothstep(LEAF_FACING[0], LEAF_FACING[1], up);
    let needle = smoothstep(LEAF_NEEDLE[0], LEAF_NEEDLE[1], c[2] / c[1].max(0.0001));
    let mut rgb = [0.0; 3];
    for k in 0..3 {
        let tint = 1.0 + (baked[k] - 1.0) * leaf;
        let top = LEAF_NIGHT + (LEAF_TOP[k] - LEAF_NIGHT) * daylight;
        let side = 1.0 + (top - 1.0) * leaf * (1.0 - LEAF_NEEDLES * needle);
        rgb[k] = c[k] * (tint * (LEAF_UNDER + (side - LEAF_UNDER) * up)).powf(2.2);
    }
    let grey = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let to_grey = (1.0 - leaf) * (1.0 - daylight) * LEAF_PETAL_NIGHT;
    // (Clamped and stored as the vertex stage stores it, then decoded again.)
    (rgb.map(|x| (x + (grey - x) * to_grey).clamp(0.0, 1.0)), leaf)
}

/// A vertex as the bake sees it: where it is, its normal, its colour by day and by night (linear albedo), its
/// surface (occlusion, glossiness, leaf share).
struct Point {
    p: [f32; 3],
    n: [f32; 3],
    day: [f32; 3],
    night: [f32; 3],
    surface: [f32; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    a.map(|x| x / l)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The eye's way from the tree for column `k` at height `e`, and the picture's right and up (`impostor.wgsl` `vs`).
fn view(k: usize, e: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let a = std::f32::consts::TAU * k as f32 / COLUMNS as f32;
    let f = [e.cos() * a.cos(), e.sin(), e.cos() * a.sin()];
    let right = unit(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    (f, right, up)
}

/// The points of `parts` (a tree's template; its slots' `finishes`).
fn points<'a>(parts: &'a [Part], finishes: &[Finish]) -> Vec<(Vec<Point>, &'a [u32])> {
    parts
        .iter()
        .filter(|p| !p.indices.is_empty())
        .map(|part| {
            let leaves = matches!(part.kind, Kind::Foliage | Kind::Leaves);
            let points = part
                .vertices
                .iter()
                .map(|v| {
                    let n = unit(v.normal.map(|x| f32::from(x) / 32767.0));
                    let f = finishes.get(usize::from(v.slot)).copied().unwrap_or(Finish {
                        colour: [1.0; 3],
                        ao: 1.0,
                        gloss: 0.1,
                    });
                    let stored = [0, 1, 2].map(|k| f32::from(v.colour[k]) / 255.0);
                    let (day, night, leaf) = if leaves {
                        let (d, leaf) = leaf_tinted(stored, n[1], 1.0);
                        (d, leaf_tinted(stored, n[1], 0.0).0, leaf)
                    } else {
                        let c = stored.map(|x| x.powf(2.2));
                        (c, c, 0.0)
                    };
                    let tone = |c: [f32; 3]| std::array::from_fn(|k| c[k] * f.colour[k]);
                    Point {
                        p: v.position,
                        n,
                        day: tone(day),
                        night: tone(night),
                        surface: [f.ao, f.gloss, leaf],
                    }
                })
                .collect();
            (points, &part.indices[..])
        })
        .collect()
}

/// The middle's height and half the card for `parts`, framed as the TS frames it: first the box seen from any side
/// at either height, then (if that leaves more than `1 - FRAMED` of the card clear) the outline its vertices make
/// in the pictures.
fn framing(parts: &[(Vec<Point>, &[u32])]) -> Option<(f32, f32)> {
    let all = || parts.iter().flat_map(|(p, _)| p.iter().map(|q| q.p));
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in all() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if !lo[0].is_finite() {
        return None;
    }
    let centre = (lo[1] + hi[1]) / 2.0;
    let tall = ((hi[1] - lo[1]) / 2.0).max(0.25);
    let radius = (-lo[0]).max(hi[0]).hypot((-lo[2]).max(hi[2])).max(0.25);
    let loose = ELEVATIONS
        .iter()
        .fold(radius, |m, &e| m.max(tall * e.cos() + radius * e.sin()))
        * MARGIN;
    // Each height's outline across its sides (m round the middle): top and bottom, and across.
    let mut drop = 0.0;
    let mut reach = 0f32;
    for &e in &ELEVATIONS {
        let (mut top, mut bottom, mut across) = (f32::NEG_INFINITY, f32::INFINITY, 0f32);
        for k in 0..COLUMNS {
            let (_, right, up) = view(k, e);
            for p in all() {
                let q = [p[0], p[1] - centre, p[2]];
                top = top.max(dot(q, up));
                bottom = bottom.min(dot(q, up));
                across = across.max(dot(q, right).abs());
            }
        }
        drop += (top + bottom) / 2.0 / e.cos() / ROWS as f32;
        reach = reach.max(((top - bottom) / 2.0).max(across));
    }
    let framed = reach * MARGIN;
    Some(if framed < loose * FRAMED {
        (centre + drop, framed)
    } else {
        (centre, loose)
    })
}

/// A view's samples: the nearest point's depth along the eye's way and its five values.
struct Samples {
    depth: Vec<f32>,
    values: Vec<[[f32; 3]; 4]>,
}

/// `parts` drawn from column `k`, height `e` into `SUPER`·`TILE`² samples round (0, `middle`, 0), `half` m to a side.
fn draw(parts: &[(Vec<Point>, &[u32])], k: usize, e: f32, middle: f32, half: f32) -> Samples {
    let n = TILE * SUPER;
    let (f, right, up) = view(k, e);
    let mut s = Samples {
        depth: vec![f32::NEG_INFINITY; n * n],
        values: vec![[[0.0; 3]; 4]; n * n],
    };
    let scale = n as f32 / (2.0 * half);
    for (points, indices) in parts {
        let at: Vec<[f32; 3]> = points
            .iter()
            .map(|q| {
                let c = [q.p[0], q.p[1] - middle, q.p[2]];
                [
                    (dot(c, right) + half) * scale,
                    (half - dot(c, up)) * scale,
                    dot(q.p, f),
                ]
            })
            .collect();
        for t in indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
            let (pa, pb, pc) = (at[a], at[b], at[c]);
            let area = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
            if area.abs() < 1e-12 {
                continue;
            }
            let x0 = pa[0].min(pb[0]).min(pc[0]).floor().max(0.0) as usize;
            let x1 = (pa[0].max(pb[0]).max(pc[0]).ceil() as usize).min(n);
            let y0 = pa[1].min(pb[1]).min(pc[1]).floor().max(0.0) as usize;
            let y1 = (pa[1].max(pb[1]).max(pc[1]).ceil() as usize).min(n);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((pb[0] - px) * (pc[1] - py) - (pb[1] - py) * (pc[0] - px)) / area;
                    let w1 = ((pc[0] - px) * (pa[1] - py) - (pc[1] - py) * (pa[0] - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let depth = w0 * pa[2] + w1 * pb[2] + w2 * pc[2];
                    let i = y * n + x;
                    if depth <= s.depth[i] {
                        continue;
                    }
                    s.depth[i] = depth;
                    let mix = |g: &dyn Fn(&Point) -> [f32; 3]| -> [f32; 3] {
                        let (ga, gb, gc) = (g(&points[a]), g(&points[b]), g(&points[c]));
                        std::array::from_fn(|k| w0 * ga[k] + w1 * gb[k] + w2 * gc[k])
                    };
                    // The normal across the picture, turned to the eye (leaves are seen from either side).
                    let mut nn = unit(mix(&|q| q.n));
                    if dot(nn, f) < 0.0 {
                        nn = nn.map(|x| -x);
                    }
                    let packed = [dot(nn, right), dot(nn, up), dot(nn, f)];
                    s.values[i] = [
                        mix(&|q| q.day),
                        mix(&|q| q.night),
                        packed.map(|x| x * 0.5 + 0.5),
                        mix(&|q| q.surface),
                    ];
                }
            }
        }
    }
    s
}

fn encode(linear: f32) -> f32 {
    linear.max(0.0).powf(1.0 / 2.2)
}

/// The layer's texels (RGBA8, `SIDE`², rows from the top) of `parts` with slots' `finishes`; the card's middle and
/// half. None: nothing to draw.
pub fn pictures(parts: &[Part], finishes: &[Finish]) -> Option<(Vec<u8>, f32, f32)> {
    let parts = points(parts, finishes);
    let (middle, half) = framing(&parts)?;
    let mut out = vec![0u8; SIDE * SIDE * 4];
    let band_rows = TILE * ROWS;
    let n = TILE * SUPER;
    for (row, &e) in ELEVATIONS.iter().enumerate() {
        for k in 0..COLUMNS {
            let s = draw(&parts, k, e, middle, half);
            for ty in 0..TILE {
                for tx in 0..TILE {
                    let (mut covered, mut sum) = (0usize, [[0f32; 3]; 4]);
                    for sy in 0..SUPER {
                        for sx in 0..SUPER {
                            let i = (ty * SUPER + sy) * n + tx * SUPER + sx;
                            if s.depth[i] > f32::NEG_INFINITY {
                                covered += 1;
                                for (b, v) in sum.iter_mut().zip(&s.values[i]) {
                                    for c in 0..3 {
                                        b[c] += v[c];
                                    }
                                }
                            }
                        }
                    }
                    if covered == 0 {
                        continue;
                    }
                    let alpha = (covered * 255 / (SUPER * SUPER)) as u8;
                    for (band, v) in sum.iter().enumerate() {
                        let mean = v.map(|x| x / covered as f32);
                        // (The colours stored sRGB-encoded, as every map: the card decodes them by pow 2.2.)
                        let stored = if band < 2 { mean.map(encode) } else { mean };
                        let y = band * band_rows + row * TILE + ty;
                        let at = (y * SIDE + k * TILE + tx) * 4;
                        for c in 0..3 {
                            out[at + c] = (stored[c].clamp(0.0, 1.0) * 255.0).round() as u8;
                        }
                        out[at + 3] = alpha;
                    }
                }
            }
        }
    }
    bleed(&mut out);
    Some((out, middle, half))
}

/// The clear texels next to drawn ones take their neighbours' colour, `BLEED` texels out (so filtering at the
/// outline reads no black); their opacity stays 0.
fn bleed(texels: &mut [u8]) {
    let mut known: Vec<bool> = texels.as_chunks::<4>().0.iter().map(|t| t[3] > 0).collect();
    for _ in 0..BLEED {
        let mut next = known.clone();
        let mut fill = Vec::new();
        for y in 0..SIDE {
            for x in 0..SIDE {
                if known[y * SIDE + x] {
                    continue;
                }
                let (mut sum, mut count) = ([0u32; 3], 0u32);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= SIDE as i32 || ny >= SIDE as i32 {
                        continue;
                    }
                    let j = ny as usize * SIDE + nx as usize;
                    if known[j] {
                        for c in 0..3 {
                            sum[c] += u32::from(texels[j * 4 + c]);
                        }
                        count += 1;
                    }
                }
                if count > 0 {
                    fill.push((y * SIDE + x, sum.map(|s| (s / count) as u8)));
                    next[y * SIDE + x] = true;
                }
            }
        }
        for (i, c) in fill {
            texels[i * 4..i * 4 + 3].copy_from_slice(&c);
        }
        known = next;
    }
}

/// The levels of a square RGBA8 picture `side` texels across, down to one: each texel the mean of four, its colour
/// weighted by their opacity (where any has some).
pub fn mipmaps(texels: Vec<u8>, side: usize) -> Vec<(usize, Vec<u8>)> {
    let mut levels = vec![(side, texels)];
    while levels.last().expect("one").0 > 1 {
        let (s, prev) = levels.last().expect("one");
        let h = s / 2;
        let mut next = vec![0u8; h * h * 4];
        for y in 0..h {
            for x in 0..h {
                let mut rgb = [0u32; 3];
                let (mut plain, mut a) = ([0u32; 3], 0u32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let t = &prev[((y * 2 + dy) * s + x * 2 + dx) * 4..][..4];
                    let w = u32::from(t[3]);
                    for c in 0..3 {
                        rgb[c] += u32::from(t[c]) * w;
                        plain[c] += u32::from(t[c]);
                    }
                    a += w;
                }
                let at = (y * h + x) * 4;
                for c in 0..3 {
                    next[at + c] = rgb[c].checked_div(a).unwrap_or(plain[c] / 4) as u8;
                }
                next[at + 3] = (a / 4) as u8;
            }
        }
        levels.push((h, next));
    }
    levels
}

/// BC7 mode 6's weights for its 4-bit indices.
const WEIGHTS: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// A 4 × 4 block of RGBA8 texels as BC7 mode 6 (one subset, 7-bit endpoints with a bit each, 4-bit indices):
/// endpoints at the ends of the texels along their principal axis, each texel the nearest weight along the line.
pub fn bc7_block(px: &[[u8; 4]; 16]) -> [u8; 16] {
    let f = px.map(|p| p.map(f32::from));
    let mean: [f32; 4] = std::array::from_fn(|c| f.iter().map(|p| p[c]).sum::<f32>() / 16.0);
    // The principal axis by a few rounds of power iteration on the covariance (from the widest channel's way).
    let mut cov = [[0f32; 4]; 4];
    for p in &f {
        for a in 0..4 {
            for b in 0..4 {
                cov[a][b] += (p[a] - mean[a]) * (p[b] - mean[b]);
            }
        }
    }
    let widest = (0..4).max_by(|&a, &b| cov[a][a].total_cmp(&cov[b][b])).expect("4");
    let mut axis = [0f32; 4];
    axis[widest] = 1.0;
    for _ in 0..8 {
        let next: [f32; 4] = std::array::from_fn(|a| (0..4).map(|b| cov[a][b] * axis[b]).sum());
        let len = next.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-6 {
            break;
        }
        axis = next.map(|x| x / len);
    }
    let along = |p: &[f32; 4]| (0..4).map(|c| (p[c] - mean[c]) * axis[c]).sum::<f32>();
    let (t0, t1) = f.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| {
        let t = along(p);
        (a.min(t), b.max(t))
    });
    let end = |t: f32| -> [u8; 4] { std::array::from_fn(|c| (mean[c] + axis[c] * t).round().clamp(0.0, 255.0) as u8) };
    let (lo, hi) = (end(t0), end(t1));
    // Each endpoint: 7 bits a channel and a shared low bit, whichever bit is nearer.
    let quantise = |e: [u8; 4]| -> ([u32; 4], u32) {
        let mut best = ([0u32; 4], 0u32, u32::MAX);
        for p in 0..2u32 {
            let q = e.map(|v| ((i32::from(v) - p as i32 + 1) / 2).clamp(0, 127) as u32);
            let err: u32 = (0..4)
                .map(|c| (((q[c] << 1) | p) as i32 - i32::from(e[c])).unsigned_abs().pow(2))
                .sum();
            if err < best.2 {
                best = (q, p, err);
            }
        }
        (best.0, best.1)
    };
    let (mut q0, mut p0) = quantise(lo);
    let (mut q1, mut p1) = quantise(hi);
    let full = |q: [u32; 4], p: u32| q.map(|c| (c << 1) | p);
    let (e0, e1) = (full(q0, p0), full(q1, p1));
    let d: [i32; 4] = std::array::from_fn(|c| e1[c] as i32 - e0[c] as i32);
    let len: i32 = d.iter().map(|x| x * x).sum();
    let mut idx: [u32; 16] = px.map(|p| {
        if len == 0 {
            return 0;
        }
        let t: i32 = (0..4).map(|c| (i32::from(p[c]) - e0[c] as i32) * d[c]).sum();
        let t = (t as f32 / len as f32 * 64.0).clamp(0.0, 64.0);
        (0..16)
            .min_by_key(|&i| (WEIGHTS[i] as f32 - t).abs().to_bits())
            .expect("16") as u32
    });
    // (The first texel's index has an implied top bit of 0: the endpoints swapped where it would be 1.)
    if idx[0] >= 8 {
        (q0, q1) = (q1, q0);
        (p0, p1) = (p1, p0);
        idx = idx.map(|i| 15 - i);
    }
    let mut bits: u128 = 1 << 6;
    let mut at = 7;
    let mut put = |v: u32, n: u32, bits: &mut u128| {
        *bits |= u128::from(v) << at;
        at += n;
    };
    for c in 0..4 {
        put(q0[c], 7, &mut bits);
        put(q1[c], 7, &mut bits);
    }
    put(p0, 1, &mut bits);
    put(p1, 1, &mut bits);
    for (k, &i) in idx.iter().enumerate() {
        put(i, if k == 0 { 3 } else { 4 }, &mut bits);
    }
    bits.to_le_bytes()
}

/// The levels of a square RGBA8 picture as BC7 blocks (a level under 4 texels fills its block by repeating).
pub fn bc7_levels(levels: &[(usize, Vec<u8>)]) -> Vec<Vec<u8>> {
    levels
        .iter()
        .map(|(side, texels)| {
            let blocks = side.div_ceil(4);
            let mut out = Vec::with_capacity(blocks * blocks * 16);
            for by in 0..blocks {
                for bx in 0..blocks {
                    let px: [[u8; 4]; 16] = std::array::from_fn(|k| {
                        let (x, y) = ((bx * 4 + k % 4) % side, (by * 4 + k / 4) % side);
                        let t = &texels[(y * side + x) * 4..][..4];
                        [t[0], t[1], t[2], t[3]]
                    });
                    out.extend_from_slice(&bc7_block(&px));
                }
            }
            out
        })
        .collect()
}

/// The first texel of a BC7 block in modes 5 or 6 (what `cargo assets` and `bc7_block` write; None for the others).
pub fn bc7_texel(block: &[u8]) -> Option<[u8; 4]> {
    let v = u128::from_le_bytes(block.get(..16)?.try_into().ok()?);
    let mode = (0..8).find(|&m| v >> m & 1 == 1)?;
    let mut at = mode + 1;
    let mut take = |n: u32| {
        let x = (v >> at) as u32 & ((1u32 << n) - 1);
        at += n;
        x
    };
    let mix = |a: u32, b: u32, w: u32| ((64 - w) * a + w * b + 32) >> 6;
    match mode {
        6 => {
            let c: Vec<[u32; 2]> = (0..4).map(|_| [take(7), take(7)]).collect();
            let p = [take(1), take(1)];
            let i = take(3);
            let e = |k: usize| c.iter().map(|ch| (ch[k] << 1) | p[k]).collect::<Vec<_>>();
            let (e0, e1) = (e(0), e(1));
            Some(std::array::from_fn(|ch| mix(e0[ch], e1[ch], WEIGHTS[i as usize]) as u8))
        }
        5 => {
            let rotation = take(2);
            let c: Vec<[u32; 2]> = (0..3).map(|_| [take(7), take(7)]).collect();
            let a = [take(8), take(8)];
            let ci = take(1);
            for _ in 1..16 {
                take(2);
            }
            let ai = take(1);
            const W2: [u32; 4] = [0, 21, 43, 64];
            let e = |k: usize| -> [u32; 4] {
                let rgb: Vec<u32> = c.iter().map(|ch| (ch[k] << 1) | (ch[k] >> 6)).collect();
                [rgb[0], rgb[1], rgb[2], a[k]]
            };
            let (e0, e1) = (e(0), e(1));
            let mut t: [u8; 4] = std::array::from_fn(|ch| {
                let w = if ch == 3 { W2[ai as usize] } else { W2[ci as usize] };
                mix(e0[ch], e1[ch], w) as u8
            });
            if rotation > 0 {
                t.swap(3, rotation as usize - 1);
            }
            Some(t)
        }
        _ => None,
    }
}

/// A tree's card from its template's `parts` and its slots' `finishes`; None where it draws nothing.
pub fn bake(parts: &[Part], finishes: &[Finish]) -> Option<Card> {
    let (texels, middle, half) = pictures(parts, finishes)?;
    Some(Card {
        half,
        middle,
        levels: bc7_levels(&mipmaps(texels, SIDE)),
    })
}
