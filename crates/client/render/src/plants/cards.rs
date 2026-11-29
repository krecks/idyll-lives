//! The trees' impostor cards' pictures (RUST-PLAN.md 2.2 "Impostors", R-15): what `pc/impostors.ts` does with the
//! pixels its bake reads back, ported function by function (`fit`, `compose`, `bleed`; a test holds each against the
//! TS's own), and the mipmaps the TS leaves to the GPU. `bake.rs` draws the pixels with the plants' own rows.
//!
//! The bake's target is `WIDTH` × `HEIGHT` · `BANDS` texels: four bands from the top (the colour by day, by night,
//! the normals, the surface), each `COLUMNS` sides × `ROWS` heights of `TILE`² tiles. A card's four pictures are four
//! layers of `card_maps` (`wgsl/impostor.wgsl`), `rgba8unorm-srgb`: the colours as the bake drew them (encoded), the
//! normals and the surface encoded here, so that every layer is read linear and filtered after decoding.

/// Sides round the tree, heights (rad over the horizon), a tile's texels, the bands (`impostor.wgsl`; `IMPOSTOR`).
pub const COLUMNS: usize = 8;
pub const ROWS: usize = 2;
pub const ELEVATIONS: [f32; ROWS] = [0.6, 0.95];
pub const TILE: usize = 128;
pub const BANDS: usize = 4;
/// A picture's size: `COLUMNS` tiles across, `ROWS` down.
pub const WIDTH: usize = TILE * COLUMNS;
pub const HEIGHT: usize = TILE * ROWS;
/// The normals' band in the bake's target.
const NORMALS: usize = 2;
/// The picture's margin round the tree's outline; a first framing that needs less than `FRAMED` of its card is drawn
/// again framed to it; edges bled this far (texels) into the clear ones (`impostors.ts`).
const MARGIN: f64 = 1.06;
pub const FRAMED: f32 = 0.85;
const BLEED: usize = 4;

/// The first framing of a model whose box is `lo`..`hi` (its space): its middle's height and half its card, the box
/// seen from any side at either height (`bake`'s `centre`, `loose`).
pub fn loose(lo: [f32; 3], hi: [f32; 3]) -> (f32, f32) {
    let tall = f64::from((hi[1] - lo[1]) / 2.0).max(0.25);
    let radius = f64::from((-lo[0]).max(hi[0]))
        .hypot(f64::from((-lo[2]).max(hi[2])))
        .max(0.25);
    let half = ELEVATIONS.iter().fold(radius, |m, &e| {
        let e = f64::from(e);
        m.max(tall * e.cos() + radius * e.sin())
    }) * MARGIN;
    ((lo[1] + hi[1]) / 2.0, half as f32)
}

/// Where the tree is in its first pictures (`pixels`: the bake's target, drawn with the card `half` m across): how
/// far the aim must come down the trunk (m) for the tree to stand in its tiles' middles, and the half (m) that then
/// holds it in every tile (`impostors.ts` `fit`: the colour's rows only). None: a height shows nothing.
pub fn fit(pixels: &[u8], half: f32) -> Option<(f32, f32)> {
    let mid = TILE as f64 / 2.0;
    let per_metre = TILE as f64 / (2.0 * f64::from(half));
    // Each height: top, bottom, across.
    let mut bands = [(f64::INFINITY, f64::NEG_INFINITY, 0f64); ROWS];
    for y in 0..HEIGHT {
        let band = &mut bands[y / TILE];
        let ty = (y % TILE) as f64 + 0.5;
        for x in 0..WIDTH {
            if pixels[(y * WIDTH + x) * 4 + 3] == 0 {
                continue;
            }
            band.0 = band.0.min(ty);
            band.1 = band.1.max(ty);
            band.2 = band.2.max(((x % TILE) as f64 + 0.5 - mid).abs());
        }
    }
    if bands.iter().any(|b| !b.0.is_finite()) {
        return None;
    }
    // (Below the middle in the picture: the aim too high, by that over its height's cosine.)
    let drop = bands
        .iter()
        .zip(ELEVATIONS)
        .map(|(b, e)| ((b.0 + b.1) / 2.0 - mid) / per_metre / f64::from(e).cos())
        .sum::<f64>()
        / ROWS as f64;
    let reach = bands.iter().fold(f64::NEG_INFINITY, |m, b| {
        m.max(((b.1 - b.0) / 2.0).max(b.2))
    }) / per_metre;
    Some((drop as f32, (reach * MARGIN) as f32))
}

