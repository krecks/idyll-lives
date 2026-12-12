//! The shell's screens in the game: `client_ui::screens::shell` driven by the client's loop. On the game's own
//! page (`/` without a probe's or the bench's keys) the main menu shows first; Continue or Load opens a stored
//! save into the lot view, behind the loading screen; Escape pauses; the pause
//! menu saves, loads and quits; the game's autosave runs on the setting's timer. Pass 14 draws the interface over
//! the game's picture (`Lot::draw_top`), its glass from the composed picture; on the menu over the backdrop alone.
//!
//! Also here: how the kit meets the shell (`input`, `heard`, `encode`), and what the shell needs for the crash
//! screen's "Save and reload" (`ToShell::Playing`).

use super::Size;
use super::lot_view::{self, LotView};
use client_base::protocol_ui::SaveProblem;
use client_base::protocol_worker::FromWorker;
use client_base::saves_rules::{SaveMeta, SaveRecord, import_problem_text};
use client_game::bridge::Status;
use client_game::host::{self, Begin, GameData, Host, NewLot, StartRequest};
use client_game::jobs::TownJobs;
use client_game::persist::TAG_KINDS;
use client_game::persist::{self, Opened, Saves};
use client_logic::new_game::NewGameRequest;
use client_render::device::{Gpu, wgpu};
use client_render::frame::{Frame, Renderer};
use client_render::post::{Post, Top};
use client_ui::a11y::{Heard, Kind, Op};
use client_ui::kit::path::Drawing;
use client_ui::kit::{Canvas, Pointer, Ui};
use client_ui::paint::{GLASS_BLUR, Painter};
use client_ui::screens::build::{self as build_screens, BuildUi, PICTURES_IMAGE, STAGE_IMAGE};
use client_ui::screens::live::{self, Hud};
use client_ui::screens::planner::{self, Planner};
use client_ui::screens::shell::{self as screens, Ask, Screen, Shell, TOAST_MS};
use client_web::bundle;
use client_web::events::{Input, PointerKind};
use client_web::stream::Stream;
use client_web::worker::{self, Link, ToShell};
use js_sys::{Array, Function, Object, Promise, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

mod act;
mod errands;
mod fetch;
mod frame;
mod mirror;
mod new_game;
mod planner_view;
mod report;
mod session;

use fetch::*;
pub use mirror::{encode, heard};
use planner_view::*;
use report::*;

/// The icons the shell's screens show (their files in the manifest).
const ICONS: [&str; 19] = [
    "icon.ui.plus",
    "icon.ui.back",
    "icon.ui.dice",
    "icon.ui.load",
    "icon.ui.settings",
    "icon.ui.info",
    "icon.ui.save",
    "icon.ui.speed1",
    "icon.ui.close",
    "icon.ui.trash",
    // (New game's town editor's.)
    "icon.ui.search",
    "icon.ui.blueprint",
    "icon.ui.floor",
    "icon.ui.home",
    "icon.ui.town",
    "icon.ui.undo",
    "icon.ui.rotate",
    "icon.ui.move",
    "icon.ui.eraser",
];
/// A new canvas size is held this long before the backdrop is drawn for it (ms).
const BACKDROP_SETTLE_MS: f64 = 200.0;
/// The thumbnails and the menu's still: painter images from this id on.
const FIRST_IMAGE: u32 = 16;
/// How often the crash save's details are brought up to date while playing (ms).
const PLAYING_MS: f64 = 5000.0;
/// The menu stands this long before the latest save's game is prepared behind it.
const PREPARE_AFTER_MS: f64 = host::PREPARE_AFTER_MS;
/// How long the loading screen waits for the whole town to settle before taking the menu still (ms).
const STILL_SETTLE_MAX_MS: f64 = 20_000.0;
/// The longest the loading screen stays up for the game's first sounds once its lot is drawn (ms): a slow machine
/// plays without them, as they come.
const SOUNDS_WAIT_MS: f64 = 5_000.0;
/// How often the performance overlay (F3) reads its numbers (ms).
const PERF_EVERY_MS: f64 = 250.0;

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query
        .split(['&', '#'])
        .filter_map(|p| p.split_once('=').or(Some((p, ""))))
        .find_map(|(k, v)| (k == key).then_some(v))
}

