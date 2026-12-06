//! The look: light keys by hour and grade: a port of web/src/render/look.ts (W0-057).

use std::sync::LazyLock;

use client_base::js;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::tune::tuned;

/// One time-of-day keyframe. Colours are sRGB hex; intensities are PBR units.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightKey {
    pub hour: f64,
    /// Direct sun (or moon) intensity.
    pub sun: f64,
    pub sun_color: String,
    /// Hemispheric fill: tints the ambient (golden hour, blue hour, night).
    pub sky: f64,
    pub sky_color: String,
    pub ground_color: String,
    /// Image-based lighting (sky ambient + reflections) scale.
    pub env: f64,
    /// Horizon colour: clear colour, fog and the bottom of the sky dome.
    pub clear: String,
    /// Top of the sky dome.
    pub zenith: String,
    pub exposure: f64,
    /// Interior lamps and lit windows, 0 (off) to 1 (night).
    pub lamps: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    pub keys: Vec<LightKey>,
    /// Scales the sun's elevation; lower values give longer, more dramatic shadows.
    pub sun_height: f64,
    pub contrast: f64,
    /// Multiplies the time-of-day exposure.
    pub exposure: f64,
    /// Colour grading (the colour curves' global saturation, -100..100).
    pub saturation: f64,
    /// Warm highlights / cool shadows split toning: hue (degrees) and density (0..100).
    pub highlights_hue: f64,
    pub highlights_density: f64,
    pub shadows_hue: f64,
    pub shadows_density: f64,
    /// Moonlight grade strength at night (0..1, faded in with the lamps; see pc/nightGrade.ts).
    /// Grass reflects almost no blue, so a blue moon alone renders nights dark green; the grade turns
    /// dark tones blue-grey while lamps and lit windows stay warm.
    pub night_grade: f64,
    pub vignette: f64,
    /// Distance fog / aerial haze density.
    pub fog: f64,
    /// Selection marker colours from great mood to bad mood: warm golds while things go well,
    /// periwinkle when low, coral when angry.
    pub marker: Vec<String>,
    /// Night window glow colour.
    pub window_glow: String,
    /// Interior lamp colour.
    pub lamp_color: String,
}

/// `{ hour, sun, sunColor, sky, skyColor, groundColor, env, clear, zenith, exposure, lamps }` as JSON.
#[allow(clippy::too_many_arguments)]
fn key(
    hour: f64,
    sun: f64,
    sun_color: &str,
    sky: f64,
    sky_color: &str,
    ground_color: &str,
    env: f64,
    clear: &str,
    zenith: &str,
    exposure: f64,
    lamps: f64,
) -> Value {
    json!({
        "hour": hour, "sun": sun, "sunColor": sun_color, "sky": sky, "skyColor": sky_color,
        "groundColor": ground_color, "env": env, "clear": clear, "zenith": zenith,
        "exposure": exposure, "lamps": lamps,
    })
}

/// `tuned(`key.${hour}`, k)`.
fn tuned_key(k: Value) -> Value {
    let group = format!(
        "key.{}",
        js::number_to_string(k["hour"].as_f64().expect("hour"))
    );
    tuned(&group, &k).into_owned()
}

/// Night's key without its hour (the TS `NIGHT`, itself tuned as `night`).
fn night(hour: f64) -> Value {
    let base = key(
        hour, 0.8, "#7088F2", 0.65, "#3A52C4", "#1A2050", 0.05, "#1E2C58", "#081232", 1.7, 1.0,
    );
    // The TS tunes NIGHT without its hour; the hour is not a field `night.` may name, so the whole key is tuned
    // as the group `night` and the hour put back.
    let mut out = tuned("night", &base).into_owned();
    out["hour"] = json!(hour);
    out
}

