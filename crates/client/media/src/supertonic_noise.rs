//! The seeded noise of a spoken line: a port of web/src/voice/supertonic.ts:115-136 (W0-099).

/// 32-bit FNV-1a of a string (over its UTF-16 units).
pub fn hash_string(s: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for u in s.encode_utf16() {
        h = (h ^ u as u32).wrapping_mul(0x01000193);
    }
    h
}

/// A uniform (0, 1) value for element `i` of stream `seed`.
pub fn uniform(seed: u32, i: u32) -> f64 {
    let mut h =
        (seed ^ 0x9e3779b9).wrapping_mul(0x85ebca6b) ^ i.wrapping_add(1).wrapping_mul(0x27d4eb2f);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    (h as f64 + 0.5) / 4294967296.0
}

/// Standard normal noise (Box-Muller on a hashed stream).
pub fn noise(seed: u32, n: usize) -> Vec<f32> {
    (0..n as u32)
        .map(|i| {
            (libm::sqrt(-2.0 * libm::log(uniform(seed, 2 * i)))
                * libm::cos(2.0 * std::f64::consts::PI * uniform(seed, 2 * i + 1)))
                as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_values() {
        assert_eq!(hash_string(""), 0x811c9dc5);
        assert_eq!(hash_string("a"), 0xe40c292c);
    }

    #[test]
    fn noise_is_deterministic_and_finite() {
        let a = noise(hash_string("hello"), 16);
        assert_eq!(a, noise(hash_string("hello"), 16));
        assert!(a.iter().all(|v| v.is_finite()));
        let u = uniform(7, 3);
        assert!(u > 0.0 && u < 1.0);
    }

    #[test]
    #[allow(clippy::excessive_precision)] // the values as JavaScript prints them
    fn golden_from_ts() {
        // bun -e: the TS hashString/noise on "Mia: Hello there, é!".
        let seed = hash_string("Mia: Hello there, é!");
        assert_eq!(seed, 4212993328);
        let want: [f32; 16] = [
            0.4284209907054901,
            0.6073547005653381,
            -1.3889895677566528,
            0.09170728176832199,
            -0.7481504678726196,
            0.8238831162452698,
            0.3647192716598511,
            -1.6586800813674927,
            -0.21778658032417297,
            0.3037045896053314,
            -0.4023987054824829,
            -1.199465036392212,
            -0.5728603601455688,
            -0.0591006875038147,
            0.14761130511760712,
            -0.28432896733283997,
        ];
        assert_eq!(noise(seed, 16), want);
    }
}
