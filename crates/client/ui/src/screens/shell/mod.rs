//! The shell's screens: the main
//! menu over its backdrop, the loading screen, the pause menu, Load game, Settings, Credits, and over the game the
//! stream pill, the performance overlay and the toasts. The crash screen is the shell's own DOM
//! (`client-shell/src/crash.rs`): it must show when this module can no longer run.
//!
//! The screens are functions of `Shell`, the state they show; what the player asks for that takes more than a
//! change of that state (open a save, write one, a file picked) is pushed onto `Shell::asks` for the app to do
//! (`client/app/src/main_loop/shell_ui.rs`), which writes the answers back into `Shell`.

mod credits;
mod load;
mod loading;
mod menu;
mod over;
mod pause;
mod settings;

#[cfg(test)]
mod tests;

use crate::kit::Build;
use client_base::protocol_ui::Lifespan;
use client_base::saves_rules::SaveMeta;
use client_base::settings::Settings;
use std::collections::HashMap;

pub use menu::{BACKDROP, backdrop, backdrop_images};

/// The game's version, as the menu's footer and the credits say it.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The screen under everything (`app.screen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Menu,
    /// A game starting: its loading screen over it.
    Loading,
    Game,
}

/// A dialog over the screen (`app.overlay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Load,
    Settings,
    Controls,
    Credits,
}

/// What the pause menu shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pause {
    #[default]
    Main,
    Save,
    Quit,
}

/// What the player asked for that the app does.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Open this save (Continue, Load).
    Open(String),
    Delete(String),
    Export(String),
    /// The file picker for a save to import.
    Import,
    /// Save the game under this name; then back to the menu when `quit`.
    Save {
        name: String,
        quit: bool,
    },
    /// Leave the game without saving.
    Quit,
    /// The loading screen's way back.
    Back,
    /// New game.
    NewGame,
    /// Settings changed (the app writes them and applies what applies live).
    Settings,
    /// Settings > Voices: say a sample line; run the voices' speed test.
    VoiceSample,
    VoiceSpeedTest,
    /// Settings > Voices, the language model: run its device test again; stop it; write and say a sample line.
    LlmTest,
    LlmStop,
    LlmSample,
    /// Settings > Gameplay, this game: its lifespan; whether its residents move on their own.
    Lifespan(Lifespan),
    PlayerMoves(bool),
    /// Settings > Interface > Game state: play this pasted state; copy the game's.
    LoadState(String),
    CopyState,
    /// The performance overlay's Save debug report (as F8).
    Report,
}

/// The voice model as Settings > Voices shows it (`voiceStatus`): the app's, each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceTry {
    pub state: VoiceState,
    /// It runs (or ran last) on the processor, not the graphics card.
    pub on_cpu: bool,
    /// The download, 0 to 1, while loading; why it failed.
    pub progress: f32,
    pub error: String,
    /// The last speed test's (kept for this model and computer).
    pub bench: Option<VoiceBench>,
    /// The download (MB) once loaded.
    pub download_mb: f64,
    /// A sample being made; the speed test running.
    pub sampling: bool,
    pub testing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VoiceState {
    #[default]
    Off,
    Loading,
    Ready,
    Error,
}

/// A speed test's result (`BenchResult`): where, the median line's time (ms) and real-time factor, the worst frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceBench {
    pub on_cpu: bool,
    pub line_ms: f64,
    pub rtf: f64,
    pub worst_frame_ms: f64,
}

/// The language model as Settings > Voices shows it (`llmStatus`, `deviceTest`, the sample): the app's, each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LlmTry {
    pub state: VoiceState,
    /// The download, 0 to 1, while loading; why it failed.
    pub progress: f32,
    pub error: String,
    /// It runs (or would run) on the processor, not the graphics card (`llmOn`).
    pub on_cpu: bool,
    pub download_mb: f64,
    /// The model's name, a line about it, its licence (`MODEL`).
    pub label: &'static str,
    pub about: &'static str,
    pub licence: &'static str,
    /// The device test running: what it does, how far (0 to 1), asked to stop; whether it ran here where the
    /// model runs, and what it found (`deviceText`).
    pub testing: bool,
    pub step: String,
    pub test_progress: f32,
    pub stopping: bool,
    pub tested: bool,
    pub report: String,
    /// A sample line being written; the last one written (or why there is none).
    pub writing: bool,
    pub written: String,
}

