//! Settings: seven pages in a column of tabs, each a list of rows (a
//! name, a hint, badges, the control), and "Reset this page" (asked first). The screen edits `Shell::settings`; the
//! app writes and applies them (`Ask::Settings`).

use super::{Ask, LlmTry, Screen, Shell, VoiceState, VoiceTry};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Field, Tone};
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::paint::rgb;
use crate::text::Style;
use client_base::protocol_ui::Lifespan;
use client_base::quality::GraphicsPreset;
use client_base::render_types::Shading;
use client_base::resolution::RESOLUTIONS;
use client_base::settings::{
    DEFAULT_SETTINGS, Device, DirectControl, DirectorPace, Settings, VoiceWriter,
};

/// Each page: its tab and the settings "Reset this page" puts back (their stored names).
const PAGES: [(&str, &[&str]); 7] = [
    (
        "Performance",
        &["graphics", "shading", "resolution", "fpsCap"],
    ),
    ("Gameplay", &["autonomy", "autosaveMinutes"]),
    (
        "Camera & time",
        &[
            "directorDelay",
            "directorPace",
            "hideHudWhileWatching",
            "autoSlow",
            "skipQuietHours",
            "pauseOnBlur",
        ],
    ),
    (
        "Interface",
        &["uiScale", "clock24h", "reducedMotion", "showFps"],
    ),
    (
        "Audio",
        &[
            "masterVolume",
            "sound",
            "effectsVolume",
            "worldSound",
            "worldVolume",
            "musicVolume",
            "muteInBackground",
        ],
    ),
    (
        "Voices",
        &[
            "voices",
            "voiceDevice",
            "voiceVolume",
            "voiceWriter",
            "llmDevice",
            "subtitles",
        ],
    ),
    ("Controls", &["directControl", "cameraSensitivity"]),
];

/// The frame rate cap's presets (0: no cap); past them the player's own number.
const FPS_PRESETS: [f64; 4] = [30.0, 60.0, 120.0, 0.0];
const FPS_MIN: f64 = 10.0;
const FPS_MAX: f64 = 500.0;
const NEXT_LOAD: &str = "Next load";

/// `keys` of `s` put back to the defaults (through the stored names).
pub fn reset(s: &Settings, keys: &[&str]) -> Settings {
    let (Ok(mut now), Ok(default)) = (
        serde_json::to_value(s),
        serde_json::to_value(DEFAULT_SETTINGS),
    ) else {
        return s.clone();
    };
    for key in keys {
        if let (Some(to), Some(at)) = (default.get(*key), now.get_mut(*key)) {
            *at = to.clone();
        }
    }
    serde_json::from_value(now).unwrap_or_else(|_| s.clone())
}

/// A segmented control of `options`, picking `value`. Whether it changed.
fn pick<T: PartialEq + Copy>(
    b: &mut Build,
    label: &str,
    options: &[(&str, T)],
    value: &mut T,
) -> bool {
    let mut at = options.iter().position(|(_, v)| v == value).unwrap_or(0);
    let list: Vec<(&str, bool)> = options.iter().map(|(l, _)| (*l, false)).collect();
    if b.segmented(label, &list, &mut at, false) {
        *value = options[at].1;
        return true;
    }
    false
}

/// One setting: its name with its badges and the longer story behind an ⓘ, a hint under it, and the control.
fn row(
    b: &mut Build,
    title: &str,
    hint: &str,
    details: &str,
    badges: &[&str],
    disabled: bool,
    control: impl FnOnce(&mut Build),
) {
    let el = El::row()
        .key(title)
        .gap(16.0)
        .pad_xy(0.0, 10.0)
        .align(AlignItems::CENTER)
        .justify(JustifyContent::SPACE_BETWEEN)
        .class(if disabled { "row disabled" } else { "row" })
        .opacity(if disabled { 0.5 } else { 1.0 });
    b.with(el, |b| {
        b.with(El::column().grow().gap(2.0).min_w(0.0).max_w(380.0), |b| {
            b.with(El::row().gap(6.0).align(AlignItems::CENTER).wrap(), |b| {
                b.add(El::text(title, STRONG, TEXT_STRONG));
                for badge in badges {
                    let (ink, fill) = if *badge == "Experimental" {
                        (rgb(0x8a4ad0, 1.0), rgb(0x8a4ad0, 0.12))
                    } else {
                        (ACCENT, ACCENT_SOFT)
                    };
                    b.badge(badge, ink, fill);
                }
                if !details.is_empty()
                    && let Some(info) = b.ui.drawings.named("icon.ui.info")
                {
                    b.add(
                        El::icon(info, 14.0, TEXT_MUTED)
                            .access(Kind::Box, "")
                            .role("img")
                            .named(details)
                            .class("more")
                            .tip(details)
                            .sense(crate::layout::sense::HOVER),
                    );
                }
            });
            if !hint.is_empty() {
                b.add(El::text(hint, SMALL, TEXT_MUTED).wrapped().leading(1.4));
            }
        });
        b.with(
            El::row()
                .gap(8.0)
                .align(AlignItems::CENTER)
                .fixed()
                .class("control"),
            control,
        );
    });
}