/// The game's own page: the main menu first. A probe's page, the bench's scenes and the dev pages (`gallery`,
/// `build`), and `?lot=1` (the village save's lot at once) go straight to what they show.
pub fn asked(url: &str) -> bool {
    ["probe", "bench", "gallery", "dev", "build", "lot"]
        .iter()
        .all(|k| param(url, k).is_none())
}

/// A bench page asked to keep the game's interface (`?bench=…&hud=1` or `hud=game`: `cargo webbench render --hud 1`): the HUD
/// over the bench's game, no menu. Only when asked for, so the other tools' bench
/// pages stay as they were.
pub fn over_bench(url: &str) -> bool {
    param(url, "bench").is_some() && matches!(param(url, "hud"), Some("1" | "game"))
}

/// An input event from the shell given to the interface. Whether the interface took it (else it is the game's).
pub fn input(ui: &mut Ui, event: &Input) -> bool {
    match event {
        Input::Pointer {
            kind,
            x,
            y,
            button,
            clicks,
            ..
        } => {
            let kind = match kind {
                PointerKind::Down => Pointer::Down,
                // (The canvas is left for a widget's mirror element too, which lies on it: the place says which.)
                PointerKind::Move | PointerKind::Leave => Pointer::Move,
                PointerKind::Up => Pointer::Up,
                PointerKind::Cancel => Pointer::Cancel,
                PointerKind::Click => Pointer::Click(*clicks),
            };
            ui.pointer(kind, *x as f32, *y as f32, *button)
        }
        Input::Wheel {
            x,
            y,
            dx,
            dy,
            delta_mode,
            ..
        } => ui.wheel_xy(*x as f32, *y as f32, *dx as f32, *dy as f32, *delta_mode),
        Input::Key {
            down: true,
            key,
            editable,
            mods,
            ..
        } => {
            // (Shift with an arrow key goes on as "Shift+ArrowUp": a planner block resizes by it.)
            if mods & client_web::events::SHIFT != 0 && key.starts_with("Arrow") {
                ui.key(&format!("Shift+{key}"), *editable)
            } else {
                ui.key(key, *editable)
            }
        }
        Input::Focus(false) => {
            ui.blur();
            false
        }
        _ => false,
    }
}

/// "5 Mar": a saved date as the browser writes it (`{ day: 'numeric', month: 'short' }`).
fn short_date(iso: &str) -> String {
    let options = Object::new();
    let _ = js_sys::Reflect::set(&options, &"day".into(), &"numeric".into());
    let _ = js_sys::Reflect::set(&options, &"month".into(), &"short".into());
    js_sys::Date::new(&iso.into())
        .to_locale_date_string("default", &options)
        .into()
}

