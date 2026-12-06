//! Seeded streams and value noise: a port of web/src/game/noise.ts (W0-002).

use crate::js;
use crate::pmath;

/// What mulberry32 adds to its state at each draw (`STEP`).
const STEP: u32 = 0x6d2b79f5;

/// The number 0..1 a state draws (`mixed`).
fn mixed(a: u32) -> f64 {
    let mut t = a as i32;
    t = js::imul(t ^ ((t as u32) >> 15) as i32, t | 1);
    t ^= t.wrapping_add(js::imul(t ^ ((t as u32) >> 7) as i32, t | 61));
    f64::from((t ^ ((t as u32) >> 14) as i32) as u32) / 4294967296.0
}

/// `Math.min` (NaN wins).
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `Math.max` (NaN wins).
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// A small seeded generator (mulberry32): numbers 0..1, as `Math.random` gives them. `next()` is one draw.
#[derive(Clone, Debug)]
pub struct Mulberry32 {
    a: u32,
}

impl Mulberry32 {
    /// The next number 0..1.
    #[allow(clippy::should_implement_trait)] // a JS `() => number`, called as such
    pub fn next(&mut self) -> f64 {
        self.a = self.a.wrapping_add(STEP);
        mixed(self.a)
    }
}

/// A small seeded generator (mulberry32): numbers 0..1, as `Math.random` gives them.
pub fn mulberry32(seed: f64) -> Mulberry32 {
    Mulberry32 {
        a: js::to_uint32(seed),
    }
}

/// A `mulberry32` stream that can be forked: `fork()` gives a stream drawing what this one will draw next, this one going on as it was.
#[derive(Clone, Debug)]
pub struct Forkable(Mulberry32);

impl Forkable {
    /// The next number 0..1.
    #[allow(clippy::should_implement_trait)] // a JS `() => number`, called as such
    pub fn next(&mut self) -> f64 {
        self.0.next()
    }

    /// A stream drawing what this one will draw next.
    pub fn fork(&self) -> Mulberry32 {
        self.0.clone()
    }
}

/// A `mulberry32` stream that can be forked.
pub fn forkable(seed: f64) -> Forkable {
    Forkable(mulberry32(seed))
}

/// One of `list`, drawn from `rand`.
pub fn pick<'a, T>(rand: &mut impl FnMut() -> f64, list: &'a [T]) -> &'a T {
    &list[(rand() * list.len() as f64).floor() as usize]
}

/// A whole number from `lo` to `hi` (both in), drawn from `rand`.
pub fn between(rand: &mut impl FnMut() -> f64, [lo, hi]: [f64; 2]) -> f64 {
    lo + (rand() * (hi - lo + 1.0)).floor()
}

/// A number 0..1 for a lattice point and a seed.
pub fn hash(x: f64, z: f64, seed: f64) -> f64 {
    let mut h = js::imul(js::to_int32(x), 374761393)
        .wrapping_add(js::imul(js::to_int32(z), 668265263))
        .wrapping_add(js::imul(js::to_int32(seed), 2147483647));
    h = js::imul(h ^ ((h as u32) >> 13) as i32, 1274126177);
    f64::from((h ^ ((h as u32) >> 16) as i32) as u32) / 4294967296.0
}

