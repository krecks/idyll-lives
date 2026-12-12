//! The shell's screens without a browser: what each shows in the mirror, and what a press on it asks for.

use super::*;
use crate::a11y::{Kind, Node};
use crate::kit::{Canvas, Pointer, Ui};
use crate::text::tests::text;
use client_base::protocol_ui::Lifespan;
use client_base::settings::DEFAULT_SETTINGS;

const CANVAS: Canvas = Canvas {
    width: 1280.0,
    height: 800.0,
    ratio: 1.0,
};

fn clock() -> f64 {
    0.0
}

fn save(id: &str, at: f64) -> SaveMeta {
    SaveMeta {
        id: id.into(),
        name: format!("Novak · {id}"),
        household: "Novak".into(),
        members: vec!["Ana".into(), "Petr".into()],
        day: 4.0,
        minute: 9.0 * 60.0 + 55.0,
        saved_at: at,
        thumbnail: None,
        autosave: false,
        game: Some("g1".into()),
        too_new_for: None,
        failed_in: None,
    }
}

struct Page {
    ui: Ui,
    shell: Shell,
    now: f64,
}

impl Page {
    fn new(shell: Shell) -> Page {
        let mut page = Page {
            ui: Ui::new(text()),
            shell,
            now: 0.0,
        };
        page.frame();
        page.frame();
        page
    }

    /// A frame 500 ms on (past the mirror's tick and the entrances).
    fn frame(&mut self) {
        self.now += 500.0;
        let shell = &mut self.shell;
        self.ui.invalidate();
        self.ui
            .frame(self.now, CANVAS, clock, &mut |b| screen(b, shell));
    }

    fn nodes(&self) -> Vec<Node> {
        self.ui.tree.nodes(self.ui.scale())
    }

    fn find(&self, role: &str, name: &str) -> Option<Node> {
        self.nodes().into_iter().find(|n| {
            let attr = |a: &str| {
                n.attrs
                    .iter()
                    .find(|(k, _)| *k == a)
                    .map(|(_, v)| v.as_str())
            };
            let is = attr("role").unwrap_or(match n.kind {
                Kind::Button => "button",
                Kind::Text { .. } => "textbox",
                Kind::Range { .. } => "slider",
                Kind::Select => "combobox",
                Kind::Box | Kind::Path => "",
            });
            is == role && attr("aria-label").unwrap_or(&n.name) == name
        })
    }

    fn has_class(&self, class: &str) -> bool {
        self.nodes().iter().any(|n| {
            n.attrs
                .iter()
                .any(|(k, v)| *k == "class" && v.split(' ').any(|c| c == class))
        })
    }

    fn click(&mut self, role: &str, name: &str) {
        let node = self
            .find(role, name)
            .unwrap_or_else(|| panic!("no {role} named {name}"));
        let [x, y, w, h] = node.rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        self.ui.pointer(Pointer::Move, x, y, -1);
        assert!(
            self.ui.pointer(Pointer::Down, x, y, 0),
            "{name} takes the press"
        );
        self.ui.pointer(Pointer::Up, x, y, 0);
        self.frame();
        self.frame();
    }

    fn asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.shell.asks)
    }
}

fn menu_with_saves() -> Page {
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.wall = 10_000_000.0;
    shell.set_saves(
        vec![save("b", 10_000_000.0 - 120_000.0), save("a", 1.0)],
        |s| s.id != "x",
    );
    Page::new(shell)
}

