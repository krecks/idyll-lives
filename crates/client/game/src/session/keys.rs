//! The keyboard in a game: the shortcuts and Escape's ladder. Which keys are the game's at
//! all is `client_logic::keys::route_key`.

use super::Session;
use crate::state::{BuildTab, BuildTool, GameControls, GameMode, next_wall_mode};
use client_base::settings::DirectControl;
use client_logic::keys::{KeyContext, KeyPress, KeyRoute, route_key};

/// Keys that act again while held (R turns, PageUp/PageDown change storey, Ctrl+Z/Y undo and redo); the rest act
/// once per press.
const REPEATING: [&str; 8] = ["r", "R", "PageUp", "PageDown", "z", "Z", "y", "Y"];
/// Walk mode's own keys (and F, which uses or talks).
const WALK_KEYS: [&str; 7] = ["w", "a", "s", "d", "q", "e", "f"];

/// A key going down.
#[derive(Debug, Clone, Default)]
pub struct Key {
    pub press: KeyPress,
    pub repeat: bool,
    /// The key is being typed into a text field.
    pub editable: bool,
    /// Focus is on the page or the canvas, not on a control.
    pub on_scene: bool,
    /// Focus is on a button reached with the keyboard (not the one last clicked): Space presses it.
    pub on_button: bool,
}

impl Key {
    /// A key pressed with the focus on the picture.
    pub fn plain(key: &str) -> Key {
        Key {
            press: KeyPress {
                key: key.to_string(),
                ..Default::default()
            },
            on_scene: true,
            ..Default::default()
        }
    }
}

impl Session {
    /// A key went down. Whether the game took it.
    pub fn key(&mut self, e: &Key) -> bool {
        let key = e.press.key.as_str();
        if e.editable {
            return false;
        }
        // Behind the crash screen only a debug report (F8) is taken.
        if self.app.crash.is_some() && key != "F8" {
            return false;
        }
        // A held key repeats only what's worth repeating (turning, storeys, undo and redo); toggles happen once.
        if e.repeat && !REPEATING.contains(&key) {
            return matches!(key, " " | "Tab" | "F3" | "F8");
        }
        // Escape closes the pause menu first, whatever is behind it; a window over the menu (its settings) closes
        // itself. Past here Escape has no pause menu to mind.
        if key == "Escape" && self.game.live.pause_menu {
            if !self.app.overlay {
                self.game.live.pause_menu = false;
            }
            return true;
        }
        // The colour studio: its keys are its own (Escape closes it, as Cancel).
        if self.game.build.customising.is_some() {
            if key == "Escape" {
                self.game.build.customising = None;
            }
            return key == "Escape";
        }
        // Creation: its keys are its own (Escape goes back to Live).
        if self.game.live.mode == GameMode::Create {
            if key == "Escape" {
                self.set_mode(GameMode::Live);
            }
            return key == "Escape";
        }
        // Walk mode: its keys are its own (`walk.rs`), and Escape leaves it once no menu or chat is open.
        // (W walls, E eyedropper and F follow otherwise.)
        let live = &self.game.live;
        if self.game.people.walking.is_some() && live.mode == GameMode::Live {
            let p = &e.press;
            if WALK_KEYS.contains(&key.to_lowercase().as_str())
                && !p.ctrl_key
                && !p.meta_key
                && !p.alt_key
            {
                return false;
            }
            if key == "Escape"
                && live.menu.is_none()
                && live.social_menu.is_none()
                && self.game.people.talk_with.is_none()
                && !live.town_open
            {
                self.exit_walk();
                return true;
            }
        }
        let route = route_key(
            &e.press,
            &KeyContext {
                paused: live.pause_menu,
                dialog: (live.planner_open && live.mode == GameMode::Live)
                    || live.job_board_open
                    || self.app.overlay,
                on_scene: e.on_scene,
            },
        );
        match route {
            KeyRoute::None => return false,
            KeyRoute::Escape => self.escape(),
            KeyRoute::Undo => self.undo(),
            KeyRoute::Redo => self.redo(),
            KeyRoute::Game => return self.shortcut(e),
        }
        true
    }

    /// Escape steps back: one thing a press.
    fn escape(&mut self) {
        if self.game.live.town_open {
            self.game.live.town_open = false;
            return;
        }
        if self.game.build.eyedropper {
            return self.toggle_eyedropper();
        }
        // Step back: drop what's in hand (a land stroke under way), then leave Build mode.
        if self.land_tab() && self.land.cancel(&mut self.game, &mut self.effects) {
            return;
        }
        if self.build.cancel(&mut self.game, &mut self.effects) {
            return;
        }
        if self.game.live.mode != GameMode::Live {
            return self.set_mode(GameMode::Live);
        }
        if self.game.live.menu.is_some() || self.game.live.social_menu.is_some() {
            return self.close_menu();
        }
        if self.game.people.talk_with.is_some() {
            return self.open_talk(None);
        }
        if self.game.live.journal_open {
            self.game.live.journal_open = false;
            return;
        }
        if self.game.people.follow.is_some() {
            return self.follow(None);
        }
        if self.game.people.inspected.is_some()
            && self.settings.direct_control != DirectControl::Always
        {
            return self.inspect(None);
        }
        self.open_pause_menu();
    }