/// A picture (`WIDTH` × `HEIGHT`, RGBA) from the bake's `pixels`: `band`'s colour as drawn, opaque where the tree is,
/// its edges bled; or (`normals`) each texel's normal across its tile's view, up it and towards the eye that drew it,
/// as `n * 0.5 + 0.5` (`impostors.ts` `compose`).
pub fn compose(pixels: &[u8], band: usize, normals: bool) -> Vec<u8> {
    let mut out = vec![0u8; WIDTH * HEIGHT * 4];
    let views: Vec<[[f64; 3]; 3]> = ELEVATIONS
        .iter()
        .flat_map(|&e| {
            (0..COLUMNS).map(move |col| {
                let (a, e) = (
                    col as f64 / COLUMNS as f64 * std::f64::consts::TAU,
                    f64::from(e),
                );
                let f = [a.cos() * e.cos(), e.sin(), a.sin() * e.cos()];
                // right = f × up, up' = right × f
                let l = f[2].hypot(f[0]);
                let l = if l == 0.0 { 1.0 } else { l };
                let r = [-f[2] / l, 0.0, f[0] / l];
                let u = [
                    r[1] * f[2] - r[2] * f[1],
                    r[2] * f[0] - r[0] * f[2],
                    r[0] * f[1] - r[1] * f[0],
                ];
                [r, u, f]
            })
        })
        .collect();
    for y in 0..HEIGHT {
        let a = (y + band * HEIGHT) * WIDTH * 4;
        let n = (y + NORMALS * HEIGHT) * WIDTH * 4;
        for x in 0..WIDTH {
            let (i, o) = (a + x * 4, (y * WIDTH + x) * 4);
            if pixels[i + 3] == 0 {
                continue;
            }
            if normals {
                let g: [f64; 3] =
                    std::array::from_fn(|k| f64::from(pixels[n + x * 4 + k]) / 255.0 * 2.0 - 1.0);
                let view = &views[y / TILE * COLUMNS + x / TILE];
                for (k, axis) in view.iter().enumerate() {
                    let d = axis[0] * g[0] + axis[1] * g[1] + axis[2] * g[2];
                    // (JS's `Math.round`, halves up, into a `Uint8Array`: a normal longer than one wraps there.)
                    out[o + k] =
                        (((d * 0.5 + 0.5) * 255.0 + 0.5).floor() as i64).rem_euclid(256) as u8;
                }
            } else {
                out[o..o + 3].copy_from_slice(&pixels[i..i + 3]);
            }
            out[o + 3] = 255;
        }
    }
    bleed(&mut out);
    out
}

/// The clear texels next to the picture take its colour (still clear), `BLEED` texels out, within each tile
/// (`impostors.ts` `bleed`; here only the outline's texels are visited, a pass at a time).
pub fn bleed(px: &mut [u8]) {
    let mut filled: Vec<bool> = px.as_chunks::<4>().0.iter().map(|t| t[3] != 0).collect();
    let around = |i: usize| {
        let (x, y) = (i % WIDTH, i / WIDTH);
        let (x0, y0) = (x / TILE * TILE, y / TILE * TILE);
        (y.max(y0 + 1) - 1..=(y + 1).min(y0 + TILE - 1)).flat_map(move |yy| {
            (x.max(x0 + 1) - 1..=(x + 1).min(x0 + TILE - 1)).map(move |xx| yy * WIDTH + xx)
        })
    };
    // The clear texels beside the picture: this pass's.
    let mut queued = vec![false; filled.len()];
    let mut edge: Vec<usize> = Vec::new();
    for i in 0..filled.len() {
        if filled[i] {
            for j in around(i) {
                if !filled[j] && !queued[j] {
                    queued[j] = true;
                    edge.push(j);
                }
            }
        }
    }
    for _ in 0..BLEED {
        for &i in &edge {
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for j in around(i).filter(|&j| filled[j]) {
                for c in 0..3 {
                    sum[c] += u32::from(px[j * 4 + c]);
                }
                n += 1;
            }
            for c in 0..3 {
                px[i * 4 + c] = (sum[c] / n) as u8;
            }
        }
        let mut next = Vec::new();
        for &i in &edge {
            filled[i] = true;
        }
        for &i in &edge {
            for j in around(i) {
                if !filled[j] && !queued[j] {
                    queued[j] = true;
                    next.push(j);
                }
            }
        }
        edge = next;
    }
}

