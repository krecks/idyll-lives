//! Deterministic trig, exp, log, pow.
//!
//! Math for whatever decides a town's layout, the same to the last bit on every machine and engine. These use only `+`,
//! `-`, `*`, `/` and `f64::sqrt` (all exactly rounded), after FreeBSD's msun (fdlibm), so a world is the same wherever
//! it is made. Never `f64::sin`, `libm` or `mul_add` in this file (the tests use `libm` as the platform's own Math).

// msun's constants verbatim and its statement order kept.
#![allow(
    clippy::excessive_precision,
    clippy::approx_constant,
    clippy::needless_late_init
)]

/// The high 32 bits of `x` (sign, exponent, the mantissa's top 20 bits).
fn high(x: f64) -> i32 {
    (x.to_bits() >> 32) as u32 as i32
}

/// `x` with its high 32 bits set to `h`.
fn with_high(x: f64, h: i32) -> f64 {
    f64::from_bits(((h as u32 as u64) << 32) | (x.to_bits() & 0xffff_ffff))
}

/// 2^k, exactly (-1022 <= k <= 1023).
fn pow2(k: i32) -> f64 {
    f64::from_bits(((((k + 1023) << 20) as u32) as u64) << 32)
}

fn negative(x: f64) -> bool {
    x < 0.0 || (x == 0.0 && 1.0 / x < 0.0)
}

/// √(x² + y² (+ z²)), rounded as written (no scaling: the town's lengths are far from overflow).
pub fn hypot(x: f64, y: f64) -> f64 {
    hypot3(x, y, 0.0)
}

/// `hypot` with the third argument.
pub fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

// --- sin and cos (k_sin.c, k_cos.c, e_rem_pio2.c) ---
const S1: f64 = -1.66666666666666324348e-1;
const S2: f64 = 8.33333333332248946124e-3;
const S3: f64 = -1.98412698298579493134e-4;
const S4: f64 = 2.75573137070700676789e-6;
const S5: f64 = -2.50507602534068634195e-8;
const S6: f64 = 1.58969099521155010221e-10;

/// sin(x + y) for |x + y| <= π/4 (`y` the tail of a reduced argument).
fn kernel_sin(x: f64, y: f64) -> f64 {
    let z = x * x;
    let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    x - (z * (0.5 * y - v * r) - y - v * S1)
}

const C1: f64 = 4.16666666666666019037e-2;
const C2: f64 = -1.38888888888741095749e-3;
const C3: f64 = 2.48015872894767294178e-5;
const C4: f64 = -2.75573143513906633035e-7;
const C5: f64 = 2.08757232129817482790e-9;
const C6: f64 = -1.13596475577881948265e-11;

/// cos(x + y) for |x + y| <= π/4.
fn kernel_cos(x: f64, y: f64) -> f64 {
    let z = x * x;
    let mut w = z * z;
    let r = z * (C1 + z * (C2 + z * C3)) + w * w * (C4 + z * (C5 + z * C6));
    let hz = 0.5 * z;
    w = 1.0 - hz;
    w + (1.0 - w - hz + (z * r - x * y))
}

const INV_PIO2: f64 = 6.36619772367581382433e-1;
const PIO2_1: f64 = 1.57079632673412561417;
const PIO2_1T: f64 = 6.07710050650619224932e-11;
const PIO2_2: f64 = 6.07710050630396597660e-11;
const PIO2_2T: f64 = 2.02226624879595063154e-21;
const PIO2_3: f64 = 2.02226624871116645580e-21;
const PIO2_3T: f64 = 8.47842766036889956997e-32;
/// 1.5 × 2^52: adding it rounds to an integer (ties to even).
const ROUNDER: f64 = 6755399441055744.0;

/// x − n·π/2 for the nearest n, returned as `(n mod 4, head, tail)`: Cody–Waite, every round taken.
#[allow(unused_assignments)] // every round kept as written, dead stores included
fn reduce(x: f64) -> (i32, f64, f64) {
    let fnn = x * INV_PIO2 + ROUNDER - ROUNDER;
    let mut r = x - fnn * PIO2_1;
    let mut w = fnn * PIO2_1T;
    let mut t = r;
    w = fnn * PIO2_2;
    r = t - w;
    w = fnn * PIO2_2T - (t - r - w);
    t = r;
    w = fnn * PIO2_3;
    r = t - w;
    w = fnn * PIO2_3T - (t - r - w);
    let y0 = r - w;
    let tail = r - y0 - w;
    ((((fnn % 4.0) + 4.0) % 4.0) as i32, y0, tail)
}