fn section(b: &mut Build, title: &str, inside: impl FnOnce(&mut Build)) {
    b.with(El::column().key(title).margin(0.0, 0.0, 0.0, 12.0), |b| {
        b.add(
            El::text(title, TITLE, TEXT_STRONG)
                .access(Kind::Box, title)
                .role("heading")
                .attr("aria-level", "3")
                .margin(0.0, 4.0, 0.0, 2.0),
        );
        inside(b);
    });
}

/// A slider of 0 to 1 with its percentage beside it.
fn volume(b: &mut Build, label: &str, value: &mut f64, disabled: bool) {
    // (A width of its own: the slider grows across its row, and the control's row has no room to give.)
    b.with(El::row().w(160.0), |b| {
        if !disabled {
            b.slider(label, value, 0.0, 1.0, 0.05);
        } else {
            let mut same = *value;
            b.slider(label, &mut same, 0.0, 1.0, 0.05);
        }
    });
    b.add(
        El::text(
            &format!("{}%", (*value * 100.0).round()),
            Style {
                weight: 600,
                ..SMALL
            },
            TEXT_MUTED,
        )
        .w(40.0)
        .tabular(),
    );
}

pub(super) fn settings(b: &mut Build, s: &mut Shell) {
    b.with(
        El::row()
            .key("settings")
            .gap(24.0)
            .align(AlignItems::START)
            .class("settings"),
        |b| {
            b.with(
                El::column()
                    .key("nav")
                    .w(200.0)
                    .gap(12.0)
                    .fixed()
                    .named("Settings")
                    .role("navigation"),
                |b| {
                    let tabs: Vec<&str> = PAGES.iter().map(|(t, _)| *t).collect();
                    if b.tabs("Settings pages", &tabs, &mut s.page, true) {
                        s.confirm_reset = false;
                    }
                    let (label, keys) = PAGES[s.page.min(PAGES.len() - 1)];
                    if s.confirm_reset {
                        b.with(El::column().gap(8.0).role("alert"), |b| {
                            b.add(
                                El::text(
                                    &format!("Put {label} back to the defaults?"),
                                    Style {
                                        weight: 600,
                                        ..SMALL
                                    },
                                    TEXT,
                                )
                                .wrapped(),
                            );
                            b.with(El::row().gap(6.0), |b| {
                                if b.button(Button::new("Reset").tone(Tone::Danger)).clicked {
                                    s.settings = reset(&s.settings, keys);
                                    s.fps_custom_on = false;
                                    s.confirm_reset = false;
                                }
                                if b.button(Button::new("Keep").tone(Tone::Ghost)).clicked {
                                    s.confirm_reset = false;
                                }
                            });
                        });
                    } else if b
                        .button(
                            Button::new("Reset this page")
                                .tone(Tone::Ghost)
                                .class("reset"),
                        )
                        .clicked
                    {
                        s.confirm_reset = true;
                    }
                },
            );
            b.with(
                El::column().key("page").grow().min_w(0.0).role("tabpanel"),
                |b| {
                    let restart = s.screen == Screen::Game
                        && s.graphics_at_open.is_some_and(|g| g != s.settings.graphics);
                    if restart {
                        const NOTICE: &str =
                            "Some changes apply the next time you start or load a game.";
                        b.add(
                            El::text(
                                NOTICE,
                                Style {
                                    weight: 550,
                                    ..SMALL
                                },
                                rgb(0x7a5a12, 1.0),
                            )
                            .access(Kind::Box, NOTICE)
                            .role("status")
                            .wrapped()
                            .pad_xy(12.0, 8.0)
                            .bg(rgb(0xf0b54a, 0.16), RADIUS_SM)
                            .class("notice"),
                        );
                    }
                    match s.page {
                        0 => performance(b, s),
                        1 => gameplay(b, s),
                        2 => camera(b, s),
                        3 => interface(b, s),
                        4 => audio(b, s),
                        5 => voices(b, s),
                        _ => controls(b, s),
                    }
                },
            );
        },
    );
}

