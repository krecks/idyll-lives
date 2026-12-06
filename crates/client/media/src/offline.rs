//! The space graph applied to samples: a port of web/src/audio/offline.ts (W0-092).
//!
//! What the mix's space does to a sound (`space.ts`: a wall, a room's reverb, the camera's distance), worked out on
//! the samples off the browser: for the tools and the tests, not something the game runs. The filters and the rooms'
//! responses are the synthesis's (the `sound` crate).

use crate::acoustics::{distance_cutoff, distance_gain, muffled};
use crate::audio_kinds::{ROOMS, Stereo};
use sound::{Filter, node_filter};

/// The DFT of `re` + i·`im`, in place (radix-2: the length a power of two); `inverse`: back again.
pub fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    // Bit-reversed order, then the butterflies, each stage twice as wide.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let half = len >> 1;
        let step = (if inverse { 2.0 } else { -2.0 }) * std::f64::consts::PI / len as f64;
        for k in 0..half {
            let wr = libm::cos(step * k as f64);
            let wi = libm::sin(step * k as f64);
            let mut i = k;
            while i < n {
                let j = i + half;
                let tr = re[j] * wr - im[j] * wi;
                let ti = re[j] * wi + im[j] * wr;
                re[j] = re[i] - tr;
                im[j] = im[i] - ti;
                re[i] += tr;
                im[i] += ti;
                i += len;
            }
        }
        len <<= 1;
    }
    if inverse {
        for i in 0..n {
            re[i] /= n as f64;
            im[i] /= n as f64;
        }
    }
}

/// `x` convolved with the response `h` (what a `ConvolverNode` does). `loop_`: `x` is a loop, and the
/// response's tail runs on from its end into its start (as long as `x`); else the tail follows `x`
/// (`x.length + h.length - 1` samples).
pub fn convolve(x: &[f32], h: &[f32], loop_: bool) -> Vec<f32> {
    let full = x.len() + h.len() - 1;
    let mut n = 1usize;
    while n < full {
        n <<= 1;
    }
    let mut xr = vec![0.0f64; n];
    let mut xi = vec![0.0f64; n];
    let mut hr = vec![0.0f64; n];
    let mut hi = vec![0.0f64; n];
    for (d, &v) in xr.iter_mut().zip(x) {
        *d = f64::from(v);
    }
    for (d, &v) in hr.iter_mut().zip(h) {
        *d = f64::from(v);
    }
    fft(&mut xr, &mut xi, false);
    fft(&mut hr, &mut hi, false);
    for k in 0..n {
        let re = xr[k] * hr[k] - xi[k] * hi[k];
        xi[k] = xr[k] * hi[k] + xi[k] * hr[k];
        xr[k] = re;
    }
    fft(&mut xr, &mut xi, true);
    if !loop_ {
        return xr[..full].iter().map(|&v| v as f32).collect();
    }
    let mut out = vec![0.0f32; x.len()];
    for (i, &v) in xr.iter().enumerate().take(full) {
        let o = &mut out[i % x.len()];
        *o = (f64::from(*o) + v) as f32;
    }
    out
}

/// Where a sound is heard from (`space.ts` `Place` and the camera's distance).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hearing {
    /// The room it is made in (its reverb); none: outdoors.
    pub room: Option<&'static str>,
    /// 0: in the room in view; 1: through a wall.
    pub muffle: Option<f64>,
    /// The camera's distance (m); none: the game's own zoom.
    pub radius: Option<f64>,
}