/// A line over everything for a while.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u32,
    pub text: String,
    pub until: f64,
}

/// The streaming of models and maps while playing (`streamState`): files in, of how many, still going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub done: u32,
    pub total: u32,
    pub active: bool,
    pub label: String,
    /// When the pill goes after the stream ended (4 s later).
    pub hide_at: Option<f64>,
}

/// The game in play, as the pause menu says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub household: String,
    pub day: f64,
    pub minute: f64,
    /// How fast its residents age, and whether they move on their own (Settings > Gameplay).
    pub lifespan: Lifespan,
    pub player_moves: bool,
}

/// Everything the shell's screens show, and what they were asked.
pub struct Shell {
    pub screen: Screen,
    /// New game can be picked (the app's `?newgame`): it asks `Ask::NewGame`.
    pub new_game: bool,
    pub overlay: Option<Overlay>,
    /// The pause menu over the game.
    pub pause: Option<Pause>,
    /// The saves, newest first (None: not read yet), and why they could not be read.
    pub saves: Option<Vec<SaveMeta>>,
    pub saves_error: String,
    /// Continue's save: the newest one this version can open.
    pub latest: Option<SaveMeta>,
    /// The saves' pictures as painter images, by save id (with their size).
    pub thumbs: HashMap<String, (u32, f32, f32)>,
    /// Load game: the save whose delete asks first; what failed; an import under way.
    pub confirm_delete: Option<String>,
    pub load_error: String,
    pub importing: bool,
    /// The settings as the screens edit them (the app writes them on `Ask::Settings`).
    pub settings: Settings,
    /// Settings: the page open, "Reset this page" asking, the preset when it opened in a game.
    pub page: usize,
    pub confirm_reset: bool,
    pub graphics_at_open: Option<client_base::quality::GraphicsPreset>,
    /// The frame rate cap's own number (Custom).
    pub fps_custom: String,
    pub fps_custom_on: bool,
    /// Game state: what was pasted, and why it could not be played.
    pub pasted: String,
    pub state_error: String,
    pub game: Game,
    /// The pause menu's save name, and a save under way.
    pub save_name: String,
    pub busy: bool,
    /// The loading screen: how far (0 to 1, never back), what it waits for, when it began; a game that would not
    /// start: its title and why.
    pub progress: f32,
    pub progress_label: String,
    pub loading_since: f64,
    pub failed: Option<(String, String)>,
    pub toasts: Vec<Toast>,
    next_toast: u32,
    pub stream: Stream,
    /// The performance overlay's rows (F3, or the setting): a label and its value, a heading where the value is
    /// empty.
    pub perf: Vec<(String, String)>,
    /// The menu's picture of the last world made (a painter image and its size) and the town's name.
    pub still: Option<(u32, f32, f32)>,
    pub still_name: String,
    /// The menu's landscape is drawn (its image is in the painter).
    pub backdrop: bool,
    /// The page's clock (`Date.now()`, ms): what the saves' times are measured against.
    pub wall: f64,
    /// A day's date as the page's locale writes it (`toLocaleDateString`): the app's.
    pub date: Option<fn(f64) -> String>,
    /// The renderer's name for the footer.
    pub api: &'static str,
    /// Settings > Voices: the voice model and its speed test.
    pub voice: VoiceTry,
    pub llm: LlmTry,
    pub asks: Vec<Ask>,
}

/// How long a toast stays (ms), as `toast()`'s default.
pub const TOAST_MS: f64 = 3200.0;
/// After this long the loading screen offers a way back (ms).
pub const SLOW_MS: f64 = 30_000.0;

impl Shell {
    pub fn new(settings: Settings) -> Shell {
        Shell {
            settings,
            api: "WebGPU",
            screen: Default::default(),
            new_game: false,
            overlay: Default::default(),
            pause: Default::default(),
            saves: Default::default(),
            saves_error: Default::default(),
            latest: Default::default(),
            thumbs: Default::default(),
            confirm_delete: Default::default(),
            load_error: Default::default(),
            importing: Default::default(),
            page: Default::default(),
            confirm_reset: Default::default(),
            graphics_at_open: Default::default(),
            fps_custom: Default::default(),
            fps_custom_on: Default::default(),
            pasted: Default::default(),
            state_error: Default::default(),
            game: Default::default(),
            save_name: Default::default(),
            busy: Default::default(),
            progress: Default::default(),
            progress_label: Default::default(),
            loading_since: Default::default(),
            failed: Default::default(),
            toasts: Default::default(),
            next_toast: Default::default(),
            stream: Default::default(),
            perf: Default::default(),
            still: Default::default(),
            still_name: Default::default(),
            backdrop: Default::default(),
            wall: Default::default(),
            date: Default::default(),
            voice: Default::default(),
            llm: Default::default(),
            asks: Default::default(),
        }
    }