/// Value noise, 0..1; with a `period`, its lattice wraps round every `period` cells (a tileable noise).
pub fn value_noise(x: f64, z: f64, seed: f64, period: f64) -> f64 {
    let xi = x.floor();
    let zi = z.floor();
    let xf = x - xi;
    let zf = z - zi;
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = zf * zf * (3.0 - 2.0 * zf);
    let on = period != 0.0 && !period.is_nan();
    let (x0, z0) = if on {
        (
            ((xi % period) + period) % period,
            ((zi % period) + period) % period,
        )
    } else {
        (xi, zi)
    };
    let (x1, z1) = if on {
        ((x0 + 1.0) % period, (z0 + 1.0) % period)
    } else {
        (xi + 1.0, zi + 1.0)
    };
    let a = hash(x0, z0, seed);
    let b = hash(x1, z0, seed);
    let c = hash(x0, z1, seed);
    let d = hash(x1, z1, seed);
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

/// Fractal noise: `octaves` of `value_noise`, each twice as fine and half as strong (0 .. 1 - 0.5^octaves); with a `period` (cells of the first), tileable. The TS defaults are `octaves` 4, `period` 0.
pub fn fbm(x: f64, z: f64, seed: f64, octaves: u32, period: f64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    for i in 0..octaves {
        sum += amp
            * value_noise(
                x * freq,
                z * freq,
                seed + f64::from(i) * 17.0,
                period * freq,
            );
        amp *= 0.5;
        freq *= 2.0;
    }
    sum
}

/// Ridged noise, 0..1: sharp crests where plain noise crosses its middle (mountain ridges). The TS default is `octaves` 5.
pub fn ridged(x: f64, z: f64, seed: f64, octaves: u32) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut weight = 1.0;
    for i in 0..octaves {
        let r = pmath::pow(
            1.0 - (value_noise(x * freq, z * freq, seed + f64::from(i) * 31.0, 0.0) * 2.0 - 1.0)
                .abs(),
            2.0,
        ) * weight;
        sum += r * amp;
        // Detail mostly on the ridges, little in the valleys.
        weight = js_min(1.0, r * 1.6);
        amp *= 0.5;
        freq *= 2.1;
    }
    js_min(1.0, sum / 0.9)
}

/// `v` held within `lo`..`hi`.
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `v` held within 0..1.
pub fn clamp01(v: f64) -> f64 {
    js_min(1.0, js_max(0.0, v))
}

/// Smoothstep of `t` held within 0..1: eases in and out.
pub fn smooth(t: f64) -> f64 {
    let c = clamp01(t);
    c * c * (3.0 - 2.0 * c)
}

/// Smoothstep from `a` to `b` at `x`.
pub fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    smooth((x - a) / (b - a))
}