#[test]
fn the_menu_offers_continue_with_the_newest_playable_save() {
    let mut page = menu_with_saves();
    assert!(page.has_class("menu"));
    let cont = page.find("button", "Continue").expect("Continue");
    assert!(
        cont.attrs
            .iter()
            .any(|(k, v)| *k == "class" && v == "continue")
    );
    // New game is shown, not to be picked.
    let new = page.find("button", "New game").expect("New game");
    assert!(new.attrs.iter().any(|(k, _)| *k == "disabled"));
    page.click("button", "Continue");
    assert_eq!(page.asks(), vec![Ask::Open("b".into())]);
    // No playable save: no Continue.
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.set_saves(vec![save("x", 1.0)], |s| s.id != "x");
    let page = Page::new(shell);
    assert!(page.find("button", "Continue").is_none());
    assert!(page.find("button", "Load game").is_some());
    // Where the app lets it be picked (`?newgame`), New game asks for one.
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.new_game = true;
    let mut page = Page::new(shell);
    let new = page.find("button", "New game").expect("New game");
    assert!(!new.attrs.iter().any(|(k, _)| *k == "disabled"));
    page.click("button", "New game");
    assert_eq!(page.asks(), vec![Ask::NewGame]);
}

#[test]
fn load_game_loads_exports_and_deletes_after_asking() {
    let mut page = menu_with_saves();
    page.click("button", "Load game");
    assert_eq!(page.shell.overlay, Some(Overlay::Load));
    assert!(page.find("dialog", "Load game").is_some());
    page.click("button", "Delete Novak · a");
    assert_eq!(page.shell.confirm_delete.as_deref(), Some("a"));
    assert!(page.asks().is_empty());
    page.click("button", "Delete");
    assert_eq!(page.asks(), vec![Ask::Delete("a".into())]);
    page.click("button", "Import a save…");
    assert_eq!(page.asks(), vec![Ask::Import]);
    let export = page
        .nodes()
        .into_iter()
        .filter(|n| n.name == "Export")
        .count();
    assert_eq!(export, 2, "an Export a save");
}

#[test]
fn the_pause_menu_saves_and_quits() {
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.screen = Screen::Game;
    shell.game = Game {
        household: "Novak".into(),
        day: 4.0,
        minute: 600.0,
        ..Game::default()
    };
    let mut page = Page::new(shell);
    assert!(!page.has_class("pause"));
    assert!(page.shell.escape());
    page.frame();
    page.frame();
    assert!(page.has_class("pause"));
    assert!(page.shell.holds_game());
    page.click("button", "Save game");
    assert_eq!(page.shell.save_name, "Novak · Day 4");
    assert!(page.find("textbox", "Save name").is_some());
    page.click("button", "Save");
    assert_eq!(
        page.asks(),
        vec![Ask::Save {
            name: "Novak · Day 4".into(),
            quit: false
        }]
    );
    page.shell.busy = false;
    page.shell.pause = Some(Pause::Main);
    page.frame();
    page.click("button", "Quit to main menu");
    page.click("button", "Quit without saving");
    assert_eq!(page.asks(), vec![Ask::Quit]);
    page.click("button", "Save and quit");
    assert_eq!(
        page.asks(),
        vec![Ask::Save {
            name: "Novak · Day 4".into(),
            quit: true
        }]
    );
    // Escape steps back, then closes.
    page.shell.busy = false;
    assert!(page.shell.escape());
    assert_eq!(page.shell.pause, Some(Pause::Main));
    assert!(page.shell.escape());
    assert_eq!(page.shell.pause, None);
}

#[test]
fn settings_change_through_their_controls_and_reset_by_page() {
    let mut page = menu_with_saves();
    page.click("button", "Settings");
    page.click("radio", "High");
    assert_eq!(
        page.shell.settings.graphics,
        client_base::quality::GraphicsPreset::High
    );
    assert!(page.asks().contains(&Ask::Settings));
    page.click("tab", "Interface");
    page.click("switch", "24-hour clock");
    assert_eq!(page.shell.settings.clock24h, !DEFAULT_SETTINGS.clock24h);
    // Reset puts back this page's alone.
    page.click("button", "Reset this page");
    page.click("button", "Reset");
    assert_eq!(page.shell.settings.clock24h, DEFAULT_SETTINGS.clock24h);
    assert_eq!(
        page.shell.settings.graphics,
        client_base::quality::GraphicsPreset::High
    );
}

