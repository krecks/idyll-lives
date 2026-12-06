//! Input as it crosses from the shell to the client (RUST-PLAN.md 1.2): one event is one record of numbers, posted
//! as a `Float64Array`. The client keeps the records in a `Queue` (pointer moves: the newest of a frame) and reads
//! what is held from `Held`. No browser API here: the shell's DOM listeners are `client-shell/src/events.rs`.

/// Modifier bits of an event's `mods`.
pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
pub const META: u8 = 8;

/// Bits of a pointer's `buttons`, as `PointerEvent.buttons` (left, right, middle).
pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
pub const MIDDLE: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Down,
    /// Also a second button pressed or let go during a drag (chorded: `button` is then not -1).
    Move,
    Up,
    /// The release will not come (`pointercancel`).
    Cancel,
    /// The pointer left the canvas.
    Leave,
    /// `click` and `auxclick`: `clicks` is the click count (2 for a double click).
    Click,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerType {
    Mouse,
    Pen,
    Touch,
}

/// One event from the shell. Places are CSS pixels from the canvas' top left corner; `time` is milliseconds on the
/// clock every thread shares (`performance.timeOrigin + now()`), taken when the browser made the event.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Pointer {
        kind: PointerKind,
        x: f64,
        y: f64,
        /// `PointerEvent.button`: the button that changed (0 left, 1 middle, 2 right), -1 for none.
        button: i8,
        buttons: u8,
        mods: u8,
        id: i32,
        pointer_type: PointerType,
        clicks: u8,
        time: f64,
    },
    Wheel {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        /// `WheelEvent.deltaMode`: 0 pixels, 1 lines, 2 pages.
        delta_mode: u8,
        mods: u8,
        time: f64,
    },
    Key {
        down: bool,
        /// `KeyboardEvent.key` (the character of the layout, or a name) and `.code` (the physical key).
        key: String,
        code: String,
        repeat: bool,
        mods: u8,
        /// The event's target is a text field of the shell: the key is being typed.
        editable: bool,
        time: f64,
    },
    /// The window has the focus, or lost it (a blur cancels gestures and lets every key go).
    Focus(bool),
    /// The page is shown, or hidden.
    Visible(bool),
    /// The canvas' size: in CSS pixels, in device pixels, and the pixel ratio.
    Resize {
        width: f64,
        height: f64,
        device_width: u32,
        device_height: u32,
        pixel_ratio: f64,
    },
}

const POINTER: f64 = 1.0;
const WHEEL: f64 = 2.0;
const KEY: f64 = 3.0;
const FOCUS: f64 = 4.0;
const VISIBLE: f64 = 5.0;
const RESIZE: f64 = 6.0;

const KINDS: [PointerKind; 6] = [
    PointerKind::Down,
    PointerKind::Move,
    PointerKind::Up,
    PointerKind::Cancel,
    PointerKind::Leave,
    PointerKind::Click,
];
const TYPES: [PointerType; 3] = [PointerType::Mouse, PointerType::Pen, PointerType::Touch];

