//! Settings: defaults, migrations, clamps: a port of web/src/settings/settings.svelte.ts:10-250,337-347 (W0-022).

use crate::js;
use crate::quality::{GraphicsPreset, RenderQuality, quality};
use crate::render_types::Shading;
use crate::resolution::{DEFAULT_RESOLUTION, Resolution, is_resolution_value};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// `graphics` and `shading` as the stored JSON writes them (their types are another unit's and have no serde).
mod names {
    use super::{GraphicsPreset, Shading};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub mod graphics {
        use super::*;
        pub fn serialize<S: Serializer>(v: &GraphicsPreset, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(match v {
                GraphicsPreset::Low => "low",
                GraphicsPreset::Medium => "medium",
                GraphicsPreset::High => "high",
            })
        }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<GraphicsPreset, D::Error> {
            match String::deserialize(d)?.as_str() {
                "low" => Ok(GraphicsPreset::Low),
                "medium" => Ok(GraphicsPreset::Medium),
                "high" => Ok(GraphicsPreset::High),
                other => Err(D::Error::custom(format!("unknown preset {other}"))),
            }
        }
    }

    pub mod shading {
        use super::*;
        pub fn serialize<S: Serializer>(v: &Shading, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(match v {
                Shading::Soft => "soft",
                Shading::Classic => "classic",
            })
        }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Shading, D::Error> {
            match String::deserialize(d)?.as_str() {
                "soft" => Ok(Shading::Soft),
                "classic" => Ok(Shading::Classic),
                other => Err(D::Error::custom(format!("unknown shading {other}"))),
            }
        }
    }
}

/// `directorPace`: how often the watching camera moves on: `calm` lingers, `lively` cuts sooner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DirectorPace {
    Calm,
    Lively,
}

/// `directControl`: `inspect` looks at a resident first (commands from their panel); `always` gives orders straight away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DirectControl {
    Inspect,
    Always,
}

/// `voiceLanguage`: English only, for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceLanguage {
    #[serde(rename = "en")]
    En,
}

/// `voiceDevice` and `llmDevice`: `auto` uses the graphics card and steps down to the processor; `gpu` and `cpu` keep
/// the player's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Auto,
    Cpu,
    Gpu,
}

/// `voiceWriter`: `lines`, the hand-written ones; `llm`, a small language model in the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceWriter {
    Lines,
    Llm,
}