#[test]
fn reset_puts_back_only_the_keys_given() {
    let mut s = DEFAULT_SETTINGS;
    s.master_volume = 0.2;
    s.sound = false;
    s.ui_scale = 1.25;
    let r = settings::reset(&s, &["masterVolume", "sound"]);
    assert_eq!(r.master_volume, DEFAULT_SETTINGS.master_volume);
    assert_eq!(r.sound, DEFAULT_SETTINGS.sound);
    assert_eq!(r.ui_scale, 1.25);
}

#[test]
fn the_loading_screen_says_its_step_and_a_failure_gives_the_way_back() {
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.start_loading(0.0);
    shell.progress = 0.5;
    shell.progress_label = "Building the world".into();
    let mut page = Page::new(shell);
    let bar = page.find("progressbar", "").expect("the bar");
    assert!(bar.attrs.contains(&("aria-valuenow", "50".into())));
    assert!(
        bar.attrs
            .contains(&("aria-valuetext", "Building the world".into()))
    );
    assert!(page.find("button", "Back to menu").is_none());
    page.shell.failed = Some(("Couldn't open this save".into(), "It is broken.".into()));
    page.frame();
    page.frame();
    page.click("button", "Back to menu");
    assert_eq!(page.asks(), vec![Ask::Back]);
}

#[test]
fn toasts_go_when_their_time_is_up() {
    let mut page = menu_with_saves();
    page.shell.toast("Game saved", page.now, 1000.0);
    page.frame();
    assert!(page.find("status", "Game saved").is_some());
    page.frame();
    page.frame();
    assert!(page.shell.toasts.is_empty());
}

#[test]
fn the_backdrop_is_a_golden_hour_landscape() {
    let layers = backdrop_images(1600, 900);
    assert_eq!(
        layers.iter().map(|l| l.0).collect::<Vec<_>>(),
        BACKDROP.to_vec()
    );
    let pixel = |layer: usize, x: u32, y: u32| {
        let (_, w, _, px) = &layers[layer];
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    for (_, w, h, px) in &layers {
        assert_eq!(px.len(), (w * h * 4) as usize);
    }
    // The sky blue at the top, opaque; the near hill's dark green at the bottom of the land, opaque, and nothing
    // above the far hill; the veil clear in the middle, darker at the corners.
    let (_, _, sh, _) = layers[0];
    let top = pixel(0, 2, 1);
    assert!(top[2] > top[0] && top[3] == 255, "{top:?}");
    assert_eq!(pixel(0, 160, sh - 1)[3], 255);
    let (_, lw, lh, _) = layers[1];
    assert_eq!(lw, 1600);
    assert_eq!(lh, 558);
    let near = pixel(1, 400, lh - 2);
    assert!(
        near[1] > near[2] && near[1] < 90 && near[3] == 255,
        "{near:?}"
    );
    assert_eq!(pixel(1, 800, 2)[3], 0);
    assert!(pixel(2, 2, 1)[3] > pixel(2, 190, sh / 2)[3]);
}

/// The settings icon's gear repeats its arcs without the letter: every tooth is drawn (the rasteriser stopped at
/// the first such arc, leaving the hub and one tooth).
#[test]
fn the_settings_icon_has_all_its_teeth() {
    let svg = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/assets/icons/settings.svg"
    ))
    .expect("the icon");
    let mask = crate::kit::path::Drawing::svg(&svg)
        .expect("a drawing")
        .mask(48, 48);
    let at = |x: usize, y: usize| mask[y * 48 + x] > 100;
    // The left and right teeth, the top and bottom ones.
    assert!(at(1, 24) && at(46, 24) && at(24, 1) && at(24, 46));
    assert!(mask.iter().filter(|c| **c > 100).count() > 600);
}

