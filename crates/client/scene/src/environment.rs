//! Light by time of day: a port of web/src/render/shared/environment.ts (W0-058).
//!
//! Time-of-day lighting: interpolates sun, sky and exposure between the look's keyframes
//! (`render/look.ts`). Pure math; the renderer applies the result.
//!
//! Rough physical ratios behind the keys: on a clear day direct sun is ~4-5x the sky's diffuse
//! light on the ground; at golden hour they are about equal; at night the "camera" compensates
//! the faint moonlight with a higher exposure and a blue tint.
//!
//! Engine-neutral: it writes only the fields of its colours (`r`, `g`, `b`, sRGB 0..1) and vectors
//! (`x`, `y`, `z`, game space), so a renderer can keep its engine's own types in them
//! (the `Rgb` and `Xyz` traits; `create_lighting` takes the makers).

use std::sync::LazyLock;

use client_base::js;
use client_base::noise::lerp;
use client_base::pmath;

use crate::look::Look;

/// The hours the sun rises and sets (the light's arc; the top bar's day bar, `ui/town/dayBar.ts`).
pub const SUNRISE: f64 = 6.0;
pub const SUNSET: f64 = 20.0;
/// Hours around sunrise/sunset over which the direct light fades out and back in (sun <-> moon).
const HANDOVER: f64 = 0.4;

/// A colour whose channels (sRGB 0..1) can be read and written.
pub trait Rgb {
    fn set_rgb(&mut self, r: f64, g: f64, b: f64);
}