const PIO4: f64 = 0.7853981633974483;

/// sin(x).
pub fn sin(x: f64) -> f64 {
    if x.abs() <= PIO4 {
        return if x.abs() < 7.450580596923828e-9 {
            x
        } else {
            kernel_sin(x, 0.0)
        };
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    let (n, y, y1) = reduce(x);
    match n {
        0 => kernel_sin(y, y1),
        1 => kernel_cos(y, y1),
        2 => -kernel_sin(y, y1),
        _ => -kernel_cos(y, y1),
    }
}

/// cos(x).
pub fn cos(x: f64) -> f64 {
    if x.abs() <= PIO4 {
        return if x.abs() < 7.450580596923828e-9 {
            1.0
        } else {
            kernel_cos(x, 0.0)
        };
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    let (n, y, y1) = reduce(x);
    match n {
        0 => kernel_cos(y, y1),
        1 => -kernel_sin(y, y1),
        2 => -kernel_cos(y, y1),
        _ => kernel_sin(y, y1),
    }
}

// --- atan and atan2 (s_atan.c, e_atan2.c) ---
const ATAN_HI: [f64; 4] = [
    4.63647609000806093515e-1,
    7.85398163397448278999e-1,
    9.82793723247329054082e-1,
    1.57079632679489655800,
];
const ATAN_LO: [f64; 4] = [
    2.26987774529616870924e-17,
    3.06161699786838301793e-17,
    1.39033110312309984516e-17,
    6.12323399573676603587e-17,
];
const AT: [f64; 11] = [
    3.33333333333329318027e-1,
    -1.99999999998764832476e-1,
    1.42857142725034663711e-1,
    -1.11111104054623557880e-1,
    9.09088713343650656196e-2,
    -7.69187620504482999495e-2,
    6.66107313738753120669e-2,
    -5.83357013379057348645e-2,
    4.97687799461593236017e-2,
    -3.65315727442169155270e-2,
    1.62858201153657823623e-2,
];

/// atan(x).
pub fn atan(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let ax = x.abs();
    if ax >= 7.378697629483821e19 {
        // 2^66
        return if x < 0.0 {
            -ATAN_HI[3] - ATAN_LO[3]
        } else {
            ATAN_HI[3] + ATAN_LO[3]
        };
    }
    let id: i32;
    let v: f64;
    if ax < 0.4375 {
        if ax < 3.725290298461914e-9 {
            return x; // 2^-28
        }
        id = -1;
        v = x;
    } else if ax < 1.1875 {
        if ax < 0.6875 {
            id = 0;
            v = (2.0 * ax - 1.0) / (2.0 + ax);
        } else {
            id = 1;
            v = (ax - 1.0) / (ax + 1.0);
        }
    } else if ax < 2.4375 {
        id = 2;
        v = (ax - 1.5) / (1.0 + 1.5 * ax);
    } else {
        id = 3;
        v = -1.0 / ax;
    }
    let z = v * v;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    if id < 0 {
        return v - v * (s1 + s2);
    }
    let id = id as usize;
    let r = ATAN_HI[id] - (v * (s1 + s2) - ATAN_LO[id] - v);
    if x < 0.0 { -r } else { r }
}

const PI: f64 = 3.1415926535897931160;
const PI_LO: f64 = 1.2246467991473531772e-16;
const PIO2: f64 = 1.57079632679489655800;

/// atan2(y, x).
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 1.0 {
        return atan(y);
    }
    let m = (negative(y) as usize) | ((negative(x) as usize) << 1);
    if y == 0.0 {
        return if m == 2 {
            PI
        } else if m == 3 {
            -PI
        } else {
            y
        };
    }
    if x == 0.0 {
        return if y < 0.0 { -PIO2 } else { PIO2 };
    }
    if !x.is_finite() {
        if !y.is_finite() {
            return [PI / 4.0, -PI / 4.0, (3.0 * PI) / 4.0, (-3.0 * PI) / 4.0][m];
        }
        return [0.0, -0.0, PI, -PI][m];
    }
    if !y.is_finite() {
        return if y < 0.0 { -PIO2 } else { PIO2 };
    }
    let a = (y / x).abs();
    let z;
    if a > 1.152921504606847e18 {
        // 2^60
        return if y < 0.0 {
            -(PIO2 + 0.5 * PI_LO)
        } else {
            PIO2 + 0.5 * PI_LO
        };
    }
    if m >= 2 && a < 8.673617379884035e-19 {
        z = 0.0; // 2^-60
    } else {
        z = atan(a);
    }
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => z - PI_LO - PI,
    }
}

