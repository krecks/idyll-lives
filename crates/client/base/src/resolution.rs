//! Render scale from the chosen resolution: a port of web/src/render/shared/resolution.ts:1-33 (W0-021).

// `Resolution` is the union 720 | 1080 | 1440 | 2160; as a number it is an `f64` (a setting that is none of them is
// still representable, as in the TS test `0.8 as never`).

/// The resolutions offered: lines of pixels drawn.
pub const RESOLUTIONS: [f64; 4] = [720.0, 1080.0, 1440.0, 2160.0];
/// A resolution setting (one of `RESOLUTIONS` when valid).
pub type Resolution = f64;
/// The resolution a new player starts with.
pub const DEFAULT_RESOLUTION: Resolution = 1080.0;

/// Whether a number is one of the four resolutions.
pub fn is_resolution(value: f64) -> bool {
    RESOLUTIONS.contains(&value)
}

/// `isResolution(value: unknown)` for a parsed JSON value: only a number equal to one of the four.
pub fn is_resolution_value(value: &serde_json::Value) -> bool {
    value.as_f64().is_some_and(is_resolution)
}

/// The share of the canvas's device pixels to draw along each side, for a canvas `height` device pixels
/// tall: the setting's lines, at most every line the canvas has (1).
pub fn render_scale(height: f64, resolution: Resolution) -> f64 {
    if height.is_nan() || height <= 0.0 {
        return 1.0;
    }
    let lines = if is_resolution(resolution) {
        resolution
    } else {
        DEFAULT_RESOLUTION
    };
    (lines / height).min(1.0)
}

// not ported: `watchPixelRatio` (browser).

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, x: f64) -> bool {
        (a - x).abs() < 0.005
    }

    #[test]
    fn a_canvas_taller_than_the_setting_is_drawn_at_its_lines_scaled_up() {
        assert!(close(render_scale(1600.0, 1080.0), 0.675));
        assert!(close(render_scale(1600.0, 720.0), 0.45));
        assert!(close(render_scale(1600.0, 1440.0), 0.9));
        assert_eq!(render_scale(2160.0, 1080.0), 0.5);
        assert_eq!(render_scale(2160.0, 2160.0), 1.0);
    }

    #[test]
    fn never_more_than_the_canvas_has() {
        assert_eq!(render_scale(1080.0, 1440.0), 1.0);
        assert_eq!(render_scale(1080.0, 2160.0), 1.0);
        assert_eq!(render_scale(700.0, 1080.0), 1.0);
    }

    #[test]
    fn no_canvas_yet_or_a_setting_that_is_none_of_them_draws_as_1080p_would() {
        assert_eq!(render_scale(0.0, 1080.0), 1.0);
        assert_eq!(render_scale(2160.0, 0.8), 0.5);
    }

    #[test]
    fn only_the_four_resolutions_are_settings() {
        assert!(
            [720.0, 1080.0, 1440.0, 2160.0]
                .into_iter()
                .all(is_resolution)
        );
        assert!(!is_resolution(1.0));
        assert!(!is_resolution_value(&serde_json::json!("auto")));
        assert!(!is_resolution(900.0));
        assert!(is_resolution_value(&serde_json::json!(1440)));
    }
}