/// From `a` to `b` by `t`.
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A number 0..1 for a whole number (a resident's looks and ways).
pub fn hash_int(n: f64) -> f64 {
    let mut h = js::imul(js::to_int32(n) ^ 0x9e3779b9u32 as i32, 0x85ebca6bu32 as i32);
    h = js::imul(h ^ ((h as u32) >> 13) as i32, 0xc2b2ae35u32 as i32);
    f64::from((h ^ ((h as u32) >> 16) as i32) as u32) / 4294967296.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(seed: u32, n: usize) -> Vec<f64> {
        let mut a = seed;
        (0..n)
            .map(|_| {
                a = a.wrapping_add(0x6d2b79f5);
                let mut t = a;
                t = (t ^ (t >> 15)).wrapping_mul(t | 1);
                t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
                f64::from(t ^ (t >> 14)) / 4294967296.0
            })
            .collect()
    }

    #[test]
    fn mulberry_matches_reference() {
        for seed in [0u32, 1, 12345, 0xdeadbeef] {
            let mut r = mulberry32(f64::from(seed));
            let got: Vec<f64> = (0..8).map(|_| r.next()).collect();
            assert_eq!(got, reference(seed, 8));
        }
    }

    #[test]
    fn fork_draws_the_same_next() {
        let mut f = forkable(7.0);
        f.next();
        let mut g = f.fork();
        for _ in 0..5 {
            assert_eq!(f.next(), g.next());
        }
    }

    #[test]
    fn hashes_and_noise_stay_in_range_and_tile() {
        for i in -5..5 {
            let h = hash(f64::from(i), f64::from(i * 3), 9.0);
            assert!((0.0..1.0).contains(&h));
            assert!((0.0..1.0).contains(&hash_int(f64::from(i))));
            let x = f64::from(i) * 0.37;
            let n = value_noise(x, 1.3, 4.0, 0.0);
            assert!((0.0..=1.0).contains(&n));
            assert!((0.0..=1.0).contains(&fbm(x, 1.3, 4.0, 4, 0.0)));
            assert!((0.0..=1.0).contains(&ridged(x, 1.3, 4.0, 5)));
            assert!(
                (value_noise(x, 1.3, 4.0, 8.0) - value_noise(x + 8.0, 1.3, 4.0, 8.0)).abs() < 1e-9
            );
        }
    }

    #[test]
    fn small_sums() {
        assert_eq!(clamp(5.0, 0.0, 1.0), 1.0);
        assert_eq!(clamp01(-2.0), 0.0);
        assert_eq!(smooth(0.5), 0.5);
        assert_eq!(smoothstep(0.0, 2.0, 1.0), 0.5);
        assert_eq!(lerp(2.0, 4.0, 0.5), 3.0);
        let mut r = mulberry32(3.0);
        let v = between(&mut || r.next(), [2.0, 4.0]);
        assert!((2.0..=4.0).contains(&v));
        assert_eq!(*pick(&mut || 0.99, &[1, 2, 3]), 3);
    }

    /// Values from `bun -e` over web/src/game/noise.ts.
    #[test]
    fn golden_from_ts() {
        let m7 = [
            0.011704753153026104,
            0.06195825757458806,
            0.97690763277933,
            0.6990287057124078,
            0.5214452685322613,
            0.4055216880515218,
            0.4662326325196773,
            0.23992518591694534,
        ];
        let m123 = [
            0.2577907438389957,
            0.9707721115555614,
            0.7853280142880976,
            0.20616457983851433,
            0.30307188746519387,
            0.7470660470426083,
            0.7787336520850658,
            0.2845096290111542,
        ];
        for (seed, want) in [(7.0, m7), (123456789.0, m123)] {
            let mut r = mulberry32(seed);
            let got: Vec<f64> = (0..8).map(|_| r.next()).collect();
            assert_eq!(got, want);
        }
        let pts = [
            (0.0, 0.0, 1.0),
            (1.5, -2.25, 7.0),
            (100.3, 42.9, 99.0),
            (-17.7, 3.1, 4242.0),
            (0.001, 999.5, 0.0),
            (12.0, -12.0, 3.0),
        ];
        let want = [
            0.009704737924039364,
            0.5069815444294363,
            0.0041423216462135315,
            0.902596035040915,
            0.8135401762556285,
            0.03992363880388439,
        ];
        for ((x, z, s), w) in pts.into_iter().zip(want) {
            assert_eq!(hash(x, z, s), w);
        }
        let ints = [0.0, 1.0, -1.0, 42.0, 123456789.0, -987654.0];
        let want = [
            0.11478774505667388,
            0.24678996880538762,
            0.9985320025589317,
            0.6052086122799665,
            0.23941869544796646,
            0.15104836784303188,
        ];
        for (n, w) in ints.into_iter().zip(want) {
            assert_eq!(hash_int(n), w);
        }
        let p5 = [
            (0.3, 0.7, 1.0, 0.0),
            (2.5, -1.25, 7.0, 8.0),
            (10.9, 4.4, 42.0, 0.0),
            (-3.3, 6.6, 3.0, 16.0),
            (100.01, 0.5, 9.0, 0.0),
        ];
        let vn = [
            0.24324338743774593,
            0.4380541978898691,
            0.34191224959601463,
            0.541548176170185,
            0.5049292057916706,
        ];
        let fb = [
            0.3168787862700774,
            0.3319175097058178,
            0.4193546289545157,
            0.43674913392182413,
            0.5876087732303309,
        ];
        let rd = [
            0.16278719358344113,
            0.7499701128796462,
            0.48111528302091283,
            0.30146931597380516,
            0.9182535906989467,
        ];
        for (i, (x, z, s, p)) in p5.into_iter().enumerate() {
            assert_eq!(value_noise(x, z, s, p), vn[i]);
            assert_eq!(fbm(x, z, s, 4, p), fb[i]);
            assert_eq!(ridged(x, z, s, 5), rd[i]);
        }
    }
}