// --- asin and acos (e_asin.c, e_acos.c) ---
const PS0: f64 = 1.66666666666666657415e-1;
const PS1: f64 = -3.25565818622400915405e-1;
const PS2: f64 = 2.01212532134862925881e-1;
const PS3: f64 = -4.00555345006794114027e-2;
const PS4: f64 = 7.91534994289814532176e-4;
const PS5: f64 = 3.47933107596021167570e-5;
const QS1: f64 = -2.40339491173441421878;
const QS2: f64 = 2.02094576023350569471;
const QS3: f64 = -6.88283971605453293030e-1;
const QS4: f64 = 7.70381505559019352791e-2;
const PIO2_LO: f64 = 6.12323399573676603587e-17;

/// The rational part both share, of z = x² or (1 − |x|)/2.
fn ratio(z: f64) -> f64 {
    (z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5))))))
        / (1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4))))
}

/// `s` cut to its top 26 bits (Veltkamp), so its square is exact.
fn head_of(s: f64) -> f64 {
    let c = 134217729.0 * s;
    c - (c - s)
}

/// acos(x).
pub fn acos(x: f64) -> f64 {
    let ax = x.abs();
    if ax >= 1.0 {
        return if x == 1.0 {
            0.0
        } else if x == -1.0 {
            PI + 2.0 * PIO2_LO
        } else {
            f64::NAN
        };
    }
    if ax < 0.5 {
        if ax <= 6.938893903907228e-18 {
            return PIO2 + PIO2_LO; // 2^-57
        }
        return PIO2 - (x - (PIO2_LO - x * ratio(x * x)));
    }
    if x < 0.0 {
        let z = (1.0 + x) * 0.5;
        let s = z.sqrt();
        let w = ratio(z) * s - PIO2_LO;
        return PI - 2.0 * (s + w);
    }
    let z = (1.0 - x) * 0.5;
    let s = z.sqrt();
    let df = head_of(s);
    let c = (z - df * df) / (s + df);
    2.0 * (df + (ratio(z) * s + c))
}

/// asin(x).
pub fn asin(x: f64) -> f64 {
    let ax = x.abs();
    if ax >= 1.0 {
        return if ax == 1.0 {
            x * PIO2 + x * PIO2_LO
        } else {
            f64::NAN
        };
    }
    if ax < 0.5 {
        return if ax < 7.450580596923828e-9 {
            x
        } else {
            x + x * ratio(x * x)
        };
    }
    let z = (1.0 - ax) * 0.5;
    let s = z.sqrt();
    let r = ratio(z);
    let t;
    if ax >= 0.975 {
        t = PIO2 - (2.0 * (s + s * r) - PIO2_LO);
    } else {
        let df = head_of(s);
        let c = (z - df * df) / (s + df);
        let p = 2.0 * s * r - (PIO2_LO - 2.0 * c);
        let q = PIO2 / 2.0 - 2.0 * df;
        t = PIO2 / 2.0 - (p - q);
    }
    if x < 0.0 { -t } else { t }
}

// --- exp and log (e_exp.c, e_log.c), and the powers made of them ---
const LN2_HI: f64 = 6.93147180369123816490e-1;
const LN2_LO: f64 = 1.90821492927058770002e-10;
const INV_LN2: f64 = 1.44269504088896338700;
const P1: f64 = 1.66666666666666019037e-1;
const P2: f64 = -2.77777777770155933842e-3;
const P3: f64 = 6.61375632143793436117e-5;
const P4: f64 = -1.65339022054652515390e-6;
const P5: f64 = 4.13813679705723846039e-8;