/// Player settings, persisted per browser in localStorage. Some apply live; the ones
/// listed in `RESTART_KEYS` take effect the next time a game is started or loaded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The graphics preset (`render/quality.ts`): Medium unless chosen.
    #[serde(with = "names::graphics")]
    pub graphics: GraphicsPreset,
    /// How lit surfaces are drawn (`render/pc/shaders/softLook.ts`): `classic`, physically based shading (the
    /// default since 0.8.0: skin, grass and wood keep their own colours); or `soft`, the painterly shading that
    /// was the default before. Applies live.
    #[serde(with = "names::shading")]
    pub shading: Shading,
    /// Lines of pixels drawn: 720p, 1080p, 1440p or 2160p, at most the screen's own (`render/shared/resolution.ts`).
    pub resolution: Resolution,
    /// Frames per second at most (saves power and heat; 60 unless chosen); 0: no cap.
    pub fps_cap: f64,
    pub autonomy: bool,
    /// 0 disables autosave.
    pub autosave_minutes: f64,
    pub camera_sensitivity: f64,
    pub ui_scale: f64,
    pub clock24h: bool,
    pub show_fps: bool,
    pub reduced_motion: bool,
    /// Interface sounds (buying, building, picking things up).
    pub sound: bool,
    /// The interface sounds' volume, 0..1 (under `sound`).
    pub effects_volume: f64,
    /// Seconds without input before the camera starts watching on its own; 0: never.
    pub director_delay: f64,
    /// How often the watching camera moves on: `calm` lingers, `lively` cuts sooner.
    pub director_pace: DirectorPace,
    /// Fade the interface while the camera watches on its own.
    pub hide_hud_while_watching: bool,
    /// Slow down to normal speed for big moments (a first kiss, a new job, a fight at home).
    pub auto_slow: bool,
    /// Super speed by itself while everyone at home sleeps or is out (the name is the setting's from before super speed).
    pub skip_quiet_hours: bool,
    /// The game pauses while another window has focus (and plays on when it's back).
    pub pause_on_blur: bool,
    /// Clicking residents and the floor: `inspect` looks at a resident first (commands from their
    /// panel); `always` gives orders straight away, as before.
    pub direct_control: DirectControl,
    /// Residents speak out loud. Downloads the voice model when first on.
    pub voices: bool,
    /// Language residents speak (English only, for now).
    pub voice_language: VoiceLanguage,
    /// Where the voice model runs: `auto` uses the graphics card and steps down to the processor
    /// when it is missing or too slow; `gpu` and `cpu` keep the player's choice. Applies live.
    pub voice_device: Device,
    /// 0..1.
    pub voice_volume: f64,
    /// Who writes residents' lines: `lines`, the hand-written ones; `llm`, a small language model
    /// in the browser, from who they are and what's going on (`talk/`; downloads the model).
    pub voice_writer: VoiceWriter,
    /// Where the language model runs: `auto` uses the graphics card and steps down to the processor
    /// when it is missing or the device test finds it too slow; `gpu` and `cpu` keep the player's choice.
    pub llm_device: Device,
    /// Spoken lines also show as text in the speech bubble.
    pub subtitles: bool,
    /// Birds, crickets, the wind, things in use at home, footsteps, cars passing and the town from above (audio/world.ts).
    pub world_sound: bool,
    /// 0..1.
    pub world_volume: f64,
    /// The music's volume (the stereo, the radio, dancing, instruments playing a tune), 0..1 (in the world's); 0: no music.
    pub music_volume: f64,
    /// Every sound, 0..1.
    pub master_volume: f64,
    /// Silent while another window has focus (sound always stops while the tab is hidden).
    pub mute_in_background: bool,
    /// First-use tips already dismissed (ids from `FirstTip`).
    pub tips_seen: Vec<String>,
}

/// The settings that take effect the next time a game is started or loaded (the stored names).
/// (The TS client's `renderer` setting, its WebGL2 switch, is dropped: WebGPU only. A stored value is ignored.)
pub const RESTART_KEYS: [&str; 1] = ["graphics"];

/// Legacy key from the project's old name; kept so saves survive (and settings with them).
pub const STORAGE_KEY: &str = "open-sims-wasm.settings";

pub const DEFAULT_SETTINGS: Settings = Settings {
    graphics: GraphicsPreset::Medium,
    shading: Shading::Classic,
    resolution: DEFAULT_RESOLUTION,
    fps_cap: 60.0,
    autonomy: true,
    autosave_minutes: 5.0,
    camera_sensitivity: 1.0,
    ui_scale: 1.0,
    clock24h: true,
    show_fps: false,
    reduced_motion: false,
    sound: true,
    effects_volume: 1.0,
    director_delay: 20.0,
    director_pace: DirectorPace::Calm,
    hide_hud_while_watching: false,
    auto_slow: true,
    skip_quiet_hours: true,
    pause_on_blur: false,
    direct_control: DirectControl::Inspect,
    voices: false,
    voice_language: VoiceLanguage::En,
    voice_device: Device::Auto,
    voice_volume: 0.8,
    voice_writer: VoiceWriter::Lines,
    llm_device: Device::Auto,
    subtitles: true,
    world_sound: true,
    world_volume: 0.6,
    music_volume: 0.6,
    master_volume: 1.0,
    mute_in_background: true,
    tips_seen: Vec::new(),
};

/// JavaScript's truthiness of a parsed JSON value (`!old.ambientOcclusion`); a missing key is `undefined`.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `OldGraphics`: graphics settings before the three presets (0.1): the quality preset, then its parts set one by
/// one (`quality`, `resolutionScale`, `shadowDetail`, `antiAliasing`, `allLamps`, `mirrors`, `ambientOcclusion`),
/// read from the stored object.
pub type OldGraphics = Map<String, Value>;

