//! Image processing uniforms: a port of web/src/render/shared/imageProcessing.ts (W0-060).
//! Holds code ported from Babylon.js 9.30 (Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and
//! notice are in crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt).

use serde::Deserialize;

/// The colour curves (hue in degrees 0..360; density, saturation and exposure -100..100).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorCurveSettings {
    pub global_hue: f64,
    pub global_density: f64,
    pub global_saturation: f64,
    pub global_exposure: f64,
    pub highlights_hue: f64,
    pub highlights_density: f64,
    pub highlights_saturation: f64,
    pub highlights_exposure: f64,
    pub midtones_hue: f64,
    pub midtones_density: f64,
    pub midtones_saturation: f64,
    pub midtones_exposure: f64,
    pub shadows_hue: f64,
    pub shadows_density: f64,
    pub shadows_saturation: f64,
    pub shadows_exposure: f64,
}

/// A new `ColorCurves`' settings: no change to the picture.
pub const NEUTRAL_CURVES: ColorCurveSettings = ColorCurveSettings {
    global_hue: 30.0,
    global_density: 0.0,
    global_saturation: 0.0,
    global_exposure: 0.0,
    highlights_hue: 30.0,
    highlights_density: 0.0,
    highlights_saturation: 0.0,
    highlights_exposure: 0.0,
    midtones_hue: 30.0,
    midtones_density: 0.0,
    midtones_saturation: 0.0,
    midtones_exposure: 0.0,
    shadows_hue: 30.0,
    shadows_density: 0.0,
    shadows_saturation: 0.0,
    shadows_exposure: 0.0,
};

/// The curves' three uniforms (`vCameraColorCurveNeutral`, `...Positive`, `...Negative`), RGBA each.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CurveUniforms {
    pub neutral: [f32; 4],
    pub positive: [f32; 4],
    pub negative: [f32; 4],
}

// JS `Math.min(Math.max(v, min), max)` (NaN in, NaN out).
fn clamp(v: f64, min: f64, max: f64) -> f64 {
    let a = if v.is_nan() || min.is_nan() {
        f64::NAN
    } else {
        v.max(min)
    };
    if a.is_nan() || max.is_nan() {
        f64::NAN
    } else {
        a.min(max)
    }
}

/// `ColorCurves._ApplyColorGradingSliderNonlinear`: finer control near 0.
fn slider_nonlinear(value: f64) -> f64 {
    let value = value / 100.0;
    let mut x = libm::pow(value.abs(), 2.0);
    if value < 0.0 {
        x *= -1.0;
    }
    x * 100.0
}

/// `ColorCurves._FromHSBToRef` (alpha 1).
fn from_hsb(hue: f64, saturation: f64, brightness: f64, out: &mut [f64; 4]) {
    let mut h = clamp(hue, 0.0, 360.0);
    let s = clamp(saturation / 100.0, 0.0, 1.0);
    let v = clamp(brightness / 100.0, 0.0, 1.0);
    if s == 0.0 {
        out[0] = v;
        out[1] = v;
        out[2] = v;
    } else {
        h /= 60.0;
        let i = h.floor();
        let f = h - i;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * f);
        let t = v * (1.0 - s * (1.0 - f));
        let rgb = if i == 0.0 {
            [v, t, p]
        } else if i == 1.0 {
            [q, v, p]
        } else if i == 2.0 {
            [p, v, t]
        } else if i == 3.0 {
            [p, q, v]
        } else if i == 4.0 {
            [t, p, v]
        } else {
            [v, p, q]
        };
        out[0] = rgb[0];
        out[1] = rgb[1];
        out[2] = rgb[2];
    }
    out[3] = 1.0;
}

/// `ColorCurves._getColorGradingDataToRef`: one band's filter colour (RGB) and saturation (A).
fn band(hue: f64, density: f64, saturation: f64, exposure: f64, out: &mut [f64; 4]) {
    let mut hue = clamp(hue, 0.0, 360.0);
    let mut density = clamp(density, -100.0, 100.0);
    let saturation = clamp(saturation, -100.0, 100.0);
    let mut exposure = clamp(exposure, -100.0, 100.0);
    // At most a 50 % filter, finer for small values.
    density = slider_nonlinear(density) * 0.5;
    exposure = slider_nonlinear(exposure);
    if density < 0.0 {
        density *= -1.0;
        hue = (hue + 180.0) % 360.0;
    }
    from_hsb(hue, density, 50.0 + 0.25 * exposure, out);
    out[0] *= 2.0;
    out[1] *= 2.0;
    out[2] *= 2.0;
    out[3] = 1.0 + 0.01 * saturation;
}