/// Settings > Voices: the voice model's state, and "Hear a sample" and "Speed test" asked of
/// the app, kept whole beside a speed test's long line.
#[test]
fn the_voices_page_shows_the_model_and_asks_for_a_sample_and_a_speed_test() {
    let mut page = menu_with_saves();
    page.shell.settings.voices = true;
    page.click("button", "Settings");
    page.click("tab", "Voices");
    assert!(page.find("status", "Not loaded").is_some());
    page.click("button", "Hear a sample");
    page.click("button", "Speed test");
    let asks = page.asks();
    assert!(
        asks.contains(&Ask::VoiceSample) && asks.contains(&Ask::VoiceSpeedTest),
        "{asks:?}"
    );
    page.shell.voice = VoiceTry {
        state: VoiceState::Ready,
        bench: Some(VoiceBench {
            on_cpu: false,
            line_ms: 101.0,
            rtf: 0.037,
            worst_frame_ms: 16.7,
        }),
        ..VoiceTry::default()
    };
    page.frame();
    // (Busy a while, then not: each keeps its words.)
    for busy in [true, false] {
        (page.shell.voice.sampling, page.shell.voice.testing) = (busy, busy);
        page.frame();
        page.frame();
    }
    for name in ["Hear a sample", "Speed test"] {
        let b = page
            .find("button", name)
            .unwrap_or_else(|| panic!("{name}"));
        assert!(b.rect[2] > 80.0, "{name} whole: {:?}", b.rect);
    }
    assert!(page.find("status", "Ready").is_some());
    assert_eq!(
        settings::bench_text(&page.shell.voice),
        "On the graphics card: 0.1 s per line, 27.0× real time, smooth"
    );
}

#[test]
fn the_language_model_rows_show_the_model_and_ask_for_a_test_a_stop_and_a_sample() {
    let mut page = menu_with_saves();
    page.shell.settings.voices = true;
    page.shell.settings.voice_writer = client_base::settings::VoiceWriter::Llm;
    page.shell.llm = LlmTry {
        label: "LFM2.5 350M",
        download_mb: 196.6,
        report: "Not tested here yet: it tests itself when chosen.".into(),
        ..LlmTry::default()
    };
    page.click("button", "Settings");
    page.click("tab", "Voices");
    assert!(page.find("status", "Not loaded").is_some());
    assert_eq!(
        settings::llm_text(&page.shell.llm),
        "LFM2.5 350M, on this computer's graphics card: about 197 MB, downloaded once."
    );
    // (The model's rows are under the fold: the page scrolls down to them.)
    page.ui.wheel(700.0, 400.0, 900.0, 0);
    page.frame();
    page.frame();
    page.click("button", "Test");
    page.click("button", "Write a sample line");
    let asks = page.asks();
    assert!(
        asks.contains(&Ask::LlmTest) && asks.contains(&Ask::LlmSample),
        "{asks:?}"
    );
    // Testing: its step and a Stop, the sample held; then tested.
    page.shell.llm.testing = true;
    page.shell.llm.step = "Measuring frames".into();
    page.frame();
    page.frame();
    assert!(page.find("button", "Test").is_none());
    page.click("button", "Stop");
    assert_eq!(page.asks(), [Ask::LlmStop]);
    page.shell.llm = LlmTry {
        state: VoiceState::Ready,
        tested: true,
        writing: true,
        ..page.shell.llm.clone()
    };
    page.shell.llm.testing = false;
    page.frame();
    page.frame();
    assert!(page.find("button", "Test again").is_some() && page.find("status", "Ready").is_some());
    assert!(page.find("button", "Writing…").is_some());
    page.shell.llm.state = VoiceState::Error;
    page.shell.llm.error = "no pack".into();
    assert_eq!(
        settings::llm_text(&page.shell.llm),
        "Couldn't load it: no pack"
    );
}

