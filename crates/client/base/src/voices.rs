//! Voice presets and a voice per resident: a port of web/src/voice/voices.ts (W0-011).

use crate::js;
use serde::{Deserialize, Serialize};

/// The bundled voices: Supertonic 3's voice styles (`F1`…`M5`, fetched by `cargo fetch-voice`).
/// Names are what the creator shows (ours; the model only numbers them); `sex` picks who a voice
/// fits. Saves store the name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preset {
    pub name: &'static str,
    /// `"female"` or `"male"`.
    pub sex: &'static str,
    /// The model's voice style.
    pub style: &'static str,
    /// The voice's median pitch, Hz (measured on the check's lines, 2026-10-12): children's voices aim for a pitch from it.
    pub f0: f64,
}

const fn preset(name: &'static str, sex: &'static str, style: &'static str, f0: f64) -> Preset {
    Preset {
        name,
        sex,
        style,
        f0,
    }
}

pub const PRESETS: [Preset; 10] = [
    preset("Ada", "female", "F1", 188.0),
    preset("Bea", "female", "F2", 216.0),
    preset("Cleo", "female", "F3", 164.0),
    preset("Dora", "female", "F4", 193.0),
    preset("Elsie", "female", "F5", 158.0),
    preset("Arlo", "male", "M1", 117.0),
    preset("Ben", "male", "M2", 87.0),
    preset("Cal", "male", "M3", 97.0),
    preset("Dex", "male", "M4", 112.0),
    preset("Ezra", "male", "M5", 91.0),
];

/// The preset with this name, or None.
pub fn preset_by_name(name: Option<&str>) -> Option<Preset> {
    let name = name?;
    PRESETS.iter().find(|p| p.name == name).copied()
}

/// A voice: the model's voice style and speed, and the pitch and size put onto each finished line.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceParams {
    /// Supertonic's voice style (`Preset.style`).
    pub style: String,
    /// Pitch, size (above 1 smaller) and speaking rate (above 1 faster): factors.
    pub pitch: f64,
    pub depth: f64,
    pub speed: f64,
}

/// A voice chosen in the household creator (`appearance.voice`): factors on the generated voice,
/// 1 (or missing) being as generated, so it still changes as the resident grows up. Residents
/// without one (all older saves, neighbours, newcomers, babies) have the generated voice. Fields
/// are only ever added, so older choices load as they were.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceChoice {
    /// Higher or lower than the generated voice (`VOICE_RANGE.pitch`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// Faster or slower (`VOICE_RANGE.speed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// Larger (below 1) or smaller (above 1) than the generated voice (`VOICE_RANGE.depth`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// More or less expressive: Pocket TTS's temperature, no longer used (Supertonic has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expressive: Option<f64>,
    /// Stands in for the resident id in the generated voice: someone made in the creator has no id
    /// until they move in, and the voice heard there must be the one they keep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<f64>,
    /// A bundled voice (`PRESETS` name) as a teen's or grown-up's voice; missing: the generated one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// A player's recording for Pocket TTS to speak like: no longer used; such residents get the generated voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<serde_json::Value>,
    /// A KittenTTS voice (by index): no longer used; such residents get the generated voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<f64>,
}

/// 0..1 from an integer and a salt (a small integer hash, stable across sessions). Exported as `hashUnit`.
pub fn hash_unit(id: f64, salt: f64) -> f64 {
    let a = js::to_int32(id * f64::from(0x9e37_79b1_u32));
    let b = js::to_int32(salt * f64::from(0x85eb_ca6b_u32));
    let mut h = a ^ b;
    h = js::imul(h ^ ((h as u32) >> 16) as i32, 0x7feb_352d);
    h = js::imul(h ^ ((h as u32) >> 15) as i32, 0x846c_a68b_u32 as i32);
    h ^= ((h as u32) >> 16) as i32;
    f64::from(h as u32) / 4_294_967_296.0
}

type Range = [f64; 2];

/// How far a chosen voice may stray from the generated one: about two semitones, a little faster or slower, larger or smaller.
pub const VOICE_RANGE_PITCH: Range = [0.88, 1.12];
pub const VOICE_RANGE_SPEED: Range = [0.88, 1.12];
pub const VOICE_RANGE_DEPTH: Range = [0.92, 1.08];
/// And where it stops, so a deep elder made lower or a child made higher still sounds pleasant.
const PITCH_LIMITS: Range = [0.5, 1.5];
const SPEED_LIMITS: Range = [0.8, 1.2];
const DEPTH_LIMITS: Range = [0.78, 1.16];