fn performance(b: &mut Build, s: &mut Shell) {
    b.paragraph(
        "If the game stutters, pick Low or a lower resolution.",
        SMALL,
        TEXT_MUTED,
    );
    let st = &mut s.settings;
    section(b, "Quality", |b| {
        let hint = match st.graphics {
            GraphicsPreset::Low => "For older laptops: simpler shadows, edges and lamps.",
            GraphicsPreset::Medium => "For most computers: the full look.",
            GraphicsPreset::High => {
                "For strong graphics cards: sharper shadows, and two mirrors reflect the room smoothly."
            }
        };
        row(
            b,
            "Graphics",
            hint,
            "Low: simpler shadows, edges and lamps, for older laptops. Medium: the full look, for most computers. High: sharper shadows, and two mirrors reflect the room smoothly, for strong graphics cards.",
            &[NEXT_LOAD],
            false,
            |b| {
                pick(
                    b,
                    "Graphics",
                    &[
                        ("Low", GraphicsPreset::Low),
                        ("Medium", GraphicsPreset::Medium),
                        ("High", GraphicsPreset::High),
                    ],
                    &mut st.graphics,
                );
            },
        );
        row(
            b,
            "Shading",
            "Classic: light as it falls, colours as they are. Soft: wide, gentle light, closer to a painting.",
            "Classic is physically based shading: skin, grass and wood keep their own colours. Soft draws every lit surface with a wide, soft ramp in the light's own colour and more saturation, so golden hour stays golden, lamps stay warm and shade takes the sky's tint. Water, the sky and glass that keeps its reflections have their own look either way.",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Shading",
                    &[("Classic", Shading::Classic), ("Soft", Shading::Soft)],
                    &mut st.shading,
                );
            },
        );
        row(
            b,
            "Resolution",
            "Lower is softer, but much faster.",
            "How many lines of pixels the game draws, never more than the screen has. On a 4K or Retina screen, 1440p or 2160p is sharper and 720p or 1080p runs faster.",
            &[],
            false,
            |b| {
                let labels: Vec<String> = RESOLUTIONS.iter().map(|r| format!("{r}p")).collect();
                let options: Vec<(&str, f64)> =
                    labels.iter().map(String::as_str).zip(RESOLUTIONS).collect();
                pick(b, "Resolution", &options, &mut st.resolution);
            },
        );
        row(
            b,
            "Frame rate cap",
            "A cap saves power and keeps laptops cooler.",
            "No cap draws as often as the display refreshes.",
            &[],
            false,
            |b| {
                let custom = s.fps_custom_on || !FPS_PRESETS.contains(&st.fps_cap);
                let mut at = if custom {
                    4
                } else {
                    FPS_PRESETS
                        .iter()
                        .position(|f| *f == st.fps_cap)
                        .unwrap_or(1)
                };
                let options = [
                    ("30", false),
                    ("60", false),
                    ("120", false),
                    ("No cap", false),
                    ("Custom", false),
                ];
                if b.segmented("Frame rate cap", &options, &mut at, false) {
                    s.fps_custom_on = at == 4;
                    if at < 4 {
                        st.fps_cap = FPS_PRESETS[at];
                    } else {
                        if s.fps_custom.is_empty() {
                            s.fps_custom = "90".into();
                        }
                        st.fps_cap = s
                            .fps_custom
                            .parse()
                            .unwrap_or(90.0f64)
                            .clamp(FPS_MIN, FPS_MAX)
                            .round();
                    }
                }
                if custom {
                    if s.fps_custom.is_empty() {
                        s.fps_custom = st.fps_cap.to_string();
                    }
                    let typed = b.field(
                        Field::new("Frames per second")
                            .kind("number")
                            .class("input fps"),
                        &mut s.fps_custom,
                    );
                    if typed.changed
                        && let Ok(n) = s.fps_custom.parse::<f64>()
                        && n.is_finite()
                        && n > 0.0
                    {
                        st.fps_cap = n.clamp(FPS_MIN, FPS_MAX).round();
                    }
                }
            },
        );
    });
}

