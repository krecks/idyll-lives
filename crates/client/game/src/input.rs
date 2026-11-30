//! The pointer on the 3D canvas (`game/input.ts` `PointerInput`): clicks apart from camera drags, the hover once a
//! frame, and a left-button gesture a handler takes for itself (`press` true: a wall being drawn, a land stroke):
//! its moves go to `hover`, its release to `release`, a right button while it is held to `cancel`, and a pointer the
//! browser took away (a pen or touch gesture, the window's focus lost) to `abort`.
//!
//! The shell captures every press on the canvas (`shell/src/events.rs`), so a taken gesture goes on outside the
//! window as the TS's `setPointerCapture` had it. A right press comes here as a press of button 2 (the browser's
//! menu is the shell's to stop).

use client_base::pmath;
use client_web::events::{Input, PointerKind};

/// Movement (CSS px) after which a press counts as a camera drag, not a click.
pub const DRAG_THRESHOLD: f64 = 6.0;

/// What the game does with the pointer (`PointerHandlers`).
pub trait Handlers {
    fn click(&mut self, x: f64, y: f64);
    fn hover(&mut self, x: f64, y: f64);
    fn leave(&mut self);
    /// Left button pressed. True takes the gesture (no click, no camera turn).
    fn press(&mut self, _x: f64, _y: f64) -> bool {
        false
    }
    /// A taken gesture ended; `moved`: the pointer travelled past the click threshold.
    fn release(&mut self, _x: f64, _y: f64, _moved: bool) {}
    /// Right-click (or the right button during a taken gesture). True if it cancelled something.
    fn cancel(&mut self) -> bool {
        false
    }
    /// A taken gesture ended without its release: undo it (`cancel` unless a handler says otherwise).
    fn abort(&mut self) {
        self.cancel();
    }
}

#[derive(Debug, Default)]
pub struct PointerInput {
    down: [f64; 2],
    dragging: bool,
    /// A left-button gesture taken by `press`, until the button goes up.
    taken: bool,
    /// The taken gesture was cancelled: everything is ignored until the button goes up.
    dropped: bool,
    /// Where the pointer moved since the hover was last given (`take_hover`: once a frame).
    hover: Option<[f64; 2]>,
}

impl PointerInput {
    /// A gesture is taken (the camera must not turn for this drag).
    pub fn taken(&self) -> bool {
        self.taken
    }

    /// An event of the shell's given to the handlers. (The window's focus lost counts as the pointer lost.)
    pub fn event(&mut self, event: &Input, h: &mut dyn Handlers) {
        match event {
            Input::Pointer {
                kind,
                x,
                y,
                button,
                buttons,
                ..
            } => match kind {
                PointerKind::Down => self.down(*button, *x, *y, h),
                PointerKind::Up => self.up(*button, *x, *y, h),
                PointerKind::Move => self.moved(*button, *buttons, *x, *y, h),
                PointerKind::Leave => self.leave(h),
                PointerKind::Cancel => self.lost(h),
                PointerKind::Click => {}
            },
            Input::Focus(false) => self.lost(h),
            _ => {}
        }
    }

    pub fn down(&mut self, button: i8, x: f64, y: f64, h: &mut dyn Handlers) {
        if button == 2 {
            // Right-click cancels a drawing in progress (right-drag still pans the camera).
            return self.cancel_taken(h);
        }
        if button != 0 {
            return;
        }
        self.down = [x, y];
        self.dragging = false;
        self.dropped = false;
        self.taken = h.press(x, y);
    }

    pub fn up(&mut self, button: i8, x: f64, y: f64, h: &mut dyn Handlers) {
        if button != 0 {
            return;
        }
        if self.taken || self.dropped {
            let (moved, taken) = (self.dragging, self.taken);
            (self.taken, self.dropped, self.dragging) = (false, false, false);
            if taken {
                h.release(x, y, moved);
            }
            return;
        }
        if !self.dragging {
            h.click(x, y);
        }
    }

    pub fn moved(&mut self, button: i8, buttons: u8, x: f64, y: f64, h: &mut dyn Handlers) {
        // A second button pressed during a drag arrives as a move with `button` set (chorded).
        if button == 2 && self.taken {
            self.cancel_taken(h);
        }
        if buttons != 0 && pmath::hypot(x - self.down[0], y - self.down[1]) > DRAG_THRESHOLD {
            self.dragging = true;
        }
        self.hover = Some([x, y]);
    }

    /// The hover since the last frame, once (the TS's `requestAnimationFrame`: the frame's turn).
    pub fn take_hover(&mut self, h: &mut dyn Handlers) {
        if let Some([x, y]) = self.hover.take() {
            h.hover(x, y);
        }
    }

    fn cancel_taken(&mut self, h: &mut dyn Handlers) {
        let cancelled = h.cancel();
        if self.taken || cancelled {
            self.dropped = self.taken;
            self.taken = false;
        }
    }