/// A generated voice per group: pitch and depth ranges (factors on the bundled voice).
struct Group {
    pitch: Range,
    depth: Range,
}

#[derive(Clone, Copy, PartialEq)]
enum Sex {
    Male,
    Female,
    Other,
}

/// The bundled voices are real men's and women's: small spreads around them.
const ADULT: Group = Group {
    pitch: [0.94, 1.06],
    depth: [0.97, 1.03],
};
/// Teens: the same voices a little higher and smaller.
const TEEN: Group = Group {
    pitch: [1.04, 1.12],
    depth: [1.03, 1.07],
};
/// Children of any gender: a woman's voice raised to 245–290 Hz (`Preset.f0`) and made smaller;
/// only the higher women's voices, so none is raised by more than about half.
const CHILD_F0: Range = [245.0, 290.0];
const CHILD_MIN_F0: f64 = 180.0;
const CHILD_DEPTH: Range = [1.05, 1.12];

fn clamp(v: f64, [lo, hi]: Range) -> f64 {
    // Math.min(hi, Math.max(lo, v)): NaN propagates.
    let m = if v.is_nan() || lo.is_nan() {
        f64::NAN
    } else {
        lo.max(v)
    };
    if m.is_nan() || hi.is_nan() {
        f64::NAN
    } else {
        hi.min(m)
    }
}
fn lerp([lo, hi]: Range, t: f64) -> f64 {
    lo + (hi - lo) * t
}
/// A stored factor, or 1 for a missing or broken one (the appearance is free-form JSON).
fn factor(v: Option<f64>, range: Range) -> f64 {
    match v {
        Some(v) if v.is_finite() => clamp(v, range),
        _ => 1.0,
    }
}
fn sex_of(gender: Option<&str>) -> Sex {
    match gender {
        Some("male") => Sex::Male,
        Some("female") => Sex::Female,
        _ => Sex::Other,
    }
}

/// Whether a life stage has a child's voice (babies don't speak; they're voiced as the child they'll be).
pub fn child_voice(stage: Option<&str>) -> bool {
    matches!(stage, Some("child" | "baby"))
}

/// The bundled voice a stored choice names, if it's one we have.
pub fn chosen_preset(choice: Option<&VoiceChoice>) -> Option<&'static str> {
    preset_by_name(choice.and_then(|c| c.preset.as_deref())).map(|p| p.name)
}

/// The bundled voices that fit a gender (all for others), by name.
pub fn presets_for(gender: Option<&str>) -> Vec<&'static str> {
    let sex = sex_of(gender);
    PRESETS
        .iter()
        .filter(|p| sex == Sex::Other || (sex == Sex::Male) == (p.sex == "male"))
        .map(|p| p.name)
        .collect()
}

/// The bundled voice a resident speaks with when nothing is chosen (children: a woman's).
fn generated_preset(key: f64, sex: Sex, child: bool) -> Preset {
    let pool: Vec<Preset> = PRESETS
        .iter()
        .filter(|p| {
            if child {
                p.sex == "female" && p.f0 >= CHILD_MIN_F0
            } else {
                sex == Sex::Other || (sex == Sex::Male) == (p.sex == "male")
            }
        })
        .copied()
        .collect();
    pool[(hash_unit(key, 4.0) * pool.len() as f64).floor() as usize]
}