fn gameplay(b: &mut Build, s: &mut Shell) {
    if s.screen == Screen::Game {
        let (g, asks) = (&mut s.game, &mut s.asks);
        section(b, "This game", |b| {
            let word = serde_json::to_value(g.lifespan).unwrap_or_default();
            row(
                b,
                "Lifespan",
                client_logic::format::lifespan_hint(word.as_str().unwrap_or_default()),
                "",
                &[],
                false,
                |b| {
                    let options = [
                        ("Off", Lifespan::Off),
                        ("Short", Lifespan::Short),
                        ("Normal", Lifespan::Normal),
                        ("Long", Lifespan::Long),
                    ];
                    if pick(b, "Lifespan", &options, &mut g.lifespan) {
                        asks.push(Ask::Lifespan(g.lifespan));
                    }
                },
            );
            row(
                b,
                "Moving",
                "Residents move in with partners and out of home on their own.",
                "",
                &[],
                false,
                |b| {
                    if b.toggle("Moving", &mut g.player_moves) {
                        asks.push(Ask::PlayerMoves(g.player_moves));
                    }
                },
            );
        });
    }
    let st = &mut s.settings;
    section(b, "Residents", |b| {
        row(
            b,
            "Free will",
            "Residents look after needs, friends and work themselves.",
            "Neighbours always do.",
            &[],
            false,
            |b| {
                b.toggle("Free will", &mut st.autonomy);
            },
        );
    });
    section(b, "Saving", |b| {
        row(
            b,
            "Autosave",
            "Into a single autosave slot.",
            "",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Autosave",
                    &[
                        ("Off", 0.0),
                        ("2 min", 2.0),
                        ("5 min", 5.0),
                        ("10 min", 10.0),
                    ],
                    &mut st.autosave_minutes,
                );
            },
        );
    });
}

fn camera(b: &mut Build, s: &mut Shell) {
    let st = &mut s.settings;
    section(b, "Camera in Live", |b| {
        row(
            b,
            "Back to watching",
            "With no input this long, the camera follows life at home.",
            "Any input takes it back.",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Back to watching",
                    &[("Off", 0.0), ("20 s", 20.0), ("45 s", 45.0), ("90 s", 90.0)],
                    &mut st.director_delay,
                );
            },
        );
        row(
            b,
            "Camera pace",
            "Calm lingers on each moment; lively moves on sooner.",
            "",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Camera pace",
                    &[
                        ("Calm", DirectorPace::Calm),
                        ("Lively", DirectorPace::Lively),
                    ],
                    &mut st.director_pace,
                );
            },
        );
        row(
            b,
            "Quiet interface",
            "The interface fades while the camera watches.",
            "Move the mouse to bring it back.",
            &[],
            false,
            |b| {
                b.toggle("Quiet interface", &mut st.hide_hud_while_watching);
            },
        );
    });
    section(b, "Time", |b| {
        row(
            b,
            "Slow down for big moments",
            "A first kiss, a new job or a fight at home plays at normal speed.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Slow down for big moments", &mut st.auto_slow);
            },
        );
        row(
            b,
            "Super speed when quiet",
            "Super speed by itself while everyone at home sleeps or is out.",
            "Back to your speed when someone wakes or comes home.",
            &[],
            false,
            |b| {
                b.toggle("Super speed when quiet", &mut st.skip_quiet_hours);
            },
        );
        row(
            b,
            "Pause when the window loses focus",
            "Time stands still while you're in another window, and goes on when you're back.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Pause when the window loses focus", &mut st.pause_on_blur);
            },
        );
    });
}