/// What an errand off the frame brought back.
enum Done {
    Saves(Result<Vec<SaveMeta>, String>),
    Opened(Result<Box<Opened>, String>),
    /// The latest save opened behind the menus, to prepare its game.
    Prepared(Result<Box<Opened>, String>),
    /// The autosave slot of the game opened: its id and name.
    Slot(String, String),
    Refused(String),
    Saved {
        ok: Result<(), String>,
        quit: bool,
        auto: bool,
    },
    Failed(String),
    Imported(Result<String, String>),
    Image(String, JsValue),
    Still(JsValue, String),
    Icon(String, Drawing),
    /// A New game on its way: the loading screen's step.
    NewStep(&'static str, f32),
    /// New game as the steps open: Move in's request (or why the world could not be made).
    NewRequest(Result<Box<NewGameRequest>, String>),
    /// The town file of a New game's request.
    NewLot(Box<NewGameRequest>, Result<NewLot, String>),
    /// The main menu's picture of a New game's town, taken and kept (or not).
    StillKept,
    /// The town file of New game's stage (its town's key).
    StageLot(String, Result<NewLot, String>),
    /// A debug report off the game kept (where), or why not; `?debugReport=<name>` ready to open.
    Reported(Result<String, String>),
    Reopened(Result<crate::debug::report::Reopen, String>),
    /// Settings' game state: the pasted one kept (its slot), or why not; the game's copied, or why not.
    Pasted(Result<String, String>),
    Copied(Result<(), String>),
}

/// The site's manifest entries, once fetched (the icons are found in them).
type Manifest = Rc<RefCell<Option<Rc<serde_json::Map<String, serde_json::Value>>>>>;

/// The game opened: what its saves carry on.
struct Playing {
    opened: Opened,
    /// Its autosave slot (id, name), once known.
    slot: Option<(String, String)>,
}

/// The shell's screens: the interface, its painter, what they show, and the errands under way.
pub struct ShellUi {
    /// The system's `prefers-reduced-motion` (the main loop's), with the setting: Reduce motion (`reduced`).
    pub system_still: bool,
    ui: Ui,
    painter: Painter,
    pub shell: Shell,
    done: Rc<RefCell<Vec<Done>>>,
    wake: Rc<dyn Fn()>,
    saves: Saves,
    link: Link,
    url: String,
    files: Object,
    playing: Option<Playing>,
    /// The game prepared behind the menus (the lot view `hidden`) or started: `host`'s entry (the latest save's id and
    /// time, a New game's request), the prepared save's record once opened. A save that failed to prepare is not tried
    /// again (Continue says why).
    host: Host,
    prepared: Option<Box<Opened>>,
    new_data: NewData,
    /// New game's five steps while they are up, over the menu's backdrop.
    setup: Option<super::setup::NewGame>,
    /// The renderer's picture size and the pixel ratio as last framed (New game's stage draws with them).
    render_ratio: ((u32, u32), f64),
    /// A New game's town whose picture the main menu is to show (its name and when `shown()` first came), and
    /// the picture being taken.
    still_wanted: Option<(String, Option<f64>)>,
    still_taking: bool,
    /// A New game's stretches as they end (ms from New game or Move in): told on the console once it is up.
    new_marks: Vec<(&'static str, f64)>,
    prepare_failed: Option<(String, f64)>,
    /// When the menu was last shown (ms): the game is prepared a moment later, once the menu has settled.
    menu_since: f64,
    /// The game is held by a menu (told to the sim).
    held: bool,
    text_focused: bool,
    saves_seen: Option<u32>,
    /// The page's downloads: the game's data streamed from the menu, which the stream pill shows.
    stream: Stream,
    next_image: u32,
    /// A file pick waiting: its id.
    picking: Option<u32>,
    shown: bool,
    /// When the game's autosave is next due, and when the crash save's details were last told (ms).
    /// `autosaved_at`: when it last autosaved (the wall clock, ms; a hidden page has no frames to tell the time by).
    autosaved_at: f64,
    autosave_at: f64,
    told_at: f64,
    /// The lot's first picture: frames since (the loading screen goes after a couple), and when (ms).
    since_shown: u32,
    shown_at: Option<f64>,
    /// When the performance overlay's numbers were last read (ms).
    perf_at: f64,
    /// The renderer's frames drawn and drawn for the water alone at that read (`perf_rows`).
    perf_seen: [u64; 2],
    keys: Vec<String>,
    /// The HUD over the game: its state, what it was last built from (the game's groups' generations and the
    /// town's choice), whether its icons were asked for, the session's pause menu as last seen.
    hud: Hud,
    hud_from: u64,
    hud_icons: bool,
    pause_seen: bool,
    /// The newest of the session's toasts handed to the screens' (its id; a new game counts from 0 again).
    toast_seen: u32,
    /// The game's lot view was told the canvas' size (it is made after the page's resize came: its picks and the
    /// HUD's projections need it).
    lot_sized: bool,
    /// A game was opened since the client last asked (`take_opened`: the Graphics setting is taken then).
    opened: bool,
    /// The canvas the backdrop was drawn for, and the size it is waiting to settle at (with when it came).
    backdrop_for: (u32, u32),
    resized: ((u32, u32), f64),
    /// The last `__shell` told (bench builds), and when.
    /// The site's assets, the icons' list (the manifest's entries, once fetched), the icons asked for, and the
    /// generations of the bubbles and room tags last laid over the game.
    assets: String,
    manifest: Manifest,
    icons_asked: std::collections::HashSet<String>,
    /// Creation's stage picture the painter has (`NewGame::creator_made`).
    creator_seen: u32,
    overlays_seen: (u64, u64, usize),
    /// Build mode's screens: their state, whether the game is in Build mode and what they were last built
    /// from, their icons asked for, the pictures' textures as the painter last took them.
    build: BuildUi,
    /// The planner over the HUD, and what the session last said of it (open in Live, whose).
    planner: Planner,
    planner_seen: (bool, Option<f64>),
    build_seen: (bool, bool, u64),
    /// Active soundtrack mood while in Build mode (`Home` keeps whichever tab mood was playing).
    build_mood: client_audio::soundtrack::Mood,
    /// Last menu-side soundtrack mood (`Menu` or `Neighbourhood`), carried seamlessly through Loading.
    menu_mood: client_audio::soundtrack::Mood,
    build_icons: bool,
    build_images: (bool, u32),
    /// The portraits' atlas given to the painter, and the faces answered when the screens were last built.
    faces_seen: (bool, u32),
    #[cfg(feature = "bench")]
    reported: (String, f64),
    /// F8 off the game: a report asked for (taken in the frame, with the renderer), and one being kept; the camera a
    /// reopened report's game opens with.
    report_asked: bool,
    reporting: bool,
    pose_due: Option<client_base::render_types::CameraPose>,
    restore_due: Option<String>,
    /// `&measure=1` (bench builds): the GPU's passes, frames and the interface's work since the screens last
    /// changed, in `__shell.measure`.
    #[cfg(feature = "bench")]
    measure: Option<Measure>,
}

/// A measure since the screens last changed (bench builds).
#[cfg(feature = "bench")]
#[derive(Default)]
struct Measure {
    key: String,
    since: f64,
    frames: u64,
    held: u64,
    /// Frames the interface built, and its build, layout and paint (ms) summed.
    built: u32,
    work: [f64; 3],
}

impl ShellUi {
    /// Reduce motion: the setting or the system's.
    pub fn reduced(&self) -> bool {
        self.system_still || self.shell.settings.reduced_motion
    }