fn build() -> Look {
    let keys = vec![
        night(0.0),
        night(4.8),
        // Blue hour before dawn: the moon fades, the sky brightens to a deep blue.
        key(
            5.6, 0.15, "#8A9AE6", 0.44, "#5C6CC4", "#22284A", 0.12, "#5A6494", "#1E2C66", 1.35,
            0.85,
        ),
        // Sunrise: a low peach sun, lavender ambient.
        key(
            6.4, 1.4, "#FFB27A", 0.22, "#A6AAD8", "#3E3C40", 0.36, "#E2C0A8", "#4E6CB0", 1.16, 0.3,
        ),
        key(
            7.5, 3.0, "#FFDAB0", 0.12, "#B4C4E6", "#5B5A48", 0.64, "#DCDCD8", "#5C8ED6", 1.03, 0.0,
        ),
        // By day the sun is warm and strong and the sky's light less and bluer than the sky's picture gives it.
        key(
            9.5, 4.0, "#FFDCA8", 0.22, "#7FA8FF", "#5E6B3C", 0.68, "#C8DAEE", "#4A84D0", 1.07, 0.0,
        ),
        key(
            13.0, 4.5, "#FFE4BC", 0.22, "#7FA8FF", "#5E6B3C", 0.72, "#C9DDF0", "#3F7BCB", 1.0, 0.0,
        ),
        key(
            16.5, 4.0, "#FFD294", 0.22, "#7FA8FF", "#5E6340", 0.67, "#D2DAE6", "#5486CC", 1.07, 0.0,
        ),
        // Golden hour: golden (not red) low sun with long shadows; cool, neutral ambient.
        key(
            18.0, 3.3, "#FFBF7A", 0.12, "#A4B4DE", "#545A46", 0.64, "#E2D4C2", "#5A80C4", 1.03,
            0.05,
        ),
        // Sunset: the sun deepens to orange only as it touches the horizon.
        key(
            19.2, 2.1, "#FFA968", 0.22, "#8E9ACE", "#3E4046", 0.5, "#DDB2A0", "#4A5EA6", 1.12, 0.4,
        ),
        // Dusk / blue hour: lamps on, windows glow against a blue world.
        key(
            20.0, 0.3, "#E8A08C", 0.42, "#5464C0", "#22284A", 0.14, "#6E70A0", "#26326E", 1.3, 0.85,
        ),
        night(21.0),
        night(24.0),
    ];
    let base = json!({
        "keys": keys.into_iter().map(tuned_key).collect::<Vec<_>>(),
        "sunHeight": 0.8,
        "contrast": 1.1,
        "exposure": 1.05,
        "saturation": 14,
        "highlightsHue": 38,
        "highlightsDensity": 18,
        "shadowsHue": 222,
        "shadowsDensity": 26,
        "nightGrade": 0.85,
        "vignette": 0.8,
        "fog": 0.0032,
        "marker": ["#FFAE1F", "#FFC23D", "#FFDE94", "#7F95FF", "#F2604F"],
        "windowGlow": "#FFC27A",
        "lampColor": "#FFC27A",
    });
    let look = tuned("look", &base).into_owned();
    serde_json::from_value(look).expect("the look's shape")
}

/// Stylised realism: warm saturated sun with long golden-hour shadows, bluish ambient fill, soft
/// haze, blue moonlit nights with warm lamps. (On the dev server `?tune=` replaces values: `tune.rs`.)
pub static LOOK: LazyLock<Look> = LazyLock::new(build);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirteen_keys_by_hour() {
        let hours: Vec<f64> = LOOK.keys.iter().map(|k| k.hour).collect();
        assert_eq!(
            hours,
            [
                0.0, 4.8, 5.6, 6.4, 7.5, 9.5, 13.0, 16.5, 18.0, 19.2, 20.0, 21.0, 24.0
            ]
        );
        assert_eq!(LOOK.keys[0].sun_color, "#7088F2");
        assert_eq!(LOOK.keys[12].lamps, 1.0);
        assert_eq!(LOOK.marker.len(), 5);
        assert_eq!(LOOK.fog, 0.0032);
    }
}