/// The preset for graphics settings from before the presets were fixed: Low if they were Low (the
/// old quality preset, or the parts as the old Low set them), anything else Medium (High and the old
/// defaults too: Medium is everyone's default now).
pub fn migrate_graphics(old: &OldGraphics) -> GraphicsPreset {
    let is = |k: &str, v: Value| old.get(k) == Some(&v);
    let number = |k: &str, n: f64| old.get(k).and_then(Value::as_f64) == Some(n);
    if is("quality", Value::from("low")) {
        return GraphicsPreset::Low;
    }
    let low = number("resolutionScale", 0.75)
        && number("shadowDetail", 1024.0)
        && is("antiAliasing", Value::Bool(false))
        && is("allLamps", Value::Bool(false))
        && is("mirrors", Value::Bool(false))
        && !truthy(old.get("ambientOcclusion"));
    if low {
        GraphicsPreset::Low
    } else {
        GraphicsPreset::Medium
    }
}

/// The version of the stored settings (`settingsVersion`); bump it when a migration is added.
pub const SETTINGS_VERSION: usize = 3;

/// Ordered migrations: `MIGRATIONS[n]` takes settings at version `n` to `n + 1`. Settings saved
/// before there was a version are version 0. Each must be safe to run on settings that already
/// have the new shape (an old save may have skipped versions, and the stored object may be odd).
const MIGRATIONS: [fn(&mut Map<String, Value>); 3] = [
    // 0 → 1: the three graphics presets replaced 0.1's quality preset and its parts.
    |s| {
        if !s.contains_key("graphics") {
            let name = match migrate_graphics(s) {
                GraphicsPreset::Low => "low",
                _ => "medium",
            };
            s.insert("graphics".into(), name.into());
        }
    },
    // 1 → 2: Babble's language codes (0.14–0.19) became the one language there is.
    |s| {
        if s.get("voiceLanguage") != Some(&Value::from("en")) {
            s.insert("voiceLanguage".into(), "en".into());
        }
    },
    // 2 → 3: classic shading became the default. A stored `soft` was the old default, not a choice (settings are
    // stored whole), so everyone starts on classic; Soft is still in Settings.
    |s| {
        s.insert("shading".into(), "classic".into());
    },
];

/// A number in `lo..hi`, or `fallback` if it isn't one.
fn clamp_number(value: Option<&Value>, lo: f64, hi: f64, fallback: f64) -> f64 {
    match value {
        Some(Value::Number(n)) => match n.as_f64() {
            Some(v) if v.is_finite() => hi.min(lo.max(v)),
            _ => fallback,
        },
        _ => fallback,
    }
}

/// One of `options` (by name), or `fallback` if it isn't one.
fn one_of<T: Copy>(value: Option<&Value>, options: &[(&str, T)], fallback: T) -> T {
    match value {
        Some(Value::String(s)) => options
            .iter()
            .find(|(name, _)| name == s)
            .map_or(fallback, |(_, v)| *v),
        _ => fallback,
    }
}