    /// The face fetched from the site's `assets`, the painter's pipelines made, the backdrop drawn; the icons,
    /// the saves and the menu's still start coming.
    #[allow(clippy::too_many_arguments)]
    pub async fn new(
        gpu: &Gpu,
        link: &Link,
        url: &str,
        files: &Object,
        settings: client_base::settings::Settings,
        saves: Saves,
        wake: Rc<dyn Fn()>,
        keys: Vec<String>,
    ) -> Result<ShellUi, String> {
        let module = worker::get(files, "client.wasm").as_string();
        let assets = module
            .as_deref()
            .and_then(|m| m.rsplit_once('/'))
            .map_or("", |m| m.0)
            .to_string();
        let font_url = format!("{assets}/fonts/Inter.ttf");
        let font = client_web::fetch::fetch_bytes(&font_url)
            .await
            .map_err(|e| format!("the interface's font {font_url}: {e:?}"))?;
        let text = crate::browser_text::text(font).ok_or("the interface's font is not a font")?;
        let painter = Painter::new(gpu, false);
        link.to_shell(&ToShell::Aria(Array::of1(&Array::of3(
            &2.into(),
            &font_url.as_str().into(),
            &text.family().into(),
        ))));
        let mut ui = Ui::new(text);
        // (The top bar's storey arrows: today's turn a back arrow, which a drawing cannot.)
        for (name, d) in [
            ("hud.up", "M6 15l6-6 6 6"),
            ("hud.down", "M6 9l6 6 6-6"),
            ("setup.arrow", "M5 12h14M13 6l6 6-6 6"),
            ("setup.tick", "M5 12.5l4.5 4.5L19 7.5"),
        ] {
            let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
            drawing.stroke(d, [0.0, 0.0, 0.0, 1.0], 2.0);
            ui.drawings.name(name, drawing);
        }
        ui.set_scale(settings.ui_scale as f32);
        let mut shell = Shell::new(settings);
        shell.date = Some(locale_date);
        // (New game opens its five steps; `?newgame[=<seed>]` still plays what they open with at once.)
        shell.new_game = true;
        if over_bench(url) {
            // (The bench's game is started by the loop, as on any bench page: the screens only lie over it.)
            shell.screen = Screen::Game;
        }
        let stream = lot_view::stream();
        stream.on_change(wake.clone());
        let me = ShellUi {
            system_still: false,
            ui,
            painter,
            shell,
            done: Rc::default(),
            wake,
            saves,
            link: link.clone(),
            url: url.to_string(),
            files: files.clone(),
            playing: None,
            host: Host::default(),
            prepared: None,
            new_data: Rc::default(),
            setup: None,
            render_ratio: ((1, 1), 1.0),
            new_marks: Vec::new(),
            still_wanted: None,
            still_taking: false,
            prepare_failed: None,
            menu_since: f64::INFINITY,
            held: false,
            text_focused: false,
            saves_seen: None,
            stream,
            next_image: FIRST_IMAGE,
            picking: None,
            shown: false,
            autosaved_at: f64::NEG_INFINITY,
            autosave_at: f64::INFINITY,
            told_at: f64::NEG_INFINITY,
            since_shown: 0,
            shown_at: None,
            perf_at: 0.0,
            perf_seen: [0; 2],
            keys,
            hud: Hud::default(),
            hud_from: 0,
            hud_icons: false,
            pause_seen: false,
            toast_seen: 0,
            lot_sized: false,
            opened: false,
            backdrop_for: (0, 0),
            resized: ((0, 0), 0.0),
            assets,
            manifest: Rc::default(),
            icons_asked: ICONS.iter().map(|i| i.to_string()).collect(),
            creator_seen: 0,
            overlays_seen: (0, 0, 0),
            build: BuildUi::default(),
            planner: Planner::default(),
            planner_seen: (false, None),
            build_seen: (false, false, 0),
            build_mood: client_audio::soundtrack::Mood::Buy,
            menu_mood: client_audio::soundtrack::Mood::Menu,
            build_icons: false,
            build_images: (false, 0),
            faces_seen: (false, 0),
            #[cfg(feature = "bench")]
            reported: (String::new(), 0.0),
            report_asked: false,
            reporting: false,
            pose_due: None,
            restore_due: None,
            #[cfg(feature = "bench")]
            measure: param(url, "measure").is_some().then(Measure::default),
        };
        me.icons(ICONS.map(String::from).to_vec());
        me.still();
        // Every game's files streamed in the background from the menu, but not on a bench page.
        if client_logic::bench_flags::bench(url.split_once('?').map_or("", |(_, q)| q)).is_none() {
            let (stream, url, assets) = (me.stream.clone(), me.url.clone(), me.assets.clone());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(why) = stream_game_data(&stream, &url, &assets).await {
                    web_sys::console::warn_1(
                        &format!("[stream] the game's data not streamed: {why}").into(),
                    );
                }
            });
        }
        // `?debugReport=<name>` (the dev server): New game at the report's step, or the report's game.
        if let Some(name) = param(url, "debugReport")
            .map(|n| String::from(js_sys::decode_uri_component(n).unwrap_or_else(|_| n.into())))
        {
            let saves = me.saves.clone();
            me.errand(
                async move { Done::Reopened(crate::debug::report::reopen(&name, &saves).await) },
            );
        }
        Ok(me)
    }