/// A sound as heard in the middle of the picture (`catalog.ts` `Listed.heard`) from `from`: behind its wall,
/// with its room, at the camera's distance. `loop_`: it is one (the room's tail and the filters run on round
/// its seam); a sound played once comes back longer by its room's tail.
pub fn spaced(sound: &Stereo, rate: f64, from: &Hearing, loop_: bool) -> Stereo {
    let wall = muffled(from.muffle.unwrap_or(0.0));
    let low = |x: &[f32], hz: f64| -> Vec<f32> {
        if hz >= rate / 2.0 {
            x.to_vec()
        } else {
            node_filter(x, rate, Filter::Lowpass, hz, -3.01, loop_)
        }
    };
    let scale = |x: Vec<f32>, g: f64| -> Vec<f32> {
        x.iter().map(|&v| (f64::from(v) * g) as f32).collect()
    };
    let mut left = scale(low(&sound.left, wall.cutoff), wall.gain);
    let mut right = scale(low(&sound.right, wall.cutoff), wall.gain);
    if let Some(room) = from.room {
        let response = sound::rooms::response(room, rate).expect("a room size with a response");
        let send_gain = ROOMS
            .iter()
            .find(|(s, _)| *s == room)
            .expect("a room size")
            .1
            .send;
        // Both sides added into one channel on the way in (the send's down-mix: half of each).
        let send: Vec<f32> = left
            .iter()
            .enumerate()
            .map(|(i, &v)| ((f64::from(v) + f64::from(right[i])) * 0.5 * send_gain) as f32)
            .collect();
        let wet_l = convolve(&send, &response.left, loop_);
        let wet_r = convolve(&send, &response.right, loop_);
        let n = wet_l.len();
        let sum = |dry: &[f32], w: &[f32]| -> Vec<f32> {
            (0..n)
                .map(|i| (f64::from(dry.get(i).copied().unwrap_or(0.0)) + f64::from(w[i])) as f32)
                .collect()
        };
        left = sum(&left, &wet_l);
        right = sum(&right, &wet_r);
    }
    if let Some(radius) = from.radius {
        let gain = distance_gain(radius);
        let hz = distance_cutoff(radius);
        left = scale(low(&left, hz), gain);
        right = scale(low(&right, hz), gain);
    }
    Stereo { left, right }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;

    #[test]
    fn a_click_through_a_room_comes_back_as_the_rooms_response() {
        let left = sound::rooms::response("small", RATE).unwrap().left;
        let mut click = vec![0.0f32; 100];
        click[10] = 0.5;
        let out = convolve(&click, &left, false);
        assert_eq!(out.len(), 100 + left.len() - 1);
        for i in [0usize, 200, 1000, 5000] {
            assert!((f64::from(out[10 + i]) - 0.5 * f64::from(left[i])).abs() < 0.5e-6);
        }
        // Round a loop, nothing is lost: the tail comes back in at the start.
        let sum = |d: &[f32]| d.iter().fold(0.0f64, |s, &v| s + f64::from(v));
        let looped = convolve(&click, &left, true);
        assert!((sum(&looped) - sum(&out)).abs() < 0.5e-4);
    }

    #[test]
    fn spaced_without_a_place_leaves_a_sound_alone() {
        let s = Stereo {
            left: vec![0.5, -0.25, 0.1],
            right: vec![0.0, 0.3, -0.2],
        };
        let out = spaced(&s, RATE, &Hearing::default(), true);
        assert_eq!(out, s);
    }

    use crate::audio_catalog::{Group, Plays, every_sound, guard};
    use crate::audio_kinds::ROOM_SIZES;
    use crate::loudness::loudness;
    use client_base::lens::{DEFAULT_ORBIT, RADIUS_LIMITS};

    fn hear(name: &str) -> Stereo {
        (every_sound()
            .into_iter()
            .find(|l| l.name == name)
            .unwrap()
            .heard)(RATE)
    }
    fn lufs(s: &Stereo) -> f64 {
        loudness(&s.left, &s.right, RATE)
    }
    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    #[test]
    fn at_the_games_own_zoom_a_sound_is_as_it_was_made() {
        let tv = hear("tv");
        let near = spaced(
            &tv,
            RATE,
            &Hearing {
                radius: Some(DEFAULT_ORBIT.radius),
                ..Default::default()
            },
            true,
        );
        assert_eq!(near, tv);
    }

    #[test]
    fn a_far_sound_is_that_much_quieter_to_the_ear_and_duller() {
        let shower = hear("shower");
        let far = spaced(
            &shower,
            RATE,
            &Hearing {
                radius: Some(RADIUS_LIMITS[1]),
                ..Default::default()
            },
            true,
        );
        let d = lufs(&far) - lufs(&shower);
        assert!(d < -12.0 && d > -16.0, "{d}");
    }

    #[test]
    fn a_muffled_sound_is_quieter_and_has_lost_its_highs() {
        let shower = hear("shower");
        let through = spaced(
            &shower,
            RATE,
            &Hearing {
                muffle: Some(1.0),
                ..Default::default()
            },
            true,
        );
        assert!(lufs(&through) - lufs(&shower) < -4.0);
        let highs = |s: &Stereo| {
            (1..s.left.len()).fold(0.0f64, |sum, i| {
                sum + (f64::from(s.left[i]) - f64::from(s.left[i - 1])).powi(2)
            })
        };
        assert!(highs(&through) < highs(&shower) / 50.0);
    }

    #[test]
    fn as_loud_as_each_is_13_to_15_db_under_the_sound() {
        for (_, r) in ROOMS {
            assert!(db(r.send) < -12.0 && db(r.send) > -16.0);
        }
    }

    #[test]
    fn in_a_room_a_sound_stays_within_the_mix_hardly_louder_than_dry() {
        let listed = every_sound();
        let [low, high] = guard(Group::Things);
        for name in ["shower", "potteryWheel", "tv", "pool", "fridgeDoor"] {
            let l = listed.iter().find(|s| s.name == name).unwrap();
            let dry = (l.heard)(RATE);
            let looped = l.plays == Plays::Loop;
            for size in ROOM_SIZES {
                let wet = spaced(
                    &dry,
                    RATE,
                    &Hearing {
                        room: Some(size),
                        ..Default::default()
                    },
                    looped,
                );
                let loud = lufs(&wet);
                assert!(loud > low && loud < high, "{name} {size} {loud}");
                if looped {
                    let d = loud - lufs(&dry);
                    assert!(d > -0.1 && d < 0.6, "{name} {size} {d}");
                }
                let peak = wet.left.iter().fold(0.0f32, |p, v| p.max(v.abs()));
                assert!(peak < 1.0, "{name} {size} {peak}");
            }
        }
    }
}