fn flag(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

impl Input {
    /// The record posted for this event.
    pub fn pack(&self) -> Vec<f64> {
        match self {
            Input::Pointer {
                kind,
                x,
                y,
                button,
                buttons,
                mods,
                id,
                pointer_type,
                clicks,
                time,
            } => vec![
                POINTER,
                *kind as u8 as f64,
                *x,
                *y,
                *button as f64,
                *buttons as f64,
                *mods as f64,
                *id as f64,
                *pointer_type as u8 as f64,
                *clicks as f64,
                *time,
            ],
            Input::Wheel {
                x,
                y,
                dx,
                dy,
                delta_mode,
                mods,
                time,
            } => vec![
                WHEEL,
                *x,
                *y,
                *dx,
                *dy,
                *delta_mode as f64,
                *mods as f64,
                *time,
            ],
            Input::Key {
                down,
                key,
                code,
                repeat,
                mods,
                editable,
                time,
            } => {
                // (The two strings as UTF-16 units after the numbers: `key` first, its length in the record.)
                let key: Vec<u16> = key.encode_utf16().collect();
                let mut out = vec![
                    KEY,
                    flag(*down),
                    flag(*repeat),
                    *mods as f64,
                    flag(*editable),
                    *time,
                    key.len() as f64,
                ];
                out.extend(key.iter().map(|&u| u as f64));
                out.extend(code.encode_utf16().map(|u| u as f64));
                out
            }
            Input::Focus(on) => vec![FOCUS, flag(*on)],
            Input::Visible(on) => vec![VISIBLE, flag(*on)],
            Input::Resize {
                width,
                height,
                device_width,
                device_height,
                pixel_ratio,
            } => vec![
                RESIZE,
                *width,
                *height,
                *device_width as f64,
                *device_height as f64,
                *pixel_ratio,
            ],
        }
    }

    /// The event of a record; `None` for a record this build does not know (another build's shell).
    pub fn unpack(r: &[f64]) -> Option<Input> {
        let text = |units: &[f64]| {
            String::from_utf16_lossy(&units.iter().map(|&u| u as u16).collect::<Vec<_>>())
        };
        let tag = *r.first()?;
        Some(if tag == POINTER && r.len() == 11 {
            Input::Pointer {
                kind: *KINDS.get(r[1] as usize)?,
                x: r[2],
                y: r[3],
                button: r[4] as i8,
                buttons: r[5] as u8,
                mods: r[6] as u8,
                id: r[7] as i32,
                pointer_type: *TYPES.get(r[8] as usize)?,
                clicks: r[9] as u8,
                time: r[10],
            }
        } else if tag == WHEEL && r.len() == 8 {
            Input::Wheel {
                x: r[1],
                y: r[2],
                dx: r[3],
                dy: r[4],
                delta_mode: r[5] as u8,
                mods: r[6] as u8,
                time: r[7],
            }
        } else if tag == KEY && r.len() >= 7 && 7 + r[6] as usize <= r.len() {
            let split = 7 + r[6] as usize;
            Input::Key {
                down: r[1] != 0.0,
                repeat: r[2] != 0.0,
                mods: r[3] as u8,
                editable: r[4] != 0.0,
                time: r[5],
                key: text(&r[7..split]),
                code: text(&r[split..]),
            }
        } else if tag == FOCUS && r.len() == 2 {
            Input::Focus(r[1] != 0.0)
        } else if tag == VISIBLE && r.len() == 2 {
            Input::Visible(r[1] != 0.0)
        } else if tag == RESIZE && r.len() == 6 {
            Input::Resize {
                width: r[1],
                height: r[2],
                device_width: r[3] as u32,
                device_height: r[4] as u32,
                pixel_ratio: r[5],
            }
        } else {
            return None;
        })
    }
}

/// The client's events between two frames, in order.
#[derive(Debug, Default)]
pub struct Queue {
    events: Vec<Input>,
}

impl Queue {
    /// An event taken in. A plain move (no button changed) right after a plain move of the same pointer with the
    /// same buttons held replaces it: only the newest place of a frame is worth acting on. The same for a size.
    pub fn push(&mut self, event: Input) {
        let replaces = match (self.events.last(), &event) {
            (
                Some(Input::Pointer {
                    kind: PointerKind::Move,
                    button: -1,
                    buttons: was,
                    id: last,
                    ..
                }),
                Input::Pointer {
                    kind: PointerKind::Move,
                    button: -1,
                    buttons,
                    id,
                    ..
                },
            ) => was == buttons && last == id,
            (Some(Input::Resize { .. }), Input::Resize { .. }) => true,
            _ => false,
        };
        if replaces {
            self.events.pop();
        }
        self.events.push(event);
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The events since the last call.
    pub fn drain(&mut self) -> Vec<Input> {
        std::mem::take(&mut self.events)
    }
}

/// What is held down, kept from the events as they are acted on: the keys by `code`, the pointer's buttons.
#[derive(Debug, Default)]
pub struct Held {
    codes: Vec<String>,
    buttons: u8,
}

impl Held {
    /// `event` taken in; the pointer buttons it pressed (bits of `buttons`: a press by `pointerdown`, or chorded
    /// during a drag, where the browser sends a move).
    pub fn take(&mut self, event: &Input) -> u8 {
        match event {
            // (A key typed into a text field is not held for the game.)
            Input::Key {
                down: true,
                editable: false,
                code,
                ..
            } => {
                if !self.key(code) {
                    self.codes.push(code.clone());
                }
            }
            Input::Key {
                down: false,
                code,
                key,
                ..
            } => {
                self.codes.retain(|c| c != code);
                // (macOS sends no keyup for a key let go while Cmd is down: with Cmd up, nothing is held.)
                if key == "Meta" {
                    self.codes.clear();
                }
            }
            // (Without the focus, or hidden, no keyup and no pointerup arrive.)
            Input::Focus(false) | Input::Visible(false) => {
                self.codes.clear();
                self.buttons = 0;
            }
            Input::Pointer {
                kind: PointerKind::Cancel,
                ..
            } => self.buttons = 0,
            Input::Pointer {
                kind: PointerKind::Down | PointerKind::Move | PointerKind::Up,
                buttons,
                ..
            } => {
                let pressed = buttons & !self.buttons;
                self.buttons = *buttons;
                return pressed;
            }
            _ => {}
        }
        0
    }

    /// Whether the key at `code` (`KeyW`, `ArrowUp`...) is down.
    pub fn key(&self, code: &str) -> bool {
        self.codes.iter().any(|c| c == code)
    }

    /// The keys that are down, in the order they went down.
    pub fn keys(&self) -> &[String] {
        &self.codes
    }

    pub fn buttons(&self) -> u8 {
        self.buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer(kind: PointerKind, button: i8, buttons: u8, x: f64) -> Input {
        Input::Pointer {
            kind,
            x,
            y: 20.5,
            button,
            buttons,
            mods: SHIFT | META,
            id: 1,
            pointer_type: PointerType::Mouse,
            clicks: 0,
            time: 1_764_300_000_000.25,
        }
    }

    fn key(down: bool, key: &str, code: &str) -> Input {
        Input::Key {
            down,
            key: key.into(),
            code: code.into(),
            repeat: false,
            mods: 0,
            editable: false,
            time: 5.0,
        }
    }

    #[test]
    fn every_event_survives_its_record() {
        let events = [
            pointer(PointerKind::Down, 0, LEFT, 10.25),
            pointer(PointerKind::Move, 2, LEFT | RIGHT, -3.0),
            Input::Pointer {
                kind: PointerKind::Click,
                x: 1.0,
                y: 2.0,
                button: 0,
                buttons: 0,
                mods: 0,
                id: -7,
                pointer_type: PointerType::Touch,
                clicks: 2,
                time: 0.0,
            },
            Input::Wheel {
                x: 5.0,
                y: 6.0,
                dx: -0.5,
                dy: 120.0,
                delta_mode: 1,
                mods: CTRL,
                time: 9.0,
            },
            key(true, "w", "KeyW"),
            key(false, " ", "Space"),
            // (A character outside the basic plane, and nothing at all.)
            key(true, "😀é", "Unidentified"),
            key(true, "", ""),
            Input::Key {
                down: true,
                key: "Z".into(),
                code: "KeyZ".into(),
                repeat: true,
                mods: CTRL | SHIFT,
                editable: true,
                time: 1.5,
            },
            Input::Focus(false),
            Input::Visible(true),
            Input::Resize {
                width: 1280.5,
                height: 720.0,
                device_width: 2561,
                device_height: 1440,
                pixel_ratio: 2.0,
            },
        ];
        for event in events {
            assert_eq!(Input::unpack(&event.pack()), Some(event));
        }
    }

    #[test]
    fn a_record_from_another_build_is_no_event() {
        assert_eq!(Input::unpack(&[]), None);
        assert_eq!(Input::unpack(&[99.0, 1.0]), None);
        // (A pointer kind this build has no name for; a key whose length runs past the record.)
        let mut record = pointer(PointerKind::Down, 0, 1, 0.0).pack();
        record[1] = 17.0;
        assert_eq!(Input::unpack(&record), None);
        assert_eq!(
            Input::unpack(&[3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 4.0, 65.0]),
            None
        );
    }

    #[test]
    fn a_frame_keeps_the_newest_plain_move_and_every_press() {
        let mut queue = Queue::default();
        queue.push(pointer(PointerKind::Down, 0, LEFT, 0.0));
        queue.push(pointer(PointerKind::Move, -1, LEFT, 1.0));
        queue.push(pointer(PointerKind::Move, -1, LEFT, 2.0));
        // (A right press during the drag is a move with a button: kept, and so is the move before it.)
        queue.push(pointer(PointerKind::Move, 2, LEFT | RIGHT, 3.0));
        queue.push(pointer(PointerKind::Move, -1, LEFT | RIGHT, 4.0));
        queue.push(pointer(PointerKind::Move, -1, LEFT | RIGHT, 5.0));
        queue.push(key(true, "w", "KeyW"));
        queue.push(pointer(PointerKind::Move, -1, LEFT | RIGHT, 6.0));
        let places: Vec<f64> = queue
            .drain()
            .iter()
            .filter_map(|e| match e {
                Input::Pointer { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(places, [0.0, 2.0, 3.0, 5.0, 6.0]);
        assert!(queue.is_empty());
    }

    #[test]
    fn held_keys_follow_down_up_and_blur() {
        let mut held = Held::default();
        held.take(&key(true, "w", "KeyW"));
        held.take(&key(true, "w", "KeyW"));
        held.take(&key(true, "ArrowLeft", "ArrowLeft"));
        assert_eq!(held.keys(), ["KeyW", "ArrowLeft"]);
        held.take(&key(false, "w", "KeyW"));
        assert!(!held.key("KeyW") && held.key("ArrowLeft"));
        held.take(&Input::Focus(false));
        assert!(held.keys().is_empty());
        held.take(&key(true, "d", "KeyD"));
        held.take(&key(false, "Meta", "MetaLeft"));
        assert!(held.keys().is_empty());
        held.take(&Input::Key {
            down: true,
            key: "w".into(),
            code: "KeyW".into(),
            repeat: false,
            mods: 0,
            editable: true,
            time: 0.0,
        });
        assert!(held.keys().is_empty());
    }

    #[test]
    fn a_press_is_seen_whichever_event_brings_it() {
        let mut held = Held::default();
        assert_eq!(held.take(&pointer(PointerKind::Down, 0, LEFT, 0.0)), LEFT);
        assert_eq!(held.take(&pointer(PointerKind::Move, -1, LEFT, 1.0)), 0);
        assert_eq!(
            held.take(&pointer(PointerKind::Move, 2, LEFT | RIGHT, 1.0)),
            RIGHT
        );
        assert_eq!(held.take(&pointer(PointerKind::Move, 2, LEFT, 1.0)), 0);
        assert_eq!(held.take(&pointer(PointerKind::Up, 0, 0, 1.0)), 0);
        assert_eq!(held.take(&pointer(PointerKind::Down, 2, RIGHT, 1.0)), RIGHT);
        held.take(&pointer(PointerKind::Cancel, 0, 0, 1.0));
        assert_eq!(held.buttons(), 0);
    }
}