/// e^x.
pub fn exp(mut x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x > 7.09782712893383973096e2 {
        return f64::INFINITY;
    }
    if x < -7.45133219101941108420e2 {
        return 0.0;
    }
    let ax = x.abs();
    let mut hi = 0.0;
    let mut lo = 0.0;
    let mut k = 0.0_f64;
    if ax > 0.34657359027997264 {
        // ln 2 / 2
        if ax < 1.0397207708399179 {
            // 3 ln 2 / 2
            k = if x < 0.0 { -1.0 } else { 1.0 };
            hi = x - k * LN2_HI;
            lo = k * LN2_LO;
        } else {
            k = (INV_LN2 * x + if x < 0.0 { -0.5 } else { 0.5 }).trunc();
            hi = x - k * LN2_HI;
            lo = k * LN2_LO;
        }
        x = hi - lo;
    } else if ax < 3.725290298461914e-9 {
        return 1.0 + x; // 2^-28
    }
    let t = x * x;
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0.0 {
        return 1.0 - ((x * c) / (c - 2.0) - x);
    }
    let y = 1.0 - (lo - (x * c) / (2.0 - c) - hi);
    if k >= -1021.0 {
        return if k == 1024.0 {
            y * 2.0 * pow2(1023)
        } else {
            y * pow2(k as i32)
        };
    }
    y * pow2(k as i32 + 1000) * pow2(-1000)
}

const LG1: f64 = 6.666666666666735130e-1;
const LG2: f64 = 3.999999999940941908e-1;
const LG3: f64 = 2.857142874366239149e-1;
const LG4: f64 = 2.222219843214978396e-1;
const LG5: f64 = 1.818357216161805012e-1;
const LG6: f64 = 1.531383769920937332e-1;
const LG7: f64 = 1.479819860511658591e-1;

/// ln(x).
pub fn log(mut x: f64) -> f64 {
    let mut hx = high(x);
    let mut k: i32 = 0;
    if hx < 0x00100000 {
        if x == 0.0 {
            return f64::NEG_INFINITY;
        }
        if x < 0.0 || x.is_nan() {
            return f64::NAN;
        }
        k -= 54;
        x *= 18014398509481984.0; // 2^54
        hx = high(x);
    }
    if hx >= 0x7ff00000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000fffff;
    let i = (hx + 0x95f64) & 0x100000;
    x = with_high(x, hx | (i ^ 0x3ff00000));
    k += i >> 20;
    let f = x - 1.0;
    let dk = k as f64;
    if (0x000fffff & (2 + hx)) < 3 {
        if f == 0.0 {
            return if k == 0 {
                0.0
            } else {
                dk * LN2_HI + dk * LN2_LO
            };
        }
        let r = f * f * (0.5 - 0.33333333333333333 * f);
        return if k == 0 {
            f - r
        } else {
            dk * LN2_HI - (r - dk * LN2_LO - f)
        };
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    if ((hx - 0x6147a) | (0x6b851 - hx)) > 0 {
        let hfsq = 0.5 * f * f;
        return if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - (hfsq - (s * (hfsq + r) + dk * LN2_LO) - f)
        };
    }
    if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - (s * (f - r) - dk * LN2_LO - f)
    }
}

/// x^y: by multiplying for a whole `y` up to 64 either way, else e^(y ln x) (x > 0).
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if y.is_finite() && y.fract() == 0.0 && y.abs() <= 64.0 {
        let mut n = y.abs() as i32;
        let mut b = x;
        let mut r = 1.0;
        while n > 0 {
            if n & 1 != 0 {
                r *= b;
            }
            n >>= 1;
            if n != 0 {
                b *= b;
            }
        }
        return if y < 0.0 { 1.0 / r } else { r };
    }
    if x == 0.0 {
        return if y > 0.0 { 0.0 } else { f64::INFINITY };
    }
    if x < 0.0 {
        return f64::NAN;
    }
    exp(y * log(x))
}

/// The cube root: e^(ln|x| / 3), then a Newton step.
pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let ax = x.abs();
    let mut t = exp(log(ax) / 3.0);
    t -= (t * t * t - ax) / (3.0 * t * t);
    if x < 0.0 { -t } else { t }
}