/// The colour curves' uniforms for `c` (`ColorCurves._bind`): midtones as neutral, the highlights' and shadows' differences from it.
pub fn curve_uniforms<'a>(
    c: &ColorCurveSettings,
    out: &'a mut CurveUniforms,
) -> &'a mut CurveUniforms {
    let mut global = [0.0; 4];
    let mut tmp = [0.0; 4];
    let mut high = [0.0; 4];
    let mut mid = [0.0; 4];
    let mut low = [0.0; 4];
    band(
        c.global_hue,
        c.global_density,
        c.global_saturation,
        c.global_exposure,
        &mut global,
    );
    band(
        c.highlights_hue,
        c.highlights_density,
        c.highlights_saturation,
        c.highlights_exposure,
        &mut tmp,
    );
    for i in 0..4 {
        high[i] = tmp[i] * global[i];
    }
    band(
        c.midtones_hue,
        c.midtones_density,
        c.midtones_saturation,
        c.midtones_exposure,
        &mut tmp,
    );
    for i in 0..4 {
        mid[i] = tmp[i] * global[i];
    }
    band(
        c.shadows_hue,
        c.shadows_density,
        c.shadows_saturation,
        c.shadows_exposure,
        &mut tmp,
    );
    for i in 0..4 {
        low[i] = tmp[i] * global[i];
    }
    for i in 0..4 {
        out.neutral[i] = mid[i] as f32;
        out.positive[i] = (high[i] - mid[i]) as f32;
        out.negative[i] = (mid[i] - low[i]) as f32;
    }
    out
}

/// The vignette (multiply blend).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VignetteSettings {
    /// Strength (`vignetteWeight`, 1.5 by default); 0 leaves the picture as it is.
    pub weight: f64,
    /// 0: an ellipse with the picture's proportions .. 1: a circle (`vignetteStretch`).
    pub stretch: f64,
    /// The colour the corners turn towards (linear, multiplied in before tone mapping).
    pub color: [f64; 3],
    /// `vignetteCameraFov`: 0.5 rad by default (the original's default), not the camera's own.
    pub camera_fov: Option<f64>,
    pub center_x: Option<f64>,
    pub center_y: Option<f64>,
}

/// The vignette's uniforms for a picture `width` × `height` pixels (`vignetteSettings1`: scale and
/// offset of the centred view position; `vignetteSettings2`: colour and power).
pub fn vignette_uniforms(
    width: f64,
    height: f64,
    v: &VignetteSettings,
    out1: &mut [f32; 4],
    out2: &mut [f32; 4],
) {
    let aspect = width / height.max(1.0);
    let mut scale_y = libm::tan(v.camera_fov.unwrap_or(0.5) * 0.5);
    let mut scale_x = scale_y * aspect;
    let mean = (scale_x * scale_y).sqrt();
    scale_x = scale_x * (1.0 - v.stretch) + mean * v.stretch;
    scale_y = scale_y * (1.0 - v.stretch) + mean * v.stretch;
    out1[0] = scale_x as f32;
    out1[1] = scale_y as f32;
    out1[2] = (-scale_x * v.center_x.unwrap_or(0.0)) as f32;
    out1[3] = (-scale_y * v.center_y.unwrap_or(0.0)) as f32;
    out2[0] = v.color[0] as f32;
    out2[1] = v.color[1] as f32;
    out2[2] = v.color[2] as f32;
    out2[3] = (-2.0 * v.weight) as f32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Curves {
        settings: ColorCurveSettings,
        neutral: Vec<f64>,
        positive: Vec<f64>,
        negative: Vec<f64>,
    }
    #[derive(Deserialize)]
    struct Vig {
        w: f64,
        h: f64,
        weight: f64,
        stretch: f64,
        color: [f64; 3],
        settings1: Vec<f64>,
        settings2: Vec<f64>,
    }
    #[derive(Deserialize)]
    struct Fixture {
        look: Curves,
        neutral: Curves,
        curves: Vec<Curves>,
        vignette: Vec<Vig>,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(include_str!(
            "../tests/golden/babylon/imageProcessing.json"
        ))
        .unwrap()
    }

    fn close(a: &[f32], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        for i in 0..a.len() {
            assert!((a[i] as f64 - b[i]).abs() < 1e-6, "{} vs {}", a[i], b[i]);
        }
    }

    fn same(c: &Curves) {
        let mut u = CurveUniforms::default();
        curve_uniforms(&c.settings, &mut u);
        close(&u.neutral, &c.neutral);
        close(&u.positive, &c.positive);
        close(&u.negative, &c.negative);
    }

    #[test]
    fn the_looks_colour_curves_as_they_were_when_recorded() {
        same(&fixture().look);
    }

    #[test]
    fn neutral_curves_leave_the_picture_as_it_is() {
        same(&fixture().neutral);
        let mut u = CurveUniforms::default();
        curve_uniforms(&NEUTRAL_CURVES, &mut u);
        close(&u.neutral, &[1.0, 1.0, 1.0, 1.0]);
        close(&u.positive, &[0.0; 4]);
        close(&u.negative, &[0.0; 4]);
    }

    #[test]
    fn curves_over_their_whole_range() {
        let f = fixture();
        assert_eq!(f.curves.len(), 60);
        for c in &f.curves {
            same(c);
        }
    }

    #[test]
    fn the_games_vignette_and_others_at_several_picture_sizes() {
        let f = fixture();
        assert_eq!(f.vignette.len(), 16);
        for v in &f.vignette {
            let (mut one, mut two) = ([0.0f32; 4], [0.0f32; 4]);
            let s = VignetteSettings {
                weight: v.weight,
                stretch: v.stretch,
                color: v.color,
                camera_fov: None,
                center_x: None,
                center_y: None,
            };
            vignette_uniforms(v.w, v.h, &s, &mut one, &mut two);
            close(&one, &v.settings1);
            close(&two, &v.settings2);
        }
    }
}