fn interface(b: &mut Build, s: &mut Shell) {
    let st = &mut s.settings;
    section(b, "Display", |b| {
        row(
            b,
            "Interface size",
            "Scales menus and the HUD.",
            "",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Interface size",
                    &[("S", 0.9), ("M", 1.0), ("L", 1.1), ("XL", 1.25)],
                    &mut st.ui_scale,
                );
            },
        );
        row(
            b,
            "First-use tips",
            "Show the tips for each panel again.",
            "",
            &[],
            false,
            |b| {
                if b.button(
                    Button::new("Show again")
                        .tone(Tone::Ghost)
                        .disabled(st.tips_seen.is_empty()),
                )
                .clicked
                {
                    st.tips_seen.clear();
                }
            },
        );
        row(
            b,
            "24-hour clock",
            "Otherwise AM / PM.",
            "",
            &[],
            false,
            |b| {
                b.toggle("24-hour clock", &mut st.clock24h);
            },
        );
        row(
            b,
            "Reduce motion",
            "Turns off interface animations.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Reduce motion", &mut st.reduced_motion);
            },
        );
    });
    section(b, "Diagnostics", |b| {
        row(
            b,
            "Performance overlay",
            "Frame rate, draw calls and graphics backend (F3).",
            "",
            &[],
            false,
            |b| {
                b.toggle("Performance overlay", &mut st.show_fps);
            },
        );
        row(
            b,
            "Game state",
            "Paste a game state to play it: the simulation's save, or a debug report.",
            "Loading replaces the current game. The tests write states with DUMP_STATES=1 into debug-states/ (open one with ?state=<name> on the dev server).",
            &[],
            false,
            |b| {
                b.with(El::column().gap(6.0).w(320.0).class("state"), |b| {
                    b.field(
                        Field::new("Game state").placeholder("Paste a game state…"),
                        &mut s.pasted,
                    );
                    if !s.state_error.is_empty() {
                        b.add(
                            El::text(&s.state_error, SMALL, BAD)
                                .wrapped()
                                .class("state-error"),
                        );
                    }
                    b.with(El::row().gap(6.0), |b| {
                        let load = Button::new("Load state").disabled(s.pasted.trim().is_empty());
                        if b.button(load).clicked {
                            s.state_error.clear();
                            s.asks.push(Ask::LoadState(s.pasted.trim().to_string()));
                        }
                        if s.screen == Screen::Game
                            && b.button(Button::new("Copy current state")).clicked
                        {
                            s.asks.push(Ask::CopyState);
                        }
                    });
                });
            },
        );
    });
}

fn audio(b: &mut Build, s: &mut Shell) {
    let st = &mut s.settings;
    section(b, "Sound", |b| {
        row(
            b,
            "Master volume",
            "Every sound in the game.",
            "",
            &[],
            false,
            |b| {
                volume(b, "Master volume", &mut st.master_volume, false);
            },
        );
        row(
            b,
            "Sound effects",
            "Little sounds for menus, the clock, money, buying and building.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Sound effects", &mut st.sound);
            },
        );
        let off = !st.sound;
        row(b, "Effects volume", "", "", &[], off, |b| {
            volume(b, "Effects volume", &mut st.effects_volume, off);
        });
        row(
            b,
            "Sounds of the world",
            "Birds by day, crickets at night, a pan sizzling, the TV.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Sounds of the world", &mut st.world_sound);
            },
        );
        let off = !st.world_sound;
        row(b, "World volume", "", "", &[], off, |b| {
            volume(b, "World volume", &mut st.world_volume, off);
        });
        row(
            b,
            "Music volume",
            "The stereo, the radio, dancing and instruments playing a tune. At 0 no music plays.",
            "",
            &[],
            off,
            |b| {
                volume(b, "Music volume", &mut st.music_volume, off);
            },
        );
        row(
            b,
            "Mute in background",
            "Silent while you're in another window.",
            "Sound always stops while the game's tab is hidden.",
            &[],
            false,
            |b| {
                b.toggle("Mute in background", &mut st.mute_in_background);
            },
        );
    });
}

/// The voice model's line (`modelStatus`): downloading, failed, where it runs, or what it would download.
fn model_status(v: &VoiceTry, device: Device) -> String {
    let on = |cpu: bool| {
        if cpu {
            "this computer's processor"
        } else {
            "this computer's graphics card"
        }
    };
    match v.state {
        VoiceState::Loading => format!("Downloading… {} %", (v.progress * 100.0).round()),
        VoiceState::Error => format!("Couldn't load the voice: {}", v.error),
        VoiceState::Ready => format!("Supertone's Supertonic 3, on {}.", on(v.on_cpu)),
        VoiceState::Off => format!(
            "Supertone's Supertonic 3, on {}: about {} MB, downloaded once.",
            on(device == Device::Cpu),
            v.download_mb.round()
        ),
    }
}

/// The language model's line (`llmText`): why it failed, or where it runs and what it downloads.
pub(super) fn llm_text(l: &LlmTry) -> String {
    if l.state == VoiceState::Error {
        return format!("Couldn't load it: {}", l.error);
    }
    format!(
        "{}, on {}: about {} MB, downloaded once.",
        l.label,
        if l.on_cpu {
            "this computer's processor"
        } else {
            "this computer's graphics card"
        },
        l.download_mb.round()
    )
}