/// The resident's voice at this life stage.
pub fn voice_for(
    id: f64,
    gender: Option<&str>,
    stage: Option<&str>,
    choice: Option<&VoiceChoice>,
) -> VoiceParams {
    let key = match choice.and_then(|c| c.seed) {
        Some(s) if s.is_finite() && s.fract() == 0.0 => s,
        _ => id,
    };
    let p = hash_unit(key, 1.0);
    // Size follows pitch a little (lower voices tend to be larger), with its own spread.
    let d = 0.65 * hash_unit(key, 3.0) + 0.35 * p;
    let mut speed = 0.88 + hash_unit(key, 2.0) * 0.24;
    let sex = sex_of(gender);
    // Babies don't speak (they're heard as the child they'll be); children sound alike whatever their gender.
    let child = child_voice(stage);
    let chosen = if child {
        None
    } else {
        preset_by_name(chosen_preset(choice))
    };
    let preset = chosen.unwrap_or_else(|| generated_preset(key, sex, child));
    let mut pitch;
    let mut depth;
    if child {
        pitch = lerp(CHILD_F0, p) / preset.f0;
        depth = lerp(CHILD_DEPTH, d);
    } else {
        let group = if stage == Some("teen") { TEEN } else { ADULT };
        pitch = lerp(group.pitch, p);
        depth = lerp(group.depth, d);
    }
    match stage {
        Some("child" | "baby") => speed *= 1.04,
        Some("elder") => {
            // Older women's voices drop; older men's rise a little and thin out; everyone slower.
            pitch *= if sex == Sex::Male { 1.04 } else { 0.93 };
            depth *= if sex == Sex::Male { 1.02 } else { 0.98 };
            speed *= 0.92;
        }
        _ => {}
    }
    if let Some(c) = choice {
        pitch = clamp(pitch * factor(c.pitch, VOICE_RANGE_PITCH), PITCH_LIMITS);
        depth = clamp(depth * factor(c.depth, VOICE_RANGE_DEPTH), DEPTH_LIMITS);
        speed = clamp(speed * factor(c.speed, VOICE_RANGE_SPEED), SPEED_LIMITS);
    }
    VoiceParams {
        style: preset.style.to_string(),
        pitch,
        depth,
        speed,
    }
}

