//! The landscape's water (RUST-PLAN.md 8.3 R-16: the flow map, the sheet and the ponds, the "water in view" gate are
//! R-16's). Here so far (H-07): the ripples' texture `wgsl/water.wgsl` reads (today's pc/water.ts `rippleTexels`).

use client_base::js;
use client_base::noise::{Mulberry32, mulberry32};
use std::f64::consts::PI;

/// The ripples' texture: texels a side (one repeat), and how many waves make it.
pub const RIPPLE_SIZE: usize = 128;
const RIPPLE_WAVES: usize = 28;

struct Wave {
    kx: f64,
    kz: f64,
    a: f64,
    p: f64,
}

/// `RIPPLE_WAVES` waves of `from` to `to` wavelengths across the texture, `1 / k ^ fall` high, at random ways and
/// phases.
fn waves_of(rand: &mut Mulberry32, from: f64, to: f64, fall: f64) -> Vec<Wave> {
    let mut waves = Vec::with_capacity(RIPPLE_WAVES);
    while waves.len() < RIPPLE_WAVES {
        let kx = js::round((rand.next() * 2.0 - 1.0) * to);
        let kz = js::round((rand.next() * 2.0 - 1.0) * to);
        let k = kx.hypot(kz);
        if k < from || k > to {
            continue;
        }
        let a = 1.0 / k.powf(fall);
        waves.push(Wave {
            kx,
            kz,
            a,
            p: rand.next() * PI * 2.0,
        });
    }
    waves
}

/// The ripples (RGBA8, `size`² texels): waves of whole numbers of wavelengths across the texture (so it repeats
/// without a seam), shorter ones lower, at random ways and phases; RG their slope along x and z (128 level), B their
/// height, A a finer noise of the same kind, evened out by rank (a share of the texels over a height is that share of
/// the foam). Read with mips, so far-off water reads them averaged out (calm), not as noise.
pub fn ripple_texels(size: usize) -> Vec<u8> {
    let mut rand = mulberry32(f64::from(0x5eed));
    let waves = waves_of(&mut rand, 2.0, 9.0, 1.6);
    let fine = waves_of(&mut rand, 4.0, 12.0, 1.0);
    let n = size * size;
    // (Kept in single precision, as today's `Float32Array`s.)
    let (mut height, mut sx, mut sz) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
    let phase = |w: &Wave, i: usize, j: usize| {
        (w.kx * i as f64 + w.kz * j as f64) / size as f64 * PI * 2.0 + w.p
    };
    for j in 0..size {
        for i in 0..size {
            let (mut h, mut gx, mut gz) = (0.0, 0.0, 0.0);
            for w in &waves {
                let t = phase(w, i, j);
                h += w.a * t.sin();
                let c = w.a * t.cos() * PI * 2.0;
                gx += c * w.kx;
                gz += c * w.kz;
            }
            height[j * size + i] = h as f32;
            sx[j * size + i] = gx as f32;
            sz[j * size + i] = gz as f32;
        }
    }
    let (mut lo, mut hi, mut steep) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    for k in 0..n {
        lo = lo.min(height[k] as f64);
        hi = hi.max(height[k] as f64);
        steep = steep.max((sx[k] as f64).abs()).max((sz[k] as f64).abs());
    }
    let mut foam = vec![0f32; n];
    for j in 0..size {
        for i in 0..size {
            let h: f64 = fine.iter().map(|w| w.a * phase(w, i, j).sin()).sum();
            foam[j * size + i] = h as f32;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    // (Stable, as the engine's sort: equal heights keep their order.)
    order.sort_by(|&a, &b| foam[a].total_cmp(&foam[b]));
    let mut rank = vec![0f32; n];
    for (r, &k) in order.iter().enumerate() {
        rank[k] = (r as f64 / (n - 1) as f64) as f32;
    }
    let byte = |x: f64| js::round(x) as u8;
    let mut out = vec![0u8; n * 4];
    for k in 0..n {
        out[k * 4] = byte(128.0 + 127.0 * sx[k] as f64 / steep);
        out[k * 4 + 1] = byte(128.0 + 127.0 * sz[k] as f64 / steep);
        out[k * 4 + 2] = byte(255.0 * (height[k] as f64 - lo) / (hi - lo));
        out[k * 4 + 3] = byte(255.0 * rank[k] as f64);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ripples_are_todays() {
        // Goldens from the TS (`rippleTexels()` in `bun`): per channel the sum, and five texels (i, j).
        let t = ripple_texels(RIPPLE_SIZE);
        assert_eq!(t.len(), 65536);
        let mut sums = [0u64; 4];
        for (k, &b) in t.iter().enumerate() {
            sums[k % 4] += u64::from(b);
        }
        assert_eq!(sums, [2097162, 2097154, 1864712, 2088960]);
        let at = |i: usize, j: usize| &t[(j * 128 + i) * 4..][..4];
        assert_eq!(at(0, 0), [86, 120, 140, 196]);
        assert_eq!(at(17, 5), [198, 176, 68, 185]);
        assert_eq!(at(127, 127), [93, 128, 146, 165]);
        assert_eq!(at(64, 33), [143, 97, 54, 105]);
        assert_eq!(at(3, 100), [163, 147, 48, 176]);
    }

    #[test]
    fn the_ripples_tile() {
        // Whole numbers of wavelengths across: the texel past the edge would be the first again, so the step across
        // the seam is like any other step.
        let t = ripple_texels(RIPPLE_SIZE);
        let b = |i: usize, j: usize| f64::from(t[(j * RIPPLE_SIZE + i) * 4 + 2]);
        let (mut seam, mut inside) = (0.0, 0.0);
        for j in 0..RIPPLE_SIZE {
            seam += (b(RIPPLE_SIZE - 1, j) - b(0, j)).abs();
            inside += (b(RIPPLE_SIZE / 2, j) - b(RIPPLE_SIZE / 2 + 1, j)).abs();
        }
        assert!(seam < inside * 1.5, "seam {seam}, inside {inside}");
    }
}