/// A service's state as its row says it.
fn status(b: &mut Build, said: &str) {
    b.add(
        El::text(said, Style::new(13.0, 600), TEXT)
            .fixed()
            .access(Kind::Box, said)
            .role("status"),
    );
}

/// The speed test's line (`benchText`).
pub(super) fn bench_text(v: &VoiceTry) -> String {
    if v.testing {
        return "Testing…".into();
    }
    let Some(b) = v.bench else {
        return "How fast this computer makes speech while the game keeps drawing.".into();
    };
    // (`benchVerdict`.)
    let verdict = if b.line_ms <= 1500.0 && b.worst_frame_ms < 50.0 {
        "smooth"
    } else if b.line_ms <= 3000.0 {
        "lines may start a moment late"
    } else {
        "too slow here: voices may pause"
    };
    format!(
        "{}: {:.1} s per line, {:.1}× real time, {verdict}",
        if b.on_cpu {
            "On the processor"
        } else {
            "On the graphics card"
        },
        b.line_ms / 1000.0,
        1.0 / b.rtf
    )
}

fn voices(b: &mut Build, s: &mut Shell) {
    let (st, v, l, asks) = (&mut s.settings, &s.voice, &s.llm, &mut s.asks);
    section(b, "Voices", |b| {
        row(
            b,
            "Resident voices",
            "Residents speak out loud, in English.",
            &format!(
                "The resident you're looking at, and conversations you start. Runs on this computer; the voices download about {} MB once.",
                v.download_mb.round()
            ),
            &["Experimental"],
            false,
            |b| {
                b.toggle("Resident voices", &mut st.voices);
            },
        );
        if st.voices {
            let hint = match st.voice_device {
                Device::Auto => {
                    "Auto uses the graphics card, and steps down to the processor if it is missing or too slow."
                }
                Device::Gpu => "The graphics card makes a line in a fraction of a second.",
                Device::Cpu => {
                    "The processor keeps up with speech, but uses more power than the graphics card."
                }
            };
            row(
                b,
                "Runs on",
                hint,
                "The graphics card is much faster; Auto only moves to the processor when it has to, and says so.",
                &[],
                false,
                |b| {
                    pick(
                        b,
                        "Runs on",
                        &[
                            ("Auto", Device::Auto),
                            ("Graphics card", Device::Gpu),
                            ("Processor", Device::Cpu),
                        ],
                        &mut st.voice_device,
                    );
                },
            );
            row(b, "Voice volume", "", "", &[], false, |b| {
                volume(b, "Voice volume", &mut st.voice_volume, false);
            });
            row(
                b,
                "Voice model",
                &model_status(v, st.voice_device),
                "Ten voices, five women's and five men's, each resident with their own pitch, depth and speed, children higher and smaller. Supertonic 3 is © Supertone, BigScience OpenRAIL-M licence (its use restrictions apply).",
                &[],
                false,
                |b| match v.state {
                    VoiceState::Loading => b.busy("Downloading the voices", Some(v.progress)),
                    VoiceState::Ready => status(b, "Ready"),
                    VoiceState::Error => status(b, "Failed"),
                    VoiceState::Off => status(b, "Not loaded"),
                },
            );
            row(b, "Try the voices", &bench_text(v), "", &[], false, |b| {
                b.with(El::row().gap(8.0).fixed(), |b| {
                    if b.button(
                        Button::new("Hear a sample")
                            .tone(Tone::Ghost)
                            .busy(v.sampling)
                            .disabled(v.sampling),
                    )
                    .clicked
                    {
                        asks.push(Ask::VoiceSample);
                    }
                    if b.button(
                        Button::new("Speed test")
                            .tone(Tone::Ghost)
                            .busy(v.testing)
                            .disabled(v.testing),
                    )
                    .clicked
                    {
                        asks.push(Ask::VoiceSpeedTest);
                    }
                });
            });
        }
    });
    if !st.voices {
        return;
    }
    section(b, "What residents say", |b| {
        let badges: &[&str] = if st.voice_writer == VoiceWriter::Llm {
            &["Experimental"]
        } else {
            &[]
        };
        row(
            b,
            "Lines",
            "Hand-written, or written by a small language model.",
            "The model runs on this computer and writes each line from who the resident is and what's going on: traits, mood, plans, job, what's around them, the time of day.",
            badges,
            false,
            |b| {
                pick(
                    b,
                    "Lines",
                    &[
                        ("Hand-written", VoiceWriter::Lines),
                        ("Language model", VoiceWriter::Llm),
                    ],
                    &mut st.voice_writer,
                );
            },
        );
        row(
            b,
            "Subtitles",
            "Spoken lines also show in the speech bubble.",
            "",
            &[],
            false,
            |b| {
                b.toggle("Subtitles", &mut st.subtitles);
            },
        );
    });
    if st.voice_writer == VoiceWriter::Llm {
        section(b, "Language model", |b| {
            let hint = match st.llm_device {
                Device::Auto => {
                    "Auto uses the graphics card, and steps down to the processor if it is missing or too slow."
                }
                Device::Gpu => "The graphics card writes a line in under a second.",
                Device::Cpu => {
                    "The processor takes several seconds a line: on most computers too long for residents to say it."
                }
            };
            row(
                b,
                "Runs on",
                hint,
                "The graphics card is many times faster; Auto only moves to the processor when the card is missing or the test finds it too slow.",
                &[],
                false,
                |b| {
                    pick(
                        b,
                        "Language model runs on",
                        &[
                            ("Auto", Device::Auto),
                            ("Graphics card", Device::Gpu),
                            ("Processor", Device::Cpu),
                        ],
                        &mut st.llm_device,
                    );
                },
            );
            // While it downloads (or starts): the bar, else its state.
            let downloading = l.state == VoiceState::Loading;
            let loading = if l.progress < 1.0 {
                format!("Downloading {}", l.label)
            } else {
                format!("Starting {}", l.label)
            };
            let loaded = (l.progress < 1.0).then_some(l.progress);
            row(
                b,
                "Model",
                &llm_text(l),
                &format!("{} Licence: {}.", l.about, l.licence),
                &[],
                false,
                |b| match l.state {
                    VoiceState::Loading if !l.testing => b.busy(&loading, loaded),
                    VoiceState::Loading => status(b, "Loading"),
                    VoiceState::Ready => status(b, "Ready"),
                    VoiceState::Error => status(b, "Failed"),
                    VoiceState::Off => status(b, "Not loaded"),
                },
            );
            let hint = if l.testing {
                "Writes and speaks a few lines, to see that it runs well enough here."
            } else {
                &l.report
            };
            row(b, "On this computer", hint, "", &[], false, |b| {
                if l.testing {
                    if downloading {
                        b.busy(&loading, Some(loaded.unwrap_or(l.test_progress)));
                    } else {
                        b.busy(&l.step, Some(l.test_progress));
                    }
                    if b.button(Button::new("Stop").tone(Tone::Ghost).disabled(l.stopping))
                        .clicked
                    {
                        asks.push(Ask::LlmStop);
                    }
                } else if b
                    .button(
                        Button::new(if l.tested { "Test again" } else { "Test" }).tone(Tone::Ghost),
                    )
                    .clicked
                {
                    asks.push(Ask::LlmTest);
                }
            });
            let hint = if l.written.is_empty() {
                "Writes a line for a sample moment and says it.".into()
            } else {
                format!("\u{201c}{}\u{201d}", l.written)
            };
            row(b, "Try the model", &hint, "", &[], false, |b| {
                if l.writing && downloading {
                    b.busy(&loading, loaded);
                }
                let label = if l.writing && !downloading {
                    "Writing…"
                } else {
                    "Write a sample line"
                };
                if b.button(
                    Button::new(label)
                        .tone(Tone::Ghost)
                        .busy(l.writing)
                        .disabled(l.writing || l.testing),
                )
                .clicked
                {
                    asks.push(Ask::LlmSample);
                }
            });
        });
    }
}

