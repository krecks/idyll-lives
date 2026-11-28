//! What the shell decides at once, inside its DOM handlers (RUST-PLAN.md 1.2a): the client's answer would come
//! after the handler returned, so the client pushes the rules beforehand (`ToShell::Rules`) and these apply them.
//! No browser API here; `events.rs` asks.

use client_web::events::{ALT, CTRL, META};

/// A key whose default the game takes: `KeyboardEvent.key`, alone or with Ctrl (Cmd on a Mac).
#[derive(Debug, PartialEq)]
struct Chord {
    key: String,
    ctrl: bool,
}

/// The pushed rules. Before the client's first push: no key is the game's.
#[derive(Debug, Default)]
pub struct Rules {
    keys: Vec<Chord>,
    text_focused: bool,
}

impl Rules {
    /// The client's push: `keys` as `KeyboardEvent.key` values (`" "`, `Tab`, `F3`, `PageUp`), with `Ctrl+` before
    /// one that needs Ctrl or Cmd (`Ctrl+z`); `text_focused`: a text field of the interface has the focus.
    pub fn set(&mut self, keys: &[String], text_focused: bool) {
        self.keys = keys
            .iter()
            .map(|k| match k.strip_prefix("Ctrl+") {
                Some(key) if !key.is_empty() => Chord {
                    key: key.to_ascii_lowercase(),
                    ctrl: true,
                },
                _ => Chord {
                    key: k.to_ascii_lowercase(),
                    ctrl: false,
                },
            })
            .collect();
        self.text_focused = text_focused;
    }

    /// Whether a key event's default is prevented: for a game key (Space would scroll, Tab move the focus, F3
    /// open the browser's search), never while text is being typed (`editable`: the event's target is a text field).
    /// A plain game key with Ctrl, Cmd or Alt held is the browser's (Cmd+Space, Alt+Tab).
    pub fn prevent_key(&self, key: &str, mods: u8, editable: bool) -> bool {
        if editable || self.text_focused {
            return false;
        }
        let key = key.to_ascii_lowercase();
        let ctrl = mods & (CTRL | META) != 0;
        self.keys
            .iter()
            .any(|c| c.key == key && c.ctrl == ctrl && mods & ALT == 0)
    }
}

/// Whether a wheel event's default is prevented: over the canvas (the game zooms to the cursor), and anywhere
/// with Ctrl (the browser would zoom the page; a trackpad pinch arrives so).
pub fn prevent_wheel(ctrl: bool, over_canvas: bool) -> bool {
    ctrl || over_canvas
}

/// Whether the browser's own menu is kept off: everywhere but on text fields (paste, spelling).
pub fn prevent_context_menu(editable: bool) -> bool {
    !editable
}

/// Whether a press on the canvas loses its default: the middle button (it would start the browser's autoscroll).
pub fn prevent_pointer_down(button: i16) -> bool {
    button == 1
}

/// Whether an `<input>` of this `type` is edited as text (the browser's menu offers paste and spelling there).
pub fn text_input(kind: &str) -> bool {
    matches!(
        kind,
        "text" | "search" | "email" | "url" | "tel" | "password" | "number"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_web::events::SHIFT;

    fn rules(text_focused: bool) -> Rules {
        let mut rules = Rules::default();
        let keys = [" ", "Tab", "F3", "F8", "PageUp", "Ctrl+z", "Ctrl+y"];
        rules.set(&keys.map(String::from), text_focused);
        rules
    }

    #[test]
    fn game_keys_lose_their_default() {
        let r = rules(false);
        for key in [" ", "Tab", "F3", "F8", "PageUp"] {
            assert!(r.prevent_key(key, 0, false), "{key}");
        }
        assert!(r.prevent_key("Tab", SHIFT, false));
        assert!(r.prevent_key("z", CTRL, false));
        // (Redo: Shift makes the key a capital; Cmd is a Mac's Ctrl.)
        assert!(r.prevent_key("Z", META | SHIFT, false));
        assert!(r.prevent_key("y", CTRL, false));
    }

    #[test]
    fn other_keys_stay_the_browsers() {
        let r = rules(false);
        assert!(!r.prevent_key("a", 0, false));
        assert!(!r.prevent_key("z", 0, false));
        assert!(!r.prevent_key("F5", 0, false));
        assert!(!r.prevent_key("r", CTRL, false));
        // (Cmd+Space, Alt+Tab, Ctrl+Alt+Z.)
        assert!(!r.prevent_key(" ", META, false));
        assert!(!r.prevent_key("Tab", ALT, false));
        assert!(!r.prevent_key("z", CTRL | ALT, false));
        assert!(!Rules::default().prevent_key(" ", 0, false));
    }

    #[test]
    fn no_key_is_taken_while_text_is_typed() {
        assert!(!rules(false).prevent_key(" ", 0, true));
        assert!(!rules(true).prevent_key(" ", 0, false));
        assert!(!rules(true).prevent_key("z", CTRL, false));
    }

    #[test]
    fn a_plus_key_can_be_a_chord() {
        let mut r = Rules::default();
        r.set(&["Ctrl++".to_string(), "Ctrl+".to_string()], false);
        assert!(r.prevent_key("+", CTRL, false));
        assert!(!r.prevent_key("+", 0, false));
    }

    #[test]
    fn wheel_menu_and_press() {
        assert!(prevent_wheel(false, true) && prevent_wheel(true, false));
        assert!(!prevent_wheel(false, false));
        assert!(prevent_context_menu(false) && !prevent_context_menu(true));
        assert!(prevent_pointer_down(1) && !prevent_pointer_down(0) && !prevent_pointer_down(2));
        assert!(text_input("search") && !text_input("range") && !text_input("checkbox"));
    }
}