/// A vector whose components can be read and written.
pub trait Xyz {
    fn x(&self) -> f64;
    fn y(&self) -> f64;
    fn z(&self) -> f64;
    fn set_xyz(&mut self, x: f64, y: f64, z: f64);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RGB {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb for RGB {
    fn set_rgb(&mut self, r: f64, g: f64, b: f64) {
        self.r = r;
        self.g = g;
        self.b = b;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XYZ {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Xyz for XYZ {
    fn x(&self) -> f64 {
        self.x
    }
    fn y(&self) -> f64 {
        self.y
    }
    fn z(&self) -> f64 {
        self.z
    }
    fn set_xyz(&mut self, x: f64, y: f64, z: f64) {
        self.x = x;
        self.y = y;
        self.z = z;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lighting<C: Rgb = RGB, V: Xyz = XYZ> {
    pub sun_direction: V,
    pub sun_intensity: f64,
    pub sun_color: C,
    pub sky_intensity: f64,
    pub sky_color: C,
    pub ground_color: C,
    pub clear_color: C,
    pub zenith_color: C,
    pub exposure: f64,
    /// Scale for image-based lighting (scene.environmentIntensity).
    pub env_intensity: f64,
    /// Interior lamps and lit windows, 0..1.
    pub lamps: f64,
    /// 0 by day .. 1 at night (dusk and dawn in between): drives the moonlight colour grade.
    pub night: f64,
    /// Sun elevation factor 0 (horizon or night) .. 1 (noon), for sky effects.
    pub sun_up: f64,
}

/// Writes lighting for `minuteOfDay` into `out` (no allocations).
pub fn lighting_at<'a, C: Rgb, V: Xyz>(
    minute_of_day: f64,
    look: &Look,
    out: &'a mut Lighting<C, V>,
) -> &'a mut Lighting<C, V> {
    let keys = &look.keys;
    let hour = (minute_of_day / 60.0) % 24.0;
    let mut i = 0;
    while i + 2 < keys.len() && keys[i + 1].hour <= hour {
        i += 1;
    }
    let a = &keys[i];
    let b = &keys[i + 1];
    let t = (hour - a.hour) / (b.hour - a.hour);

    out.sun_intensity = lerp(a.sun, b.sun, t);
    out.sky_intensity = lerp(a.sky, b.sky, t);
    out.exposure = lerp(a.exposure, b.exposure, t);
    out.env_intensity = lerp(a.env, b.env, t);
    out.lamps = lerp(a.lamps, b.lamps, t);
    let n = js_clamp01((out.lamps - 0.3) / 0.7);
    out.night = n * n * (3.0 - 2.0 * n);
    lerp_hex(&a.sun_color, &b.sun_color, t, &mut out.sun_color);
    lerp_hex(&a.sky_color, &b.sky_color, t, &mut out.sky_color);
    lerp_hex(&a.ground_color, &b.ground_color, t, &mut out.ground_color);
    lerp_hex(&a.clear, &b.clear, t, &mut out.clear_color);
    lerp_hex(&a.zenith, &b.zenith, t, &mut out.zenith_color);

    // Sun arcs east -> west during the day (low and long-shadowed); at night a fixed high "moon"
    // keeps soft shadows.
    if hour >= SUNRISE && hour <= SUNSET {
        let arc = ((hour - SUNRISE) / (SUNSET - SUNRISE)) * std::f64::consts::PI;
        out.sun_up = libm::sin(arc);
        set_normalized(
            &mut out.sun_direction,
            -libm::cos(arc),
            -(0.22 + out.sun_up * 0.9) * look.sun_height,
            0.45,
        );
    } else {
        out.sun_up = 0.0;
        set_normalized(&mut out.sun_direction, 0.35, -1.0, 0.25);
    }
    // The light switches between the sun's arc and the fixed moon at sunrise/sunset: fade it to
    // nothing across the switch so shadows never jump (the sky fill carries the scene meanwhile).
    let edge = (hour - SUNRISE).abs().min((hour - SUNSET).abs());
    if edge < HANDOVER {
        let t = edge / HANDOVER;
        out.sun_intensity *= t * t * (3.0 - 2.0 * t);
    }
    out
}

/// `Math.min(1, Math.max(0, x))` (NaN stays NaN).
fn js_clamp01(x: f64) -> f64 {
    if x.is_nan() { x } else { x.clamp(0.0, 1.0) }
}

/// The least turn of the light (0.25°, as its cosine) that a lighting step draws its shadows again for (`sunTurned`).
static SUN_TURN_COS: LazyLock<f64> =
    LazyLock::new(|| libm::cos((0.25 * std::f64::consts::PI) / 180.0));

/// Whether the light's way `to` has turned far enough from `was` (both unit; `was` unset, NaN: it has) for a lighting
/// step to turn the sun: every turn draws the whole sun map again, and the sun crawls 0.07° (low) to 0.11° (at noon) a
/// half-minute step, so only every third or fourth step turns it (a shadow's tip held back by at most 0.25°).
pub fn sun_turned(to: &impl Xyz, was: &impl Xyz) -> bool {
    !(to.x() * was.x() + to.y() * was.y() + to.z() * was.z() >= *SUN_TURN_COS)
}

/// A lighting to write into, its colours and vectors made by `color` and `vector` (plain objects by default).
pub fn create_lighting<C: Rgb, V: Xyz>(
    mut color: impl FnMut() -> C,
    mut vector: impl FnMut() -> V,
) -> Lighting<C, V> {
    let mut sun_direction = vector();
    set_normalized(&mut sun_direction, 0.0, -1.0, 0.0);
    Lighting {
        sun_direction,
        sun_intensity: 1.0,
        sun_color: color(),
        sky_intensity: 1.0,
        sky_color: color(),
        ground_color: color(),
        clear_color: color(),
        zenith_color: color(),
        exposure: 1.0,
        env_intensity: 1.0,
        lamps: 0.0,
        night: 0.0,
        sun_up: 0.0,
    }
}

impl Default for Lighting<RGB, XYZ> {
    /// `createLighting()` with its default plain objects.
    fn default() -> Self {
        create_lighting(RGB::default, XYZ::default)
    }
}

fn set_normalized(v: &mut impl Xyz, x: f64, y: f64, z: f64) {
    let mut len = pmath::hypot3(x, y, z);
    if len == 0.0 || len.is_nan() {
        len = 1.0;
    }
    v.set_xyz(x / len, y / len, z / len);
}

/// `#rrggbb` as 0..1 channels (each byte / 255). The TS caches each parse; the result is the same.
fn hex(value: &str) -> [f64; 3] {
    let digits: String = value.chars().skip(1).take(6).collect();
    let v = js::parse_int(&digits, 16) as i64 as i32;
    [
        ((v >> 16) & 255) as f64 / 255.0,
        ((v >> 8) & 255) as f64 / 255.0,
        (v & 255) as f64 / 255.0,
    ]
}

fn lerp_hex(a: &str, b: &str, t: f64, out: &mut impl Rgb) {
    let x = hex(a);
    let y = hex(b);
    out.set_rgb(
        x[0] + (y[0] - x[0]) * t,
        x[1] + (y[1] - x[1]) * t,
        x[2] + (y[2] - x[2]) * t,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(deg: f64) -> XYZ {
        let r = (deg * std::f64::consts::PI) / 180.0;
        XYZ {
            x: libm::sin(r),
            y: -libm::cos(r),
            z: 0.0,
        }
    }

    #[test]
    fn held_under_a_quarter_of_a_degree_turned_past_it_and_always_from_no_way_yet() {
        assert!(!sun_turned(&way(40.2), &way(40.0)));
        assert!(sun_turned(&way(40.3), &way(40.0)));
        assert!(!sun_turned(&way(40.0), &way(40.0)));
        let nan = XYZ {
            x: f64::NAN,
            y: f64::NAN,
            z: f64::NAN,
        };
        assert!(sun_turned(&way(40.0), &nan));
    }
}