/// An sRGB byte's linear value.
fn decoded(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB's two tables: each byte's linear value, and the linear values from which the next byte is the nearer.
pub struct Srgb {
    pub linear: [f32; 256],
    edges: [f32; 255],
}

impl Default for Srgb {
    fn default() -> Self {
        let linear: [f32; 256] = std::array::from_fn(|b| decoded(b as u8));
        // (Halfway between two bytes, encoded: decoded exactly.)
        let half = |b: usize| {
            let c = (b as f32 + 0.5) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        Srgb {
            linear,
            edges: std::array::from_fn(half),
        }
    }
}

impl Srgb {
    /// The nearest sRGB byte of a linear value.
    pub fn encode(&self, linear: f32) -> u8 {
        self.edges.partition_point(|&e| e <= linear) as u8
    }
}

/// A picture's levels down to one texel as the GPU makes them for today's pictures (PlayCanvas renders each level
/// from the one before, a texel the mean of four): `colour`: an sRGB picture, averaged decoded; else plain. The
/// opacity is always plain.
pub fn mipmaps(level: Vec<u8>, colour: bool, srgb: &Srgb) -> Vec<Vec<u8>> {
    let (mut w, mut h) = (WIDTH, HEIGHT);
    let mut levels = vec![level];
    while w > 1 || h > 1 {
        let prev = levels.last().expect("one");
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let (sx, sy) = (w / nw, h / nh);
        let count = (sx * sy) as u32;
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let (mut sum, mut lin) = ([0u32; 4], [0f32; 3]);
                for dy in 0..sy {
                    for dx in 0..sx {
                        let t = &prev[((y * sy + dy) * w + x * sx + dx) * 4..][..4];
                        for c in 0..4 {
                            sum[c] += u32::from(t[c]);
                        }
                        if colour {
                            for c in 0..3 {
                                lin[c] += srgb.linear[usize::from(t[c])];
                            }
                        }
                    }
                }
                let o = &mut next[(y * nw + x) * 4..][..4];
                for c in 0..4 {
                    o[c] = ((sum[c] + count / 2) / count) as u8;
                }
                if colour {
                    for c in 0..3 {
                        o[c] = srgb.encode(lin[c] / count as f32);
                    }
                }
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    levels
}

/// A card's picture `band` (0 the colour by day, 1 by night, 2 the normals, 3 the surface) from the bake's `pixels`,
/// its levels as its layer of `card_maps` takes them: the colours as drawn, the normals (opaque where the day's
/// colour is) and the surface encoded.
pub fn picture(pixels: &[u8], band: usize, srgb: &Srgb) -> Vec<Vec<u8>> {
    let colour = band < NORMALS;
    let level = match band {
        NORMALS => compose(pixels, 0, true),
        _ => compose(pixels, band, false),
    };
    let mut levels = mipmaps(level, colour, srgb);
    if !colour {
        for texel in levels.iter_mut().flat_map(|l| l.as_chunks_mut::<4>().0) {
            for c in &mut texel[..3] {
                *c = srgb.encode(f32::from(*c) / 255.0);
            }
        }
    }
    levels
}
