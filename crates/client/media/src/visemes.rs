//! Viseme tracks: a port of web/src/voice/visemes.ts (W0-096).

/// The 15 Oculus/Meta visemes, in index order.
pub const VISEMES: [&str; 15] = [
    "sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "I", "O", "U",
];
/// `energy` values per second.
pub const ENERGY_RATE: f64 = 100.0;

/// Segment `i` shows `visemes[i]` from `times[i]` to `times[i + 1]` (seconds from the clip's
/// first sample; `times` has one more entry than `visemes`, or none). Before the first time and
/// after the last the mouth rests. `energy`: loudness 0..1 every 10 ms from the clip's start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisemeTrack {
    pub times: Vec<f32>,
    pub visemes: Vec<u8>,
    pub energy: Vec<f32>,
}

/// `Float32Array.prototype.subarray(start, end)`: relative and clamped indexes, fractions truncated.
fn subarray(a: &[f32], start: f64, end: Option<f64>) -> &[f32] {
    let len = a.len() as f64;
    let rel = |x: f64| {
        let x = if x.is_nan() { 0.0 } else { x.trunc() };
        if x < 0.0 {
            (len + x).max(0.0)
        } else {
            x.min(len)
        }
    };
    let s = rel(start) as usize;
    let e = end.map_or(a.len(), |v| rel(v) as usize);
    if s >= e { &[] } else { &a[s..e] }
}

/// `Uint8Array.from` of a number: truncate, then wrap modulo 256 (NaN and infinities give 0).
fn to_uint8(x: f32) -> u8 {
    let x = f64::from(x);
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(256.0) as u8
}

/// Reads the flat array (the visemes converted; times and energy copied); an empty track if it doesn't add up.
pub fn parse_visemes(flat: &[f32]) -> VisemeTrack {
    let n = flat.first().map_or(0.0, |&v| f64::from(v));
    let e = flat.get(1).map_or(0.0, |&v| f64::from(v));
    let t = if n > 0.0 { n + 1.0 } else { 0.0 };
    if flat.len() as f64 != 2.0 + t + n + e {
        return VisemeTrack::default();
    }
    VisemeTrack {
        times: subarray(flat, 2.0, Some(2.0 + t)).to_vec(),
        visemes: subarray(flat, 2.0 + t, Some(2.0 + t + n))
            .iter()
            .map(|&v| to_uint8(v))
            .collect(),
        energy: subarray(flat, 2.0 + t + n, None).to_vec(),
    }
}

// not ported: no web/tests file covers voice/visemes.ts.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flat_track() {
        let f = [2.0, 3.0, 0.0, 0.5, 1.0, 1.0, 10.0, 0.1, 0.2, 0.3];
        let t = parse_visemes(&f);
        assert_eq!(t.times, vec![0.0, 0.5, 1.0]);
        assert_eq!(t.visemes, vec![1, 10]);
        assert_eq!(t.energy, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn bad_length_is_empty() {
        assert_eq!(parse_visemes(&[2.0, 0.0, 1.0]), VisemeTrack::default());
        assert_eq!(parse_visemes(&[]), VisemeTrack::default());
    }
}