/// Whether a point is inside a polygon (even-odd).
pub fn inside(poly: &[[f64; 2]], x: f64, z: f64) -> bool {
    let mut hit = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi {
            hit = !hit;
        }
        j = i;
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_values_to_the_last_bit_everywhere() {
        let xs = [0.1, 0.7853981633974483, 1.0, 2.5, -3.7, 100.25, 12345.678];
        let m = |f: fn(f64) -> f64| xs.map(f);
        assert_eq!(
            m(sin),
            [
                0.09983341664682815,
                0.7071067811865475,
                0.8414709848078965,
                0.5984721441039564,
                0.5298361409084934,
                -0.27728285645485135,
                -0.7040813137533816
            ]
        );
        assert_eq!(
            m(cos),
            [
                0.9950041652780258,
                0.7071067811865476,
                0.5403023058681398,
                -0.8011436155469337,
                -0.848100031710408,
                0.9607883312760612,
                0.7101193587160628
            ]
        );
        assert_eq!(
            xs.map(|x| atan2(x, 1.3 - x)),
            [
                0.08314123188844123,
                0.9907662699975697,
                1.2793395323170293,
                2.0183163019520665,
                -0.6370703292756835,
                2.34966847842132,
                2.3561418374159073
            ]
        );
        assert_eq!(
            [0.1, -0.6, 0.9].map(acos),
            [1.4706289056333368, 2.214297435588181, 0.45102681179626236]
        );
        assert_eq!(
            [0.1, -0.6, 0.98].map(asin),
            [0.1001674211615598, -0.6435011087932844, 1.3704614844717768]
        );
        assert_eq!(
            [0.1, -2.5, 7.25].map(exp),
            [1.1051709180756477, 0.0820849986238988, 1408.1048482046956]
        );
        assert_eq!(
            [0.1, 2.5, 1e6].map(log),
            [-2.3025850929940455, 0.9162907318741551, 13.815510557964274]
        );
        assert_eq!(
            [(0.3, 1.4), (2.5, 3.0), (0.7, 1.5)].map(|(a, b)| pow(a, b)),
            [0.18534025517022357, 15.625, 0.5856620185738528]
        );
        assert_eq!(
            [27.0, -2.5, 1e-3].map(cbrt),
            [3.0, -1.3572088082974534, 0.1]
        );
        assert_eq!([hypot(3.0, 4.0), hypot(0.1, 0.2)], [5.0, 0.223606797749979]);
    }

    #[test]
    fn close_to_the_platforms_math_and_its_edge_cases() {
        let mut seed: u32 = 12345;
        let mut rnd = || {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            seed as f64 / 4294967296.0
        };
        // Object.is(a, b) ? 0 : |a - b| / max(EPSILON |b|, MIN_VALUE)
        let ulps = |a: f64, b: f64| {
            if (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits() {
                0.0
            } else {
                (a - b).abs() / (f64::EPSILON * b.abs()).max(5e-324)
            }
        };
        let mut worst = 0.0_f64;
        let mut worst_pow = 0.0_f64;
        for i in 0..20000 {
            let x = (rnd() * 2.0 - 1.0) * [1.0, 10.0, 1000.0, 1e6][i % 4];
            let y = (rnd() * 2.0 - 1.0) * 100.0;
            let u = rnd() * 2.0 - 1.0;
            for v in [
                ulps(sin(x), libm::sin(x)),
                ulps(cos(x), libm::cos(x)),
                ulps(atan(x), libm::atan(x)),
                ulps(atan2(y, x), libm::atan2(y, x)),
                ulps(hypot(x, y), libm::hypot(x, y)),
                ulps(acos(u), libm::acos(u)),
                ulps(asin(u), libm::asin(u)),
                ulps(exp(y), libm::exp(y)),
                ulps(log(x.abs()), libm::log(x.abs())),
                ulps(cbrt(x), libm::cbrt(x)),
            ] {
                worst = worst.max(v);
            }
            let b = rnd();
            worst_pow = worst_pow.max(ulps(pow(b, 1.4), libm::pow(b, 1.4)));
        }
        assert!(worst < 2.5, "worst {worst}");
        let inf = f64::INFINITY;
        for (a, b) in [
            (0.0, -1.0),
            (-0.0, -1.0),
            (1.0, 0.0),
            (0.0, 0.0),
            (-0.0, 0.0),
            (-1.0, 0.0),
            (inf, inf),
            (-inf, -inf),
            (1.0, -inf),
        ] {
            assert_eq!(
                atan2(a, b).to_bits(),
                libm::atan2(a, b).to_bits(),
                "atan2({a}, {b})"
            );
        }
        assert_eq!(
            [
                acos(1.0),
                acos(-1.0),
                asin(1.0),
                exp(0.0),
                log(1.0),
                pow(0.5, 0.0),
                cbrt(-8.0),
                sin(0.0),
                cos(0.0)
            ],
            [
                0.0,
                std::f64::consts::PI,
                std::f64::consts::PI / 2.0,
                1.0,
                0.0,
                1.0,
                -2.0,
                0.0,
                1.0
            ]
        );
        assert!(
            [
                sin(inf),
                cos(f64::NAN),
                acos(1.5),
                log(-1.0),
                pow(-2.0, 0.5)
            ]
            .iter()
            .all(|v| v.is_nan())
        );
        assert!(worst_pow < 16.0, "worst pow {worst_pow}");
    }
}