/// The keys, by area: each a keycap, and what it does.
/// A shortcut: its keycaps and what it does.
type Shortcut = (&'static [&'static str], &'static str);

const SHORTCUTS: [(&str, &[Shortcut]); 7] = [
    (
        "Time",
        &[
            (&["Space"], "Pause / resume"),
            (&["1", "–", "3"], "Game speed"),
            (&["4"], "Super speed (30×; 60× in quiet hours)"),
            (&["0"], "Pause"),
        ],
    ),
    (
        "Residents",
        &[
            (
                &["Click"],
                "Look at a resident, use an object, walk somewhere",
            ),
            (&["Tab"], "Next resident"),
            (&["F"], "Follow the resident"),
        ],
    ),
    (
        "Walking as a resident (Walk in their panel)",
        &[
            (&["W", "S"], "Walk forward / back"),
            (&["A", "D"], "Turn left / right"),
            (&["Q", "E"], "Step left / right"),
            (&["Drag"], "Look around"),
            (&["F"], "Use what is in front, or talk to whoever is there"),
            (&["Esc"], "Stop walking"),
        ],
    ),
    (
        "Camera",
        &[
            (&["Drag"], "Rotate (left) / pan (right or Ctrl+left)"),
            (&["Wheel"], "Zoom"),
            (&["Arrows"], "Rotate (Ctrl+arrows: pan)"),
            (&["+", "−"], "Zoom in / out"),
            (&["PgUp", "PgDn"], "Storey up / down"),
            (&["H"], "Whole house"),
            (&["W"], "Walls up / cutaway / down"),
        ],
    ),
    (
        "Modes and panels",
        &[
            (&["L"], "Live"),
            (&["B"], "Build"),
            (&["V"], "Build: Furnish"),
            (&["C"], "Build: Construct (walls, rooms, paint)"),
            (&["O"], "Build: Home (how the rooms are doing)"),
            (&["G"], "Build: Land (shape the world)"),
            (&["P"], "Planner"),
            (&["J"], "Journal"),
            (&["M"], "Town map"),
            (&["Esc"], "Close / step back / pause menu"),
        ],
    ),
    (
        "Build",
        &[
            (&["R"], "Rotate (Shift: finer step)"),
            (&["E", "Alt"], "Eyedropper"),
            (&["Shift", "Click"], "Paint or floor a whole room"),
            (&["Del"], "Sell"),
            (&["Ctrl", "Z"], "Undo"),
            (&["Ctrl", "Y"], "Redo"),
        ],
    ),
    (
        "Other",
        &[
            (&["F3"], "Performance overlay"),
            (&["F8"], "Save a debug report"),
        ],
    ),
];