/// Line tone on top of the resident's voice, on the line itself (the size stays): pitch and speed.
pub fn with_tone(v: &VoiceParams, tone: Option<&str>) -> VoiceParams {
    let t = |pitch: f64, speed: f64| VoiceParams {
        pitch: v.pitch * pitch,
        speed: v.speed * speed,
        ..v.clone()
    };
    match tone {
        Some("happy") => t(1.06, 1.06),
        Some("angry") => t(1.04, 1.12),
        Some("sad") => t(0.94, 0.9),
        Some("flirty") => t(0.97, 0.94),
        _ => v.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_lookup() {
        assert_eq!(PRESETS.len(), 10);
        assert_eq!(preset_by_name(Some("Ezra")).unwrap().f0, 91.0);
        assert!(preset_by_name(Some("Nobody")).is_none());
        assert!(preset_by_name(None).is_none());
        assert_eq!(
            presets_for(Some("male")),
            ["Arlo", "Ben", "Cal", "Dex", "Ezra"]
        );
        assert_eq!(presets_for(Some("female")).len(), 5);
        assert_eq!(presets_for(None).len(), 10);
    }

    #[test]
    fn hash_unit_is_in_range_and_stable() {
        assert_eq!(hash_unit(0.0, 0.0), 0.0);
        for id in 0..200 {
            let u = hash_unit(f64::from(id), 1.0);
            assert!((0.0..1.0).contains(&u));
            assert_eq!(u, hash_unit(f64::from(id), 1.0));
        }
    }

    #[test]
    fn voices_stay_in_limits() {
        for id in 0..100 {
            for stage in [
                None,
                Some("child"),
                Some("baby"),
                Some("teen"),
                Some("adult"),
                Some("elder"),
            ] {
                for g in [Some("male"), Some("female"), None] {
                    let v = voice_for(f64::from(id), g, stage, None);
                    assert!(PRESETS.iter().any(|p| p.style == v.style));
                    assert!(
                        v.pitch > 0.5
                            && v.pitch < 1.8
                            && v.depth > 0.9
                            && v.depth < 1.2
                            && v.speed > 0.7
                            && v.speed < 1.2
                    );
                    if child_voice(stage) {
                        assert!(
                            PRESETS
                                .iter()
                                .any(|p| p.style == v.style && p.sex == "female" && p.f0 >= 180.0)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn choice_preset_seed_and_limits() {
        let c = VoiceChoice {
            preset: Some("Ben".into()),
            pitch: Some(10.0),
            speed: Some(f64::NAN),
            seed: Some(7.0),
            ..Default::default()
        };
        let v = voice_for(1.0, Some("male"), Some("adult"), Some(&c));
        assert_eq!(v.style, "M2");
        let plain = voice_for(7.0, Some("male"), Some("adult"), None);
        assert_eq!(v.speed, plain.speed);
        assert!(v.pitch <= 1.5);
        // A child ignores the chosen preset.
        let k = voice_for(1.0, Some("male"), Some("child"), Some(&c));
        assert_ne!(k.style, "M2");
        assert_eq!(chosen_preset(Some(&c)), Some("Ben"));
    }

    #[test]
    fn tone() {
        let v = VoiceParams {
            style: "F1".into(),
            pitch: 1.0,
            depth: 1.0,
            speed: 1.0,
        };
        assert_eq!(
            with_tone(&v, Some("happy")),
            VoiceParams {
                style: "F1".into(),
                pitch: 1.06,
                depth: 1.0,
                speed: 1.06
            }
        );
        assert_eq!(with_tone(&v, Some("sad")).speed, 0.9);
        assert_eq!(with_tone(&v, Some("other")), v);
        assert_eq!(with_tone(&v, None), v);
    }

    /// Values from `bun -e` over web/src/voice/voices.ts.
    #[test]
    fn golden_from_ts() {
        let cases = [
            (
                1.0,
                Some("male"),
                Some("adult"),
                "M1",
                1.05050987187773,
                0.998937194832135,
                0.9697170993126929,
            ),
            (
                2.0,
                Some("female"),
                Some("adult"),
                "F5",
                0.9564479778241366,
                0.9859299599661026,
                1.0803345569968223,
            ),
            (
                3.0,
                None,
                None,
                "F2",
                1.0245007464289666,
                1.0100066810813733,
                0.9740750614926219,
            ),
            (
                17.0,
                Some("male"),
                Some("child"),
                "F1",
                1.3053006161762244,
                1.077759755440755,
                0.9326361460834742,
            ),
            (
                42.0,
                Some("female"),
                Some("teen"),
                "F4",
                1.0758510009199382,
                1.0426444529709407,
                1.059032626505941,
            ),
            (
                99.0,
                Some("male"),
                Some("elder"),
                "M1",
                1.0489515576913953,
                1.0336574332739739,
                0.9160689885497093,
            ),
            (
                1234.0,
                Some("female"),
                Some("elder"),
                "F5",
                0.9326786108826288,
                0.9748855688050715,
                0.886187119666487,
            ),
            (
                7.0,
                Some("male"),
                Some("baby"),
                "F2",
                1.2312866053630218,
                1.101139142644941,
                1.1538728457644583,
            ),
            (
                500.0,
                None,
                Some("adult"),
                "F1",
                1.0207733951695264,
                1.00317064443836,
                1.09136324563995,
            ),
            (
                65535.0,
                Some("female"),
                Some("child"),
                "F1",
                1.3421834512004391,
                1.0714032584879316,
                0.9303919150143862,
            ),
            (
                8.0,
                Some("male"),
                Some("teen"),
                "M3",
                1.0667315822280945,
                1.047979233135935,
                0.9802381735853851,
            ),
            (
                31337.0,
                Some("female"),
                None,
                "F3",
                1.0358145355060697,
                1.018394200735027,
                0.9385380152054131,
            ),
        ];
        for (id, g, s, style, pitch, depth, speed) in cases {
            assert_eq!(
                voice_for(id, g, s, None),
                VoiceParams {
                    style: style.into(),
                    pitch,
                    depth,
                    speed
                },
                "{id}"
            );
        }
        let v = voice_for(42.0, Some("female"), Some("adult"), None);
        let tones = [
            ("happy", 1.0534030914627017, 1.1225745840962975),
            ("angry", 1.0335275614351034, 1.1861165416866541),
            ("sad", 0.9341499112971127, 0.953129363855347),
            ("flirty", 0.9639632063385098, 0.9954906689155846),
        ];
        for (t, pitch, speed) in tones {
            assert_eq!(
                with_tone(&v, Some(t)),
                VoiceParams {
                    style: "F4".into(),
                    pitch,
                    depth: 0.9889666794564109,
                    speed
                },
                "{t}"
            );
        }
        let c = VoiceChoice {
            preset: Some("Ben".into()),
            pitch: Some(1.3),
            speed: Some(0.8),
            depth: Some(1.05),
            seed: Some(9.0),
            ..Default::default()
        };
        let want = VoiceParams {
            style: "M2".into(),
            pitch: 1.165336210912466,
            depth: 1.0423297880604747,
            speed: 0.8996529921248555,
        };
        assert_eq!(voice_for(5.0, Some("male"), Some("adult"), Some(&c)), want);
        assert_eq!(hash_unit(12345.0, 3.0), 0.3426757249981165);
        assert_eq!(hash_unit(7.0, 1.0), 0.4657312612980604);
    }
}