    /// An input event. Whether the shell's screens took it (else it is the game's, if one is shown and nothing
    /// holds it).
    pub fn event(&mut self, event: &Input) -> bool {
        // (In Build mode the pointer's tag and the dock's folding follow the pointer.)
        if self.build_seen.0
            && matches!(
                event,
                Input::Pointer {
                    kind: PointerKind::Move,
                    ..
                }
            )
        {
            self.ui.invalidate();
        }
        if input(&mut self.ui, event) {
            // (The canvas left for the interface's mirror over it: the stage is told too, whatever it went
            // onto; a tag it went onto keeps its lot hovered, `Stage::tag_hover`.)
            if let (
                Input::Pointer {
                    kind: PointerKind::Leave,
                    ..
                },
                Some(ng),
            ) = (event, self.setup.as_mut())
            {
                ng.event(event);
            }
            return true;
        }
        if let Some(ng) = self.setup.as_mut()
            && ng.event(event)
        {
            return true;
        }
        let Input::Key {
            down: true,
            repeat: false,
            code,
            editable: false,
            ..
        } = event
        else {
            return self.shell.screen != Screen::Game || self.shell.holds_game();
        };
        match code.as_str() {
            "Escape"
                if !(self.shell.screen == Screen::Game
                    && self.shell.pause.is_none()
                    && self.shell.overlay.is_none())
                    && self.shell.escape() =>
            {
                self.ui.invalidate();
                true
            }
            // (In the game the session's keys have it.)
            "F8" if self.shell.screen != Screen::Game => {
                self.report_asked = true;
                (self.wake)();
                true
            }
            "F3" => {
                self.shell.settings.show_fps = !self.shell.settings.show_fps;
                self.shell.asks.push(Ask::Settings);
                self.ui.invalidate();
                true
            }
            _ => self.shell.screen != Screen::Game || self.shell.holds_game(),
        }
    }

