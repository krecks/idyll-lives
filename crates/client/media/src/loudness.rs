//! LUFS: a port of web/src/audio/loudness.ts (W0-091).
//!
//! How loud a sound is to the ear, to level one against another by: a measure for the tools and the tests
//! (`tools/audio/listen.ts`, `web/tests/sounds.test.ts`), not something the game runs.

use client_base::js;

/// One biquad's coefficients: `b` over 1, then `a[0]`, `a[1]`.
pub type Biquad = ([f64; 3], [f64; 2]);

/// `x` through a biquad (`b` over 1, `a[0]`, `a[1]`), in double precision.
fn biquad(x: &[f64], b: &[f64; 3], a: &[f64; 2]) -> Vec<f64> {
    let mut y = vec![0.0; x.len()];
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..x.len() {
        let v = b[0] * x[i] + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
        x2 = x1;
        x1 = x[i];
        y2 = y1;
        y1 = v;
        y[i] = v;
    }
    y
}

/// The K weighting's two filters at a sample rate (ITU-R BS.1770: a shelf that lifts what the head lifts, then a
/// high-pass), as `[b, a]` for `biquad`. At 48 kHz the standard's own coefficients; at any other rate the same
/// two filters worked out from their analogue shapes (the shelf: 4 dB up from 1682 Hz; the high-pass at 38 Hz), as
/// loudness meters do for other rates (libebur128's formulas: at 48 kHz they give the standard's numbers to nine
/// places).
pub fn k_weighting(rate: f64) -> (Biquad, Biquad) {
    if rate == 48_000.0 {
        return (
            (
                [1.53512485958697, -2.69169618940638, 1.19839281085285],
                [-1.69065929318241, 0.73248077421585],
            ),
            ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]),
        );
    }
    let shelf = {
        let k = libm::tan((std::f64::consts::PI * 1681.974450955533) / rate);
        let q = 0.7071752369554196;
        let vh = libm::pow(10.0, 3.999843853973347 / 20.0);
        let vb = libm::pow(vh, 0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        (
            [
                (vh + (vb * k) / q + k * k) / a0,
                (2.0 * (k * k - vh)) / a0,
                (vh - (vb * k) / q + k * k) / a0,
            ],
            [(2.0 * (k * k - 1.0)) / a0, (1.0 - k / q + k * k) / a0],
        )
    };
    let high = {
        let k = libm::tan((std::f64::consts::PI * 38.13547087602444) / rate);
        let q = 0.5003270373238773;
        let a0 = 1.0 + k / q + k * k;
        (
            [1.0, -2.0, 1.0],
            [(2.0 * (k * k - 1.0)) / a0, (1.0 - k / q + k * k) / a0],
        )
    };
    (shelf, high)
}

/// How loud a sound is to the ear (LUFS, ITU-R BS.1770-4): both channels through the K weighting (`k_weighting`),
/// the mean square of 0.4 s blocks a tenth of a second apart, the blocks under -70 LUFS and then those more than 10 LU under
/// the rest's mean left out (a sound's own silences don't make it quieter). A sound shorter than a block is one
/// block. Peak and RMS say what the samples hold; this says what one sound is against another when heard, which
/// is what a mix is levelled by.
pub fn loudness(l: &[f32], r: &[f32], rate: f64) -> f64 {
    let (shelf, high) = k_weighting(rate);
    let weighted = |x: &[f32]| {
        let d: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
        let s = biquad(&d, &shelf.0, &shelf.1);
        biquad(&s, &high.0, &high.1)
    };
    let a = weighted(l);
    let b = weighted(r);
    let n = a.len().min(b.len());
    let block = n.min(js::round(0.4 * rate) as usize);
    let step = js::round(0.1 * rate) as usize;
    if block == 0 {
        return f64::NEG_INFINITY;
    }
    let mut powers: Vec<f64> = Vec::new();
    let mut start = 0;
    while start + block <= n {
        let mut sum = 0.0;
        for i in start..start + block {
            sum += a[i] * a[i] + b[i] * b[i];
        }
        powers.push(sum / block as f64);
        // A zero step would never end; the TS would hang too, but no rate under 5 Hz is meant.
        start += step.max(1);
    }
    let lufs = |power: f64| {
        if power > 0.0 {
            -0.691 + 10.0 * libm::log10(power)
        } else {
            f64::NEG_INFINITY
        }
    };
    let mean = |list: &[f64]| list.iter().fold(0.0, |s, v| s + v) / list.len().max(1) as f64;
    let heard: Vec<f64> = powers.into_iter().filter(|&p| lufs(p) > -70.0).collect();
    if heard.is_empty() {
        return f64::NEG_INFINITY;
    }
    let floor = lufs(mean(&heard)) - 10.0;
    let kept: Vec<f64> = heard.into_iter().filter(|&p| lufs(p) > floor).collect();
    lufs(mean(&kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;

    fn tone_at(amp: f64, rate: f64) -> Vec<f32> {
        (0..(rate as usize * 5))
            .map(|i| {
                (amp * libm::sin((2.0 * std::f64::consts::PI * 997.0 * i as f64) / rate)) as f32
            })
            .collect()
    }

    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    fn the_standards_reference_tones_read_as_it_says() {
        let q = libm::pow(10.0, -23.0 / 20.0);
        assert!(close(
            loudness(&tone_at(1.0, RATE), &vec![0.0; 240000], RATE),
            -3.01,
            2
        ));
        assert!(close(
            loudness(&tone_at(q, RATE), &tone_at(q, RATE), RATE),
            -23.0,
            2
        ));
    }

    #[test]
    fn at_other_sample_rates_the_same_weighting() {
        let q = libm::pow(10.0, -23.0 / 20.0);
        for rate in [24000.0, 44100.0] {
            let n = rate as usize * 5;
            assert!((loudness(&tone_at(1.0, rate), &vec![0.0; n], rate) + 3.01).abs() < 0.05);
            assert!((loudness(&tone_at(q, rate), &tone_at(q, rate), rate) + 23.0).abs() < 0.05);
        }
        let (shelf, high) = k_weighting(48_000.0);
        let (s2, h2) = k_weighting(47_999.999);
        for i in 0..3 {
            assert!(close(s2.0[i], shelf.0[i], 6));
        }
        for i in 0..2 {
            assert!(close(s2.1[i], shelf.1[i], 6));
            assert!(close(h2.1[i], high.1[i], 6));
        }
    }

    #[test]
    fn silence_has_none_and_a_pause_does_not_make_it_quieter() {
        assert_eq!(
            loudness(&vec![0.0; 48000], &vec![0.0; 48000], RATE),
            f64::NEG_INFINITY
        );
        let full = tone_at(0.1, RATE);
        let half: Vec<f32> = full
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                if (i as f64) < full.len() as f64 / 2.0 {
                    v
                } else {
                    0.0
                }
            })
            .collect();
        assert!(close(
            loudness(&half, &half, RATE),
            loudness(&full, &full, RATE),
            0
        ));
    }

    // sounds.test.ts "the mix": in `audio_catalog`.
}