#[test]
fn settings_in_a_game_set_its_lifespan_and_moving_and_play_or_copy_a_pasted_state() {
    // (On the menu: no game to set, nothing to copy.)
    let mut page = menu_with_saves();
    page.click("button", "Settings");
    page.click("tab", "Gameplay");
    assert!(page.find("radio", "Short").is_none());
    page.click("tab", "Interface");
    assert!(page.find("button", "Copy current state").is_none());
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.screen = Screen::Game;
    shell.overlay = Some(Overlay::Settings);
    shell.page = 1;
    let mut page = Page::new(shell);
    page.click("radio", "Short");
    page.click("switch", "Moving");
    assert_eq!(
        page.asks(),
        [Ask::Lifespan(Lifespan::Short), Ask::PlayerMoves(true)]
    );
    page.click("tab", "Interface");
    assert!(
        page.find("button", "Load state")
            .is_some_and(|n| n.attrs.iter().any(|(k, _)| *k == "disabled"))
    );
    page.shell.pasted = " {\"tick\":1} ".into();
    page.shell.state_error = "That isn't a game state (it isn't JSON).".into();
    page.frame();
    page.frame();
    page.click("button", "Load state");
    page.click("button", "Copy current state");
    assert_eq!(
        page.asks(),
        [Ask::LoadState("{\"tick\":1}".into()), Ask::CopyState]
    );
    assert!(page.shell.state_error.is_empty());
}

#[test]
fn the_stream_pill_draws_how_much_is_in_as_a_bar_under_it() {
    let mut page = menu_with_saves();
    page.shell.stream = Stream {
        done: 1,
        total: 4,
        active: true,
        label: "Getting the game ready…".into(),
        hide_at: None,
    };
    page.frame();
    page.frame();
    let pill = page
        .find("status", "Getting the game ready… 25%")
        .expect("the pill")
        .rect;
    // (The dot shares the bar's blue; the bar is the 1 px high one.)
    let lines: Vec<[f32; 4]> = page
        .ui
        .tree
        .placed()
        .filter(|(p, e)| {
            p.rect[3] == 1.0
                && e.look.shows()
                && p.rect[1] > pill[1]
                && p.rect[1] < pill[1] + pill[3]
        })
        .map(|(p, _)| p.rect)
        .collect();
    let [track, fill] = lines[..] else {
        panic!("a track and its fill: {lines:?}")
    };
    assert_eq!(
        [track[0], track[2]],
        [pill[0] + 12.0, pill[2] - 24.0],
        "{pill:?} {track:?}"
    );
    assert_eq!(track[1], pill[1] + pill[3] - 4.0);
    assert_eq!([fill[0], fill[1]], [track[0], track[1]]);
    // (Layout rounds to whole pixels.)
    assert!(
        (fill[2] - track[2] * 0.25).abs() <= 1.0,
        "{fill:?} of {track:?}"
    );
}

#[test]
fn pause_menu_opens_controls_and_perf_overlay_sits_top_right() {
    let mut shell = Shell::new(DEFAULT_SETTINGS);
    shell.screen = Screen::Game;
    shell.pause = Some(Pause::Main);
    shell.settings.show_fps = true;
    shell.perf = vec![("Frame".into(), "60 fps".into())];
    let mut page = Page::new(shell);
    // (The panel: glass, 300 wide; the pause menu's backdrop and card are glass too.)
    let perf = page
        .ui
        .tree
        .placed()
        .find(|(p, e)| e.look.paint == crate::layout::Paint::Glass && p.rect[2] == 300.0)
        .map(|(p, _)| p.rect);
    assert!(
        perf.is_some_and(|r| r[0] > CANVAS.width / 2.0),
        "in-game perf sits on the right: {perf:?}"
    );
    page.click("button", "Save debug report");
    assert_eq!(page.asks(), [Ask::Report]);
    page.click("button", "Controls");
    assert_eq!(page.shell.overlay, Some(Overlay::Controls));
    assert!(page.find("dialog", "Controls & shortcuts").is_some());
}