    /// The release won't come (the browser took the pointer, the button went up in another window): a taken
    /// gesture is undone rather than left following the pointer; a release that still arrives is ignored.
    pub fn lost(&mut self, h: &mut dyn Handlers) {
        if !self.taken {
            return;
        }
        self.taken = false;
        self.dragging = false;
        self.dropped = true;
        h.abort();
    }

    pub fn leave(&mut self, h: &mut dyn Handlers) {
        // (While a gesture is taken the pointer is captured: leaving doesn't end it.)
        if !self.taken {
            h.leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the handlers were told, in order; `press` takes the gesture when `take`.
    #[derive(Default)]
    struct Told {
        take: bool,
        log: Vec<String>,
    }

    impl Handlers for Told {
        fn click(&mut self, x: f64, y: f64) {
            self.log.push(format!("click {x} {y}"));
        }
        fn hover(&mut self, x: f64, y: f64) {
            self.log.push(format!("hover {x} {y}"));
        }
        fn leave(&mut self) {
            self.log.push("leave".into());
        }
        fn press(&mut self, x: f64, y: f64) -> bool {
            self.log.push(format!("press {x} {y}"));
            self.take
        }
        fn release(&mut self, x: f64, y: f64, moved: bool) {
            self.log.push(format!("release {x} {y} {moved}"));
        }
        fn cancel(&mut self) -> bool {
            self.log.push("cancel".into());
            false
        }
    }

    fn taking() -> (PointerInput, Told) {
        let h = Told {
            take: true,
            ..Told::default()
        };
        (PointerInput::default(), h)
    }

    #[test]
    fn a_press_and_release_in_place_is_a_click_a_drag_is_not() {
        let (mut p, mut h) = (PointerInput::default(), Told::default());
        p.down(0, 10.0, 10.0, &mut h);
        p.moved(-1, 1, 14.0, 13.0, &mut h);
        p.up(0, 14.0, 13.0, &mut h);
        p.down(0, 10.0, 10.0, &mut h);
        p.moved(-1, 1, 17.0, 10.0, &mut h);
        p.up(0, 17.0, 10.0, &mut h);
        assert_eq!(h.log, ["press 10 10", "click 14 13", "press 10 10"]);
        // The hover is the last place, given once a frame.
        p.take_hover(&mut h);
        p.take_hover(&mut h);
        assert_eq!(h.log.last().unwrap(), "hover 17 10");
        assert_eq!(h.log.len(), 4);
        // A move with no button held is no drag: the next press clicks.
        p.down(0, 0.0, 0.0, &mut h);
        p.moved(-1, 0, 50.0, 0.0, &mut h);
        p.up(0, 0.0, 0.0, &mut h);
        assert_eq!(h.log.last().unwrap(), "click 0 0");
    }

    #[test]
    fn a_taken_gesture_releases_and_right_cancels_it() {
        let (mut p, mut h) = taking();
        p.down(0, 0.0, 0.0, &mut h);
        assert!(p.taken());
        p.moved(-1, 1, 20.0, 0.0, &mut h);
        p.leave(&mut h);
        p.up(0, 20.0, 0.0, &mut h);
        assert_eq!(h.log, ["press 0 0", "release 20 0 true"]);
        // A right press while held: cancelled, the release ignored.
        h.log.clear();
        p.down(0, 0.0, 0.0, &mut h);
        p.down(2, 0.0, 0.0, &mut h);
        assert!(!p.taken());
        p.up(0, 0.0, 0.0, &mut h);
        assert_eq!(h.log, ["press 0 0", "cancel"]);
        // A chorded right button (a move with `button` 2) cancels too.
        h.log.clear();
        p.down(0, 0.0, 0.0, &mut h);
        p.moved(2, 3, 1.0, 0.0, &mut h);
        p.up(0, 1.0, 0.0, &mut h);
        assert_eq!(h.log, ["press 0 0", "cancel"]);
    }

    #[test]
    fn a_lost_pointer_aborts_a_taken_gesture_and_a_late_release_is_ignored() {
        let (mut p, mut h) = taking();
        p.lost(&mut h);
        assert!(h.log.is_empty());
        p.down(0, 5.0, 5.0, &mut h);
        p.event(&Input::Focus(false), &mut h);
        p.up(0, 5.0, 5.0, &mut h);
        // (`abort` is `cancel` unless a handler says otherwise.)
        assert_eq!(h.log, ["press 5 5", "cancel"]);
        // Not taken: a right press with nothing to cancel leaves the next click alone; leaving is told.
        let mut h = Told::default();
        p.down(2, 0.0, 0.0, &mut h);
        p.down(0, 1.0, 1.0, &mut h);
        p.up(0, 1.0, 1.0, &mut h);
        p.leave(&mut h);
        assert_eq!(h.log, ["cancel", "press 1 1", "click 1 1", "leave"]);
    }
}
