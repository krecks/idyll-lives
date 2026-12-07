//! Image processing uniforms: a port of web/src/render/shared/imageProcessing.ts (W0-060).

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

/// The curves' three uniforms (neutral, positive, negative), RGBA each.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CurveUniforms {
    pub neutral: [f32; 4],
    pub positive: [f32; 4],
    pub negative: [f32; 4],
}

// JS `Math.min(Math.max(v, min), max)` (NaN in, NaN out).
#[allow(dead_code)] // X-03: unused until the clean-room rewrite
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

/// The colour curves' uniforms for `c`: midtones as neutral, the highlights' and shadows' differences from it.
pub fn curve_uniforms<'a>(
    c: &ColorCurveSettings,
    out: &'a mut CurveUniforms,
) -> &'a mut CurveUniforms {
    todo!("X-03 clean-room: see clean-room/spec/image-processing.md")
}

/// The vignette (multiply blend).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VignetteSettings {
    /// Strength (1.5 by default); 0 leaves the picture as it is.
    pub weight: f64,
    /// 0: an ellipse with the picture's proportions .. 1: a circle.
    pub stretch: f64,
    /// The colour the corners turn towards (linear, multiplied in before tone mapping).
    pub color: [f64; 3],
    /// The virtual camera's field of view: 0.5 rad by default, not the game camera's own.
    pub camera_fov: Option<f64>,
    pub center_x: Option<f64>,
    pub center_y: Option<f64>,
}

/// The vignette's uniforms for a picture `width` × `height` pixels (`vignette1`, `vignette2` of
/// `post.wgsl`'s `Post`).
pub fn vignette_uniforms(
    width: f64,
    height: f64,
    v: &VignetteSettings,
    out1: &mut [f32; 4],
    out2: &mut [f32; 4],
) {
    todo!("X-03 clean-room: see clean-room/spec/image-processing.md")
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
        serde_json::from_str(include_str!("../tests/golden/babylon/imageProcessing.json")).unwrap()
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