    fn shortcut(&mut self, e: &Key) -> bool {
        let mode = self.game.live.mode;
        let live = mode == GameMode::Live;
        match e.press.key.as_str() {
            " " => {
                // A button reached with the keyboard (a menu's arrow keys) is pressed with Space.
                if e.on_button {
                    return false;
                }
                self.toggle_pause();
            }
            k @ ("0" | "1" | "2" | "3" | "4") => self.set_speed(f64::from(k.as_bytes()[0] - b'0')),
            k @ ("PageUp" | "PageDown") => {
                let step = if k == "PageUp" { 1.0 } else { -1.0 };
                self.set_storey(self.game.place.storey + step);
            }
            "f" | "F" => {
                if live {
                    let people = &self.game.people;
                    let who = match people.follow {
                        None => Some(people.inspected.unwrap_or(people.selected)),
                        Some(_) => None,
                    };
                    self.follow(who);
                }
            }
            "h" | "H" => {
                if live {
                    self.frame_house();
                }
            }
            "j" | "J" => {
                if live {
                    self.toggle_journal();
                }
            }
            // Construct: Build mode's walls, rooms and paint (again: back to Live).
            "c" | "C" => {
                if mode == GameMode::Build && self.game.build.build_tab == BuildTab::Build {
                    self.set_mode(GameMode::Live);
                } else {
                    self.set_build_tab(BuildTab::Build);
                }
            }
            // The ground: Build mode's Land tab (again: back to Live).
            "g" | "G" => {
                if self.land_tab() {
                    self.set_mode(GameMode::Live);
                } else {
                    self.set_build_tab(BuildTab::Land);
                }
            }
            // Our home: Build mode's Home tab (again: back to Live).
            "o" | "O" => {
                if mode == GameMode::Build && self.game.build.build_tab == BuildTab::Home {
                    self.set_mode(GameMode::Live);
                } else {
                    self.set_build_tab(BuildTab::Home);
                }
            }
            "p" | "P" => {
                if live {
                    if self.game.live.planner_open {
                        self.game.live.planner_open = false;
                    } else {
                        self.open_planner(None);
                    }
                }
            }
            "m" | "M" => {
                if live {
                    let open = !self.game.live.town_open;
                    self.game.live.town_open = open;
                    if open {
                        self.game.live.journal_open = false;
                    }
                }
            }
            "w" | "W" => self.set_wall_mode(next_wall_mode(self.game.place.wall_mode)),
            "F8" => self.debug_report(""),
            "F3" => self.game.debug.perf_open = !self.game.debug.perf_open,
            "r" | "R" => self.rotate_placing(e.press.shift_key),
            "e" | "E" => self.toggle_eyedropper(),
            "Delete" | "Backspace" => {
                if self.tool(BuildTool::Garage) {
                    self.sell_garage();
                } else if self.tool(BuildTool::Porch) {
                    self.remove_porch_here();
                } else if self.game.furnishing() || self.tool(BuildTool::Stairs) {
                    let build = &self.game.build;
                    let held = build.placing.as_ref().and_then(|p| p.object_id);
                    if let Some(target) = held.or(build.buy_selection) {
                        self.sell(target);
                    }
                }
            }
            // B toggles Build mode (V: straight to its catalog), L back to Live. Land is a mode of its own
            // (G), so B from there, or into a Build left on Land, opens the tab Land was opened from.
            "b" | "B" => {
                if mode == GameMode::Build && !self.land_tab() {
                    self.set_mode(GameMode::Live);
                } else {
                    self.open_build();
                }
            }
            "v" | "V" => {
                self.game.live.buy_filter = None;
                if self.game.furnishing() {
                    self.set_mode(GameMode::Live);
                } else {
                    self.set_build_tab(BuildTab::Furnish);
                }
            }
            "l" | "L" => self.set_mode(GameMode::Live),
            "Tab" => {
                // On the page or the canvas: the next resident of the household (Shift: the one before).
                let ids = self.game.people.player_sims();
                if !ids.is_empty() {
                    let people = &self.game.people;
                    let looked = people.inspected.unwrap_or(people.selected);
                    let step = if e.press.shift_key { ids.len() - 1 } else { 1 };
                    let next = match ids.iter().position(|id| *id == looked) {
                        Some(at) => ids[(at + step) % ids.len()],
                        None => ids[0],
                    };
                    self.select_sim(next);
                    self.inspect(Some(next));
                }
            }
            _ => return false,
        }
        true
    }
}