    /// A toast shown from `now` for `ms`.
    pub fn toast(&mut self, text: &str, now: f64, ms: f64) {
        self.next_toast += 1;
        self.toasts.push(Toast {
            id: self.next_toast,
            text: text.into(),
            until: now + ms,
        });
    }

    /// The saves as read: Continue's is the newest that `playable` says opens.
    pub fn set_saves(&mut self, saves: Vec<SaveMeta>, playable: impl Fn(&SaveMeta) -> bool) {
        self.latest = saves.iter().find(|s| playable(s)).cloned();
        self.saves = Some(saves);
    }

    /// A game starting from `now`: the loading screen.
    pub fn start_loading(&mut self, now: f64) {
        self.screen = Screen::Loading;
        self.overlay = None;
        self.pause = None;
        self.progress = 0.0;
        self.progress_label = "Loading the game".into();
        self.loading_since = now;
        self.failed = None;
    }

    /// Back to the main menu.
    pub fn to_menu(&mut self) {
        self.screen = Screen::Menu;
        self.overlay = None;
        self.pause = None;
        self.failed = None;
        self.busy = false;
        self.game = Game::default();
    }

    /// Something holds the game still: the pause menu or a dialog over it.
    pub fn holds_game(&self) -> bool {
        self.screen == Screen::Game && (self.pause.is_some() || self.overlay.is_some())
    }

    /// Escape for the shell's part of the Escape ladder, when nothing of the interface took it: a dialog closes,
    /// the pause menu steps back or closes, in a game with nothing open the pause menu opens. Whether it was taken.
    pub fn escape(&mut self) -> bool {
        if self.overlay.is_some() {
            self.overlay = None;
            return true;
        }
        match (self.screen, self.pause) {
            (Screen::Game, Some(Pause::Main)) => self.pause = None,
            (Screen::Game, Some(_)) => self.pause = Some(Pause::Main),
            (Screen::Game, None) => self.pause = Some(Pause::Main),
            _ => return false,
        }
        true
    }
}

/// When `at` was, as the saves say it (`timeAgo`).
pub(crate) fn ago(s: &Shell, at: f64) -> String {
    client_logic::format::time_ago(s.wall, at)
        .unwrap_or_else(|| s.date.map_or_else(String::new, |date| date(at)))
}

/// What lies over any screen, New game's steps too: the performance overlay (F3) and the toasts.
pub fn over_all(b: &mut Build, s: &mut Shell) {
    if s.settings.show_fps && !s.perf.is_empty() {
        over::perf(b, &s.perf, &mut s.asks);
    }
    let now = b.now();
    over::toasts(b, s, now);
}

/// The shell's screens for this frame.
pub fn screen(b: &mut Build, s: &mut Shell) {
    let now = b.now();
    match s.screen {
        // (Over the menu too: the game's data streams from there.)
        Screen::Menu => {
            menu::menu(b, s);
            over::stream(b, s, now);
        }
        Screen::Loading => loading::loading(b, s, now),
        Screen::Game => {
            over::stream(b, s, now);
            if s.pause.is_some() {
                pause::pause(b, s);
            }
        }
    }
    over_all(b, s);
    match s.overlay {
        Some(Overlay::Load) => {
            if b.modal("Load game", 640.0, |b| load::load(b, s)) {
                s.overlay = None;
                s.confirm_delete = None;
            }
        }
        Some(Overlay::Settings) => {
            let before = s.settings.clone();
            if b.modal("Settings", 880.0, |b| settings::settings(b, s)) {
                s.overlay = None;
                s.confirm_reset = false;
            }
            if s.settings != before {
                s.asks.push(Ask::Settings);
            }
        }
        Some(Overlay::Controls) => {
            if b.modal("Controls & shortcuts", 720.0, settings::shortcuts) {
                s.overlay = None;
            }
        }
        Some(Overlay::Credits) if b.modal("Credits", 560.0, credits::credits) => s.overlay = None,
        Some(Overlay::Credits) | None => {}
    }
}