/// Makes what the merge produced safe to use: numbers within the ranges the interface offers,
/// switches really on or off, and choices one of the ones there are. (A stored file may be from
/// another version, hand-edited, or truncated.)
fn sanitize(s: &Map<String, Value>) -> Settings {
    let mut out = DEFAULT_SETTINGS;
    let d = &DEFAULT_SETTINGS;
    let flag = |k: &str, current: bool| match s.get(k) {
        Some(Value::Bool(b)) => *b,
        _ => current,
    };
    out.autonomy = flag("autonomy", out.autonomy);
    out.clock24h = flag("clock24h", out.clock24h);
    out.show_fps = flag("showFps", out.show_fps);
    out.reduced_motion = flag("reducedMotion", out.reduced_motion);
    out.sound = flag("sound", out.sound);
    out.hide_hud_while_watching = flag("hideHudWhileWatching", out.hide_hud_while_watching);
    out.auto_slow = flag("autoSlow", out.auto_slow);
    out.skip_quiet_hours = flag("skipQuietHours", out.skip_quiet_hours);
    out.pause_on_blur = flag("pauseOnBlur", out.pause_on_blur);
    out.voices = flag("voices", out.voices);
    out.subtitles = flag("subtitles", out.subtitles);
    out.world_sound = flag("worldSound", out.world_sound);
    out.mute_in_background = flag("muteInBackground", out.mute_in_background);
    // 0 is "no cap", so it isn't below the smallest cap the interface offers.
    let fps_cap = s.get("fpsCap");
    out.fps_cap = if fps_cap.and_then(Value::as_f64) == Some(0.0) {
        0.0
    } else {
        js::round(clamp_number(fps_cap, 10.0, 500.0, d.fps_cap))
    };
    out.autosave_minutes = clamp_number(s.get("autosaveMinutes"), 0.0, 60.0, d.autosave_minutes);
    out.camera_sensitivity =
        clamp_number(s.get("cameraSensitivity"), 0.5, 2.0, d.camera_sensitivity);
    out.ui_scale = clamp_number(s.get("uiScale"), 0.5, 2.0, d.ui_scale);
    out.director_delay = clamp_number(s.get("directorDelay"), 0.0, 600.0, d.director_delay);
    out.voice_volume = clamp_number(s.get("voiceVolume"), 0.0, 1.0, d.voice_volume);
    out.world_volume = clamp_number(s.get("worldVolume"), 0.0, 1.0, d.world_volume);
    out.music_volume = clamp_number(s.get("musicVolume"), 0.0, 1.0, d.music_volume);
    out.effects_volume = clamp_number(s.get("effectsVolume"), 0.0, 1.0, d.effects_volume);
    out.master_volume = clamp_number(s.get("masterVolume"), 0.0, 1.0, d.master_volume);
    out.graphics = one_of(
        s.get("graphics"),
        &[
            ("low", GraphicsPreset::Low),
            ("medium", GraphicsPreset::Medium),
            ("high", GraphicsPreset::High),
        ],
        d.graphics,
    );
    out.shading = one_of(
        s.get("shading"),
        &[("soft", Shading::Soft), ("classic", Shading::Classic)],
        d.shading,
    );
    // (`auto` and the 50–100 % shares of before 0.8.0 start again on 1080p.)
    out.resolution = match s.get("resolution") {
        Some(v) if is_resolution_value(v) => v.as_f64().unwrap_or(d.resolution),
        _ => d.resolution,
    };
    out.director_pace = one_of(
        s.get("directorPace"),
        &[
            ("calm", DirectorPace::Calm),
            ("lively", DirectorPace::Lively),
        ],
        d.director_pace,
    );
    out.direct_control = one_of(
        s.get("directControl"),
        &[
            ("inspect", DirectControl::Inspect),
            ("always", DirectControl::Always),
        ],
        d.direct_control,
    );
    out.voice_language = one_of(
        s.get("voiceLanguage"),
        &[("en", VoiceLanguage::En)],
        d.voice_language,
    );
    let devices = [
        ("auto", Device::Auto),
        ("cpu", Device::Cpu),
        ("gpu", Device::Gpu),
    ];
    out.voice_device = one_of(s.get("voiceDevice"), &devices, d.voice_device);
    out.voice_writer = one_of(
        s.get("voiceWriter"),
        &[("lines", VoiceWriter::Lines), ("llm", VoiceWriter::Llm)],
        d.voice_writer,
    );
    out.llm_device = one_of(s.get("llmDevice"), &devices, d.llm_device);
    out.tips_seen = match s.get("tipsSeen") {
        Some(Value::Array(tips)) if tips.iter().all(Value::is_string) => tips
            .iter()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    out
}

/// What `load` makes of the stored text (`localStorage.getItem(STORAGE_KEY)`; `None`: nothing stored, or the storage
/// threw). Any error gives the defaults.
/// shortcut: `JSON.parse` reads `1e999` as Infinity (that setting then takes its fallback); serde_json refuses the
/// whole text, so everything is defaults.
pub fn load(text: Option<&str>) -> Settings {
    let Ok(Value::Object(mut stored)) = serde_json::from_str::<Value>(text.unwrap_or("{}")) else {
        return DEFAULT_SETTINGS;
    };
    // Number.isInteger
    let saved = match stored.get("settingsVersion").and_then(Value::as_f64) {
        Some(v) if v.is_finite() && v.fract() == 0.0 => v,
        _ => 0.0,
    };
    // A file from a newer version keeps the settings this one knows; there's no way back to
    // the ones it doesn't.
    let start = saved.min(SETTINGS_VERSION as f64).max(0.0) as usize;
    for migration in &MIGRATIONS[start..SETTINGS_VERSION] {
        migration(&mut stored);
    }
    // Settings that are gone (bloom, tilt-shift, the quality preset and its parts, the visual style) aren't kept:
    // `sanitize` reads only the names it knows, and a missing one is the default.
    sanitize(&stored)
}

/// Renderer quality: the graphics preset's (`render/quality.ts`); `?quality=low|medium|high` overrides it for testing, `?snapshot=0` turns snapshot rendering off, `?shadowrate=<Hz>` sets the shadow rate, `?woodscell=<m>` the woods' squares, `?lampshadows=<n>` how many lamps cast shadows, `?msaa=1|2|4` the multisampling (1: FXAA; 2 on WebGL2 only).
/// `query` is the address's query pairs; the first pair of a name wins (`URLSearchParams.get`).
/// (`webglMsaaSamples` is not in `QualitySettings`, so `msaa=2` sets only `msaa_samples`, to 4.)
pub fn quality_from_settings(s: &Settings, query: &[(String, String)]) -> RenderQuality {
    let get = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    // `Number(params.get(x) || NaN)`: missing and empty text are NaN.
    let number_or_nan = |name: &str| match get(name) {
        Some(t) if !t.is_empty() => js::to_number(t),
        _ => f64::NAN,
    };
    let preset = match get("quality") {
        Some("low") => GraphicsPreset::Low,
        Some("medium") => GraphicsPreset::Medium,
        Some("high") => GraphicsPreset::High,
        _ => s.graphics,
    };
    let mut q = quality(preset);
    let shadow_rate = get("shadowrate").map_or(f64::NAN, js::to_number);
    let woods_cell = number_or_nan("woodscell");
    let lamp_shadows = number_or_nan("lampshadows");
    let msaa = number_or_nan("msaa");
    if msaa == 1.0 || msaa == 2.0 || msaa == 4.0 {
        q.msaa_samples = if msaa == 2.0 { 4.0 } else { msaa };
    }
    if lamp_shadows >= 0.0 {
        q.lamp_shadows = 4.0_f64.min(lamp_shadows.floor());
    }
    q.hold_still_frames = q.hold_still_frames && get("snapshot") != Some("0");
    if shadow_rate.is_finite() {
        q.shadow_rate = shadow_rate;
    }
    if woods_cell >= 0.0 {
        q.woods_cell = woods_cell;
    }
    RenderQuality {
        settings: q,
        preset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No TS test file: the expected values follow the TS rules (the recipe in render-plan/wave0.md,
    // `bun -e '...import settings.svelte.ts...' '<stored text>'`, prints the same object).
    fn load_text(text: &str) -> Settings {
        load(Some(text))
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn defaults_and_garbage() {
        assert_eq!(load(None), DEFAULT_SETTINGS);
        assert_eq!(load_text("{}"), DEFAULT_SETTINGS);
        for bad in ["", "garbage", "[1,2]", "null", "7", "\"x\"", "{\"fpsCap\":"] {
            assert_eq!(load_text(bad), DEFAULT_SETTINGS, "{bad}");
        }
    }

    #[test]
    fn stored_json_names_and_order() {
        let text = js::stringify(&DEFAULT_SETTINGS);
        assert!(text.starts_with(r#"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"#));
        assert!(text.ends_with(r#""muteInBackground":true,"tipsSeen":[]}"#));
        assert_eq!(load_text(&text), DEFAULT_SETTINGS);
        assert_eq!(RESTART_KEYS, ["graphics"]);
        assert_eq!(STORAGE_KEY, "open-sims-wasm.settings");
    }

    #[test]
    fn migrates_the_old_graphics_to_presets() {
        assert_eq!(
            load_text(r#"{"quality":"low"}"#).graphics,
            GraphicsPreset::Low
        );
        assert_eq!(
            load_text(r#"{"quality":"high"}"#).graphics,
            GraphicsPreset::Medium
        );
        let low = r#"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false}"#;
        assert_eq!(load_text(low).graphics, GraphicsPreset::Low);
        let with_ao = r#"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false,"ambientOcclusion":true}"#;
        assert_eq!(load_text(with_ao).graphics, GraphicsPreset::Medium);
        let ao_off = r#"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false,"ambientOcclusion":0}"#;
        assert_eq!(load_text(ao_off).graphics, GraphicsPreset::Low);
        // A chosen preset is kept, and from version 1 on nothing is derived.
        assert_eq!(
            load_text(r#"{"graphics":"high","quality":"low"}"#).graphics,
            GraphicsPreset::High
        );
        assert_eq!(
            load_text(r#"{"quality":"low","settingsVersion":1}"#).graphics,
            GraphicsPreset::Medium
        );
        assert_eq!(
            load_text(r#"{"graphics":"ultra"}"#).graphics,
            GraphicsPreset::Medium
        );
    }

    #[test]
    fn migrates_language_and_shading() {
        assert_eq!(
            load_text(r#"{"voiceLanguage":"de","settingsVersion":1}"#).voice_language,
            VoiceLanguage::En
        );
        assert_eq!(load_text(r#"{"shading":"soft"}"#).shading, Shading::Classic);
        assert_eq!(
            load_text(r#"{"shading":"soft","settingsVersion":2}"#).shading,
            Shading::Classic
        );
        assert_eq!(
            load_text(r#"{"shading":"soft","settingsVersion":3}"#).shading,
            Shading::Soft
        );
        assert_eq!(
            load_text(r#"{"shading":"soft","settingsVersion":1.5}"#).shading,
            Shading::Classic
        );
        assert_eq!(
            load_text(r#"{"shading":"soft","settingsVersion":-4}"#).shading,
            Shading::Classic
        );
        assert_eq!(
            load_text(r#"{"shading":"soft","settingsVersion":"3"}"#).shading,
            Shading::Classic
        );
    }

    #[test]
    fn a_newer_file_keeps_what_is_known() {
        let s = load_text(
            r#"{"shading":"soft","musicVolume":0.25,"futureThing":1,"bloom":true,"settingsVersion":9}"#,
        );
        let mut want = DEFAULT_SETTINGS;
        want.shading = Shading::Soft;
        want.music_volume = 0.25;
        assert_eq!(s, want);
    }

    #[test]
    fn the_stored_example_of_the_recipe() {
        let mut want = DEFAULT_SETTINGS;
        want.music_volume = 1.0;
        assert_eq!(load_text(r#"{"musicVolume":7,"settingsVersion":1}"#), want);
    }

    #[test]
    fn clamps_numbers() {
        let s = load_text(
            r#"{"fpsCap":0,"autosaveMinutes":100,"cameraSensitivity":0.1,"uiScale":3,"directorDelay":9999,"voiceVolume":-1,"worldVolume":2,"musicVolume":0.3,"effectsVolume":-0.5,"masterVolume":1.5}"#,
        );
        assert_eq!(s.fps_cap, 0.0);
        assert_eq!(s.autosave_minutes, 60.0);
        assert_eq!(s.camera_sensitivity, 0.5);
        assert_eq!(s.ui_scale, 2.0);
        assert_eq!(s.director_delay, 600.0);
        assert_eq!(s.voice_volume, 0.0);
        assert_eq!(s.world_volume, 1.0);
        assert_eq!(s.music_volume, 0.3);
        assert_eq!(s.effects_volume, 0.0);
        assert_eq!(s.master_volume, 1.0);
        assert_eq!(load_text(r#"{"fpsCap":5}"#).fps_cap, 10.0);
        assert_eq!(load_text(r#"{"fpsCap":1000}"#).fps_cap, 500.0);
        assert_eq!(load_text(r#"{"fpsCap":59.5}"#).fps_cap, 60.0);
        assert_eq!(load_text(r#"{"fpsCap":"30"}"#).fps_cap, 60.0);
        assert_eq!(load_text(r#"{"fpsCap":null}"#).fps_cap, 60.0);
        assert_eq!(
            load_text(r#"{"autosaveMinutes":"5","uiScale":null}"#).autosave_minutes,
            5.0
        );
        assert_eq!(load_text(r#"{"autosaveMinutes":0}"#).autosave_minutes, 0.0);
    }

    #[test]
    fn switches_and_choices() {
        let s = load_text(
            r#"{"autonomy":"no","clock24h":0,"showFps":true,"sound":false,"voices":true,"renderer":"webgl","directorPace":"lively","directControl":"always","voiceDevice":"gpu","voiceWriter":"llm","llmDevice":"cpu"}"#,
        );
        assert!(s.autonomy);
        assert!(s.clock24h);
        assert!(s.show_fps);
        assert!(!s.sound);
        assert!(s.voices);
        assert_eq!(s.director_pace, DirectorPace::Lively);
        assert_eq!(s.direct_control, DirectControl::Always);
        assert_eq!(s.voice_device, Device::Gpu);
        assert_eq!(s.voice_writer, VoiceWriter::Llm);
        assert_eq!(s.llm_device, Device::Cpu);
        let bad = load_text(
            r#"{"renderer":"vulkan","directorPace":3,"directControl":"x","voiceDevice":"tpu","voiceWriter":null,"llmDevice":[]}"#,
        );
        assert_eq!(bad, DEFAULT_SETTINGS);
        // The dropped renderer setting is not written back.
        assert!(!js::stringify(&s).contains("renderer"));
    }

    #[test]
    fn resolution_and_tips() {
        assert_eq!(load_text(r#"{"resolution":1440}"#).resolution, 1440.0);
        assert_eq!(load_text(r#"{"resolution":2160}"#).resolution, 2160.0);
        assert_eq!(load_text(r#"{"resolution":900}"#).resolution, 1080.0);
        assert_eq!(load_text(r#"{"resolution":"auto"}"#).resolution, 1080.0);
        assert_eq!(load_text(r#"{"resolution":0.5}"#).resolution, 1080.0);
        assert_eq!(
            load_text(r#"{"tipsSeen":["a","b"]}"#).tips_seen,
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(load_text(r#"{"tipsSeen":["a",1]}"#).tips_seen.is_empty());
        assert!(load_text(r#"{"tipsSeen":"a"}"#).tips_seen.is_empty());
    }

    #[test]
    fn quality_from_the_address() {
        let s = DEFAULT_SETTINGS;
        let medium = quality(GraphicsPreset::Medium);
        let plain = quality_from_settings(&s, &[]);
        assert_eq!(plain.preset, GraphicsPreset::Medium);
        assert_eq!(plain.settings, medium);
        let low = quality_from_settings(&s, &pairs(&[("quality", "low"), ("quality", "high")]));
        assert_eq!(low.preset, GraphicsPreset::Low);
        assert_eq!(
            low.settings.shadow_map_size,
            quality(GraphicsPreset::Low).shadow_map_size
        );
        assert_eq!(
            quality_from_settings(&s, &pairs(&[("quality", "ultra")])).preset,
            GraphicsPreset::Medium
        );
        // msaa=2 gives 4.
        assert_eq!(
            quality_from_settings(&s, &pairs(&[("msaa", "2")]))
                .settings
                .msaa_samples,
            4.0
        );
        assert_eq!(
            quality_from_settings(&s, &pairs(&[("msaa", "1")]))
                .settings
                .msaa_samples,
            1.0
        );
        assert_eq!(
            quality_from_settings(&s, &pairs(&[("msaa", "4")]))
                .settings
                .msaa_samples,
            4.0
        );
        assert_eq!(
            quality_from_settings(&s, &pairs(&[("msaa", "3")]))
                .settings
                .msaa_samples,
            medium.msaa_samples
        );
        let lamps = |t: &str| {
            quality_from_settings(&s, &pairs(&[("lampshadows", t)]))
                .settings
                .lamp_shadows
        };
        assert_eq!(lamps("9"), 4.0);
        assert_eq!(lamps("2.9"), 2.0);
        assert_eq!(lamps("0"), 0.0);
        assert_eq!(lamps("-1"), medium.lamp_shadows);
        assert_eq!(lamps(""), medium.lamp_shadows);
        assert_eq!(lamps("x"), medium.lamp_shadows);
        let snapshot = |t: &str| {
            quality_from_settings(&s, &pairs(&[("snapshot", t)]))
                .settings
                .hold_still_frames
        };
        assert!(!snapshot("0"));
        assert_eq!(snapshot("1"), medium.hold_still_frames);
        let rate = |t: &str| {
            quality_from_settings(&s, &pairs(&[("shadowrate", t)]))
                .settings
                .shadow_rate
        };
        assert_eq!(rate("30"), 30.0);
        assert_eq!(rate(""), 0.0);
        assert_eq!(rate("x"), medium.shadow_rate);
        assert_eq!(rate("Infinity"), medium.shadow_rate);
        let woods = |t: &str| {
            quality_from_settings(&s, &pairs(&[("woodscell", t)]))
                .settings
                .woods_cell
        };
        assert_eq!(woods("64"), 64.0);
        assert_eq!(woods("0"), 0.0);
        assert_eq!(woods(""), medium.woods_cell);
        assert_eq!(woods("-5"), medium.woods_cell);
    }

    /// What the TS `load` makes of each stored text: the settings recipe of render-plan/wave0.md run on each input.
    #[test]
    fn golden_from_ts() {
        let cases = [
            (
                r##"{}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"garbage"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"[1,2]"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"quality":"low"}"##,
                r##"{"graphics":"low","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"quality":"high"}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false}"##,
                r##"{"graphics":"low","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false,"ambientOcclusion":true}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"resolutionScale":0.75,"shadowDetail":1024,"antiAliasing":false,"allLamps":false,"mirrors":false,"ambientOcclusion":0}"##,
                r##"{"graphics":"low","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"graphics":"high","quality":"low"}"##,
                r##"{"graphics":"high","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"quality":"low","settingsVersion":1}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"voiceLanguage":"de","settingsVersion":1}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"shading":"soft"}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"shading":"soft","settingsVersion":3}"##,
                r##"{"graphics":"medium","shading":"soft","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"shading":"soft","settingsVersion":1.5}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"shading":"soft","settingsVersion":"3"}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"shading":"soft","musicVolume":0.25,"futureThing":1,"bloom":true,"settingsVersion":9}"##,
                r##"{"graphics":"medium","shading":"soft","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.25,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"musicVolume":7,"settingsVersion":1}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":1,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"fpsCap":0,"autosaveMinutes":100,"cameraSensitivity":0.1,"uiScale":3,"directorDelay":9999,"voiceVolume":-1,"worldVolume":2,"musicVolume":0.3,"effectsVolume":-0.5,"masterVolume":1.5}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":0,"autonomy":true,"autosaveMinutes":60,"cameraSensitivity":0.5,"uiScale":2,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":0,"directorDelay":600,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":1,"musicVolume":0.3,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"fpsCap":5}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":10,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"fpsCap":59.5}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"fpsCap":"30"}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"autosaveMinutes":"5","uiScale":null}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"autonomy":"no","clock24h":0,"showFps":true,"sound":false,"voices":true,"renderer":"webgl","directorPace":"lively","directControl":"always","voiceDevice":"gpu","voiceWriter":"llm","llmDevice":"cpu"}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":true,"reducedMotion":false,"sound":false,"effectsVolume":1,"directorDelay":20,"directorPace":"lively","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"always","voices":true,"voiceLanguage":"en","voiceDevice":"gpu","voiceVolume":0.8,"voiceWriter":"llm","llmDevice":"cpu","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"renderer":"vulkan","directorPace":3,"directControl":"x","voiceDevice":"tpu","voiceWriter":null,"llmDevice":[]}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"resolution":1440}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1440,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"resolution":900}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
            (
                r##"{"tipsSeen":["a","b"]}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":["a","b"]}"##,
            ),
            (
                r##"{"tipsSeen":["a",1]}"##,
                r##"{"graphics":"medium","shading":"classic","resolution":1080,"fpsCap":60,"autonomy":true,"autosaveMinutes":5,"cameraSensitivity":1,"uiScale":1,"clock24h":true,"showFps":false,"reducedMotion":false,"sound":true,"effectsVolume":1,"directorDelay":20,"directorPace":"calm","hideHudWhileWatching":false,"autoSlow":true,"skipQuietHours":true,"pauseOnBlur":false,"directControl":"inspect","voices":false,"voiceLanguage":"en","voiceDevice":"auto","voiceVolume":0.8,"voiceWriter":"lines","llmDevice":"auto","subtitles":true,"worldSound":true,"worldVolume":0.6,"musicVolume":0.6,"masterVolume":1,"muteInBackground":true,"tipsSeen":[]}"##,
            ),
        ];
        for (stored, want) in cases {
            assert_eq!(js::stringify(&load_text(stored)), want, "{stored}");
        }
    }
}