    /// What happened on a mirror element.
    pub fn hear(&mut self, event: &Array) {
        if let Some(heard) = heard(event) {
            self.ui.heard(heard);
        }
    }

    /// A file the shell read for a pick (`ToClient::File`): an import's.
    pub fn file(&mut self, id: u32, name: &str, bytes: &js_sys::ArrayBuffer) {
        if self.picking != Some(id) {
            return;
        }
        self.picking = None;
        if name.is_empty() {
            self.shell.importing = false;
            self.ui.invalidate();
            return;
        }
        let text = String::from_utf8_lossy(&js_sys::Uint8Array::new(bytes).to_vec()).into_owned();
        let (saves, url, files) = (self.saves.clone(), self.url.clone(), self.files.clone());
        self.errand(async move {
            let Some(record) = saves.parse_file(&text) else {
                return Done::Imported(Err("That file isn't an Idyll Lives save.".into()));
            };
            let content = match lot_view::content(&url).await {
                Ok(c) => c,
                Err(e) => return Done::Imported(Err(format!("Importing failed: {e}"))),
            };
            match check_save(&files, &content, &record.data).await {
                Ok(Some(problem)) => {
                    Done::Imported(Err(import_problem_text(problem, Some(&record.meta.name))))
                }
                Ok(None) => Done::Imported(
                    saves
                        .write(&record)
                        .await
                        .map(|()| record.meta.name.clone()),
                ),
                Err(e) => Done::Imported(Err(format!("Importing failed: {e}"))),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A browser with no blueprints kept lists none (the planner view's child reads the prefs, not the date).
    #[test]
    fn no_kept_blueprints_list_none() {
        let prefs = client_game::persist::Prefs::new(client_web::storage::Local::new(vec![], None));
        assert!(planner_view::blueprints_of(&prefs).is_empty());
    }
}