fn controls(b: &mut Build, s: &mut Shell) {
    let st = &mut s.settings;
    section(b, "Mouse", |b| {
        row(
            b,
            "Clicking residents",
            "Look first opens their panel; Give orders commands at once.",
            "Give orders: clicks command the selected resident straight away.",
            &[],
            false,
            |b| {
                pick(
                    b,
                    "Clicking residents",
                    &[
                        ("Look first", DirectControl::Inspect),
                        ("Give orders", DirectControl::Always),
                    ],
                    &mut st.direct_control,
                );
            },
        );
        row(
            b,
            "Camera sensitivity",
            "Rotate, pan and zoom speed.",
            "",
            &[],
            false,
            |b| {
                b.slider(
                    "Camera sensitivity",
                    &mut st.camera_sensitivity,
                    0.5,
                    2.0,
                    0.1,
                );
                b.add(
                    El::text(
                        &format!("{:.1}×", st.camera_sensitivity),
                        Style {
                            weight: 600,
                            ..SMALL
                        },
                        TEXT_MUTED,
                    )
                    .w(40.0)
                    .tabular(),
                );
            },
        );
    });
    section(b, "Keyboard", |b| {
        shortcuts(b);
    });
}

/// The keyboard shortcuts grid (shared between Settings › Controls and the Pause menu's Controls modal).
pub(super) fn shortcuts(b: &mut Build) {
    b.with(
        El::new()
            .key("shortcuts")
            .grid(2)
            .gap(16.0)
            .class("shortcuts"),
        |b| {
            for (title, keys) in SHORTCUTS {
                b.with(El::column().key(title).gap(4.0), |b| {
                    b.add(El::text(title, Style::new(12.0, 650), TEXT_STRONG).wrapped());
                    for (caps, action) in keys {
                        b.with(
                            El::row().key(*action).gap(8.0).align(AlignItems::CENTER),
                            |b| {
                                b.with(El::row().gap(3.0).w(102.0).fixed(), |b| {
                                    for cap in *caps {
                                        if *cap == "–" {
                                            b.add(El::text("–", SMALL, TEXT_MUTED));
                                        } else {
                                            b.add(
                                                El::text(cap, Style::new(11.0, 650), TEXT)
                                                    .pad_xy(6.0, 2.0)
                                                    .bg(SURFACE_MUTED, 6.0)
                                                    .border(1.0, HAIRLINE),
                                            );
                                        }
                                    }
                                });
                                b.add(El::text(action, SMALL, TEXT_MUTED).wrapped().grow());
                            },
                        );
                    }
                });
            }
        },
    );
}
