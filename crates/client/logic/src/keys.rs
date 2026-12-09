//! Key routing.

/// What `route_key` reads of a key press.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyPress {
    pub key: String,
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
}

/// What is open over the game when a key comes (`route_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyContext {
    /// The pause menu is open.
    pub paused: bool,
    /// A dialog is over the game (the planner, the job board, a settings or load window).
    pub dialog: bool,
    /// Focus is on the page or the canvas, not on a control: Tab is the game's then.
    pub on_scene: bool,
}

/// What the game does with a key press (`route_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRoute {
    Escape,
    Undo,
    Redo,
    Game,
    None,
}

/// What the game does with a key press: `Escape` (step back, or close the pause menu), `Undo` and
/// `Redo`, `Game` (its shortcuts), or `None` (the key is the browser's or the dialog's).
///
/// Behind a dialog or the pause menu the world's keys rest (Space would run time behind the
/// planner, Tab change who the job board's Join is for); only the debug keys (F3, F8) work there.
/// With Ctrl, Cmd or Alt held a key is the browser's (Cmd+V pastes, Ctrl+P prints), but for undo and
/// redo. Tab moves focus as usual unless it's on the page or the canvas.
pub fn route_key(e: &KeyPress, c: &KeyContext) -> KeyRoute {
    let k = e.key.as_str();
    if k == "Escape" {
        return if c.dialog {
            KeyRoute::None
        } else {
            KeyRoute::Escape
        };
    }
    if c.paused || c.dialog {
        return if k == "F3" || k == "F8" {
            KeyRoute::Game
        } else {
            KeyRoute::None
        };
    }
    let command = e.ctrl_key || e.meta_key;
    if command && !e.alt_key && (k == "z" || k == "Z") {
        return if e.shift_key {
            KeyRoute::Redo
        } else {
            KeyRoute::Undo
        };
    }
    if e.ctrl_key && !e.alt_key && !e.meta_key && (k == "y" || k == "Y") {
        return KeyRoute::Redo;
    }
    if command || e.alt_key {
        return KeyRoute::None;
    }
    if k == "Tab" && !c.on_scene {
        return KeyRoute::None;
    }
    KeyRoute::Game
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str) -> KeyPress {
        KeyPress {
            key: k.to_string(),
            ..Default::default()
        }
    }
    fn ctrl(k: &str) -> KeyPress {
        KeyPress {
            ctrl_key: true,
            ..key(k)
        }
    }
    fn meta(k: &str) -> KeyPress {
        KeyPress {
            meta_key: true,
            ..key(k)
        }
    }
    fn shift(k: &str) -> KeyPress {
        KeyPress {
            shift_key: true,
            ..key(k)
        }
    }
    const SCENE: KeyContext = KeyContext {
        paused: false,
        dialog: false,
        on_scene: true,
    };

    #[test]
    fn on_the_scene_the_game_takes_its_keys() {
        for k in [
            " ", "1", "b", "v", "c", "o", "p", "f", "Tab", "Delete", "PageUp",
        ] {
            assert_eq!(route_key(&key(k), &SCENE), KeyRoute::Game);
        }
        assert_eq!(route_key(&shift("R"), &SCENE), KeyRoute::Game);
        assert_eq!(route_key(&key("Escape"), &SCENE), KeyRoute::Escape);
    }

    #[test]
    fn behind_a_dialog_the_world_rests() {
        let dialog = KeyContext {
            dialog: true,
            ..SCENE
        };
        for k in [" ", "3", "Tab", "b", "v", "c", "o", "Backspace"] {
            assert_eq!(route_key(&key(k), &dialog), KeyRoute::None);
        }
        assert_eq!(route_key(&key("Escape"), &dialog), KeyRoute::None);
        assert_eq!(route_key(&ctrl("z"), &dialog), KeyRoute::None);
        assert_eq!(route_key(&key("F8"), &dialog), KeyRoute::Game);
    }

    #[test]
    fn under_the_pause_menu_only_escape_and_the_debug_keys() {
        let paused = KeyContext {
            paused: true,
            ..SCENE
        };
        assert_eq!(route_key(&key("Escape"), &paused), KeyRoute::Escape);
        for k in [" ", "1", "b", "Tab"] {
            assert_eq!(route_key(&key(k), &paused), KeyRoute::None);
        }
        assert_eq!(route_key(&key("F3"), &paused), KeyRoute::Game);
    }

    #[test]
    fn with_ctrl_meta_or_alt_a_key_is_the_browsers_but_for_undo_and_redo() {
        assert_eq!(route_key(&meta("v"), &SCENE), KeyRoute::None);
        assert_eq!(route_key(&ctrl("p"), &SCENE), KeyRoute::None);
        assert_eq!(route_key(&ctrl("f"), &SCENE), KeyRoute::None);
        assert_eq!(route_key(&ctrl("c"), &SCENE), KeyRoute::None);
        assert_eq!(route_key(&meta("Backspace"), &SCENE), KeyRoute::None);
        let alt_b = KeyPress {
            alt_key: true,
            ..key("b")
        };
        assert_eq!(route_key(&alt_b, &SCENE), KeyRoute::None);
        assert_eq!(route_key(&ctrl("z"), &SCENE), KeyRoute::Undo);
        assert_eq!(route_key(&meta("z"), &SCENE), KeyRoute::Undo);
        let redo = KeyPress {
            shift_key: true,
            ..meta("Z")
        };
        assert_eq!(route_key(&redo, &SCENE), KeyRoute::Redo);
        assert_eq!(route_key(&ctrl("y"), &SCENE), KeyRoute::Redo);
        assert_eq!(route_key(&meta("y"), &SCENE), KeyRoute::None);
    }

    #[test]
    fn tab_picks_the_next_resident_only_from_the_page_or_the_canvas() {
        assert_eq!(route_key(&key("Tab"), &SCENE), KeyRoute::Game);
        assert_eq!(route_key(&shift("Tab"), &SCENE), KeyRoute::Game);
        let off = KeyContext {
            on_scene: false,
            ..SCENE
        };
        assert_eq!(route_key(&key("Tab"), &off), KeyRoute::None);
        assert_eq!(route_key(&key("m"), &off), KeyRoute::Game);
    }
}
