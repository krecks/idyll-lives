//! Input: what the pointer, the wheel and the keys do on the interface,
//! and what the mirror's elements report. Places come in CSS pixels, as the shell sends them.
//!
//! - The pointer: the element under it (`hover`), the one it went down on (`press`: it keeps the pointer until
//!   it is let go, wherever it goes), a drag from 6 pixels on, a click when it is let go on the same element.
//!   Each call says whether the interface took the event: what it did not take is the scene's.
//! - Popups have no backdrop: a press outside one closes it (but on the element that opens it, which does so
//!   itself), a press on the scene only when it ends without a drag, so the camera still turns behind it.
//! - The wheel scrolls the scroll area under the pointer, then the one round it.
//! - Keys: Escape closes the topmost popup or dialog before anything else sees it; arrow keys, Home and End go to
//!   the focused element when it takes them (a radio group, tabs, a menu, a select); Enter and Escape in a text
//!   field submit and cancel. Enter or Space on a focused button is the browser's click on its mirror element (unless
//!   the shell holds the key for the game), and comes back as `Heard::Activate`; Tab is the browser's too.

use super::{Id, Press, Ui};
use crate::a11y::Heard;
use crate::layout::taffy::NodeId;
use crate::layout::{inside, sense};
use crate::paint;

/// A drag begins this far from the press (interface pixels).
const DRAG: f32 = 6.0;
/// A wheel's line in pixels.
const LINE: f32 = 40.0;

/// What a pointer event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Down,
    Move,
    Up,
    /// The release will not come, or the pointer left the canvas.
    Cancel,
    /// The browser's `click` with its count (2: a double click).
    Click(u8),
}

impl Ui {
    fn id_at(&self, node: Option<NodeId>) -> Option<Id> {
        node.map(|n| self.tree.element(n).id).filter(|id| *id != 0)
    }

    /// Whether `node` is `ancestor` or inside it.
    fn within(&self, mut node: NodeId, ancestor: NodeId) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            match self.tree.parent(node) {
                Some(parent) => node = parent,
                None => return false,
            }
        }
    }

    /// A pointer event at (`x`, `y`) CSS pixels; `button` as `PointerEvent.button`. Whether the interface took
    /// it.
    pub fn pointer(&mut self, kind: Pointer, x: f32, y: f32, button: i8) -> bool {
        let at = [x / self.scale, y / self.scale];
        self.pointer = at;
        let over = self.tree.covers(at[0], at[1]);
        let hit = self.tree.hit(at[0], at[1], sense::CLICK | sense::DRAG);
        let hit_id = self.id_at(hit);
        match kind {
            Pointer::Down => {
                self.keyboard = false;
                self.close_outside(hit, over, at);
                if button == 0 && self.grab_bar(at) {
                    return true;
                }
                if let Some(id) = hit_id {
                    // (A second button during a press does not take the press over.)
                    if self.press.is_none() {
                        self.press = Some(Press {
                            id,
                            at,
                            moved: false,
                            button,
                        });
                        self.touch(Some(id));
                    }
                } else if !over {
                    self.world_press = Some(at);
                    // (A press on the scene takes the focus off the interface.)
                    self.focus_on(None);
                }
            }
            Pointer::Move => {
                if let Some((id, axis, from, scroll)) = self.bar_drag {
                    self.drag_bar(id, axis, at[axis] - from, scroll);
                    return true;
                }
                if let Some(press) = &mut self.press {
                    let far = (at[0] - press.at[0]).hypot(at[1] - press.at[1]) >= DRAG;
                    press.moved |= far;
                    let id = press.id;
                    self.touch(Some(id));
                }
            }
            Pointer::Up => {
                if self.bar_drag.take().is_some() {
                    return true;
                }
                if let Some(from) = self.world_press.take()
                    && (at[0] - from[0]).hypot(at[1] - from[1]) < DRAG
                {
                    self.dismiss_all();
                }
                if let Some(press) = self.press.filter(|p| p.button == button) {
                    self.press = None;
                    let dragged = press.moved
                        && self
                            .kept
                            .get(&press.id)
                            .is_some_and(|k| self.tree.element(k.node).sense & sense::DRAG != 0);
                    if let Some(kept) = self.kept.get_mut(&press.id) {
                        if dragged {
                            kept.dropped = Some([at[0] - press.at[0], at[1] - press.at[1]]);
                        } else if hit_id == Some(press.id) {
                            match button {
                                0 => kept.clicks = kept.clicks.saturating_add(1),
                                2 => kept.secondary = true,
                                _ => {}
                            }
                        }
                    }
                    self.touch(Some(press.id));
                    self.hover_to(hit_id, at);
                    return true;
                }
            }
            Pointer::Cancel => {
                self.bar_drag = None;
                self.world_press = None;
                if let Some(press) = self.press.take() {
                    self.touch(Some(press.id));
                }
                self.hover_to(None, at);
                return false;
            }
            Pointer::Click(count) => {
                // (The clicks themselves were counted when the pointer was let go.)
                if count >= 2
                    && let Some(kept) = hit_id.and_then(|id| self.kept.get_mut(&id))
                {
                    kept.double = true;
                    self.touch(hit_id);
                }
                return over;
            }
        }
        if self.press.is_none() {
            let hover = self
                .tree
                .hit(at[0], at[1], sense::HOVER | sense::CLICK | sense::DRAG);
            self.hover_to(self.id_at(hover), at);
        }
        over || self.press.is_some()
    }

    fn hover_to(&mut self, id: Option<Id>, _at: [f32; 2]) {
        if self.hover == id {
            return;
        }
        for changed in [self.hover, id] {
            let senses = changed
                .and_then(|id| self.kept.get(&id))
                .is_some_and(|k| self.tree.element(k.node).sense & sense::HOVER != 0);
            if senses {
                self.touch(changed);
            }
        }
        self.hover = id;
        self.hover_since = self.now;
    }

    /// A press at `at` on `hit` (None: on nothing that takes presses): the popups it is outside of are told, the
    /// topmost first, down to the first dialog (what is under a dialog is out of reach). A press on the scene
    /// (`over` false) closes them when it ends without a drag instead.
    fn close_outside(&mut self, hit: Option<NodeId>, over: bool, _at: [f32; 2]) {
        if !over {
            return;
        }
        let hit_id = self.id_at(hit);
        for layer in self.tree.children(self.overlay).into_iter().rev() {
            let id = self.tree.element(layer).id;
            let Some(popup) = self.kept.get(&id).and_then(|k| k.popup) else {
                continue;
            };
            let inside = hit.is_some_and(|n| self.within(n, layer));
            if inside {
                break;
            }
            if popup.modal {
                // (Its own scrim takes presses beside it: nothing here is outside.)
                break;
            }
            if popup.toggle.is_some() && popup.toggle == hit_id {
                continue;
            }
            if let Some(kept) = self.kept.get_mut(&id) {
                kept.dismissed = true;
            }
            self.touch(Some(id));
        }
    }

    /// Every popup that is no dialog is told to close.
    fn dismiss_all(&mut self) {
        for layer in self.tree.children(self.overlay) {
            let id = self.tree.element(layer).id;
            if let Some(kept) = self.kept.get_mut(&id)
                && kept.popup.is_some_and(|p| !p.modal)
            {
                kept.dismissed = true;
                self.touch(Some(id));
            }
        }
    }

    /// The scroll area under the point and its bar's rectangle + axis (1 vertical, 0 horizontal), when it has one.
    fn bar_at(&self, at: [f32; 2]) -> Option<(NodeId, usize, [f32; 4], f32)> {
        let node = self.tree.hit(at[0], at[1], sense::WHEEL)?;
        let rect = self.tree.rect(node)?;
        let overflow = self.tree.overflow(node);
        let scroll = self.tree.element(node).scroll;
        if let Some(bar) = paint::bar(rect, overflow[1], scroll[1]) {
            return Some((node, 1, bar, overflow[1]));
        }
        paint::bar_x(rect, overflow[0], scroll[0]).map(|bar| (node, 0, bar, overflow[0]))
    }

    fn grab_bar(&mut self, at: [f32; 2]) -> bool {
        let Some((node, axis, bar, _)) = self.bar_at(at) else {
            return false;
        };
        // (A little wider than it is drawn, to be easy to take.)
        let grip = if axis == 1 {
            [bar[0] - 4.0, bar[1], bar[2] + 8.0, bar[3]]
        } else {
            [bar[0], bar[1] - 4.0, bar[2], bar[3] + 8.0]
        };
        if !inside(grip, at[0], at[1]) {
            return false;
        }
        let element = self.tree.element(node);
        self.bar_drag = Some((element.id, axis, at[axis], element.scroll[axis]));
        true
    }

    /// The held bar moved `by` pixels from where it was taken at scroll `from`.
    fn drag_bar(&mut self, id: Id, axis: usize, by: f32, from: f32) {
        let Some(node) = self.kept.get(&id).map(|k| k.node) else {
            return;
        };
        let (Some(rect), overflow) = (self.tree.rect(node), self.tree.overflow(node)[axis]) else {
            return;
        };
        let bar = if axis == 1 {
            paint::bar(rect, overflow, 0.0)
        } else {
            paint::bar_x(rect, overflow, 0.0)
        };
        let Some(bar) = bar else {
            return;
        };
        let track = if axis == 1 {
            rect[3] - 2.0 * (bar[1] - rect[1]) - bar[3]
        } else {
            rect[2] - 2.0 * (bar[0] - rect[0]) - bar[2]
        };
        if track > 0.0 {
            self.scroll_to_axis(node, axis, from + by * overflow / track);
        }
    }

    /// The scroll area `node` scrolled along `axis` (0 horizontal, 1 vertical) to `to`. Whether it moved.
    pub(crate) fn scroll_to_axis(&mut self, node: NodeId, axis: usize, to: f32) -> bool {
        let limit = self.tree.overflow(node)[axis];
        let to = to.clamp(0.0, limit);
        let element = self.tree.element_mut(node);
        if element.scroll[axis] == to {
            return false;
        }
        element.scroll[axis] = to;
        let id = element.id;
        let now = self.now;
        self.scrolled.retain(|(at, _)| *at != id);
        self.scrolled.push((id, now));
        self.replace = true;
        // (A virtual list builds other rows for another place.)
        if axis == 1 && self.kept.get(&id).is_some_and(|k| k.rows) {
            self.touch(Some(id));
        }
        true
    }

    /// The scroll area `node` scrolled to `y` (kept inside its limits). Whether it moved.
    pub(crate) fn scroll_to(&mut self, node: NodeId, y: f32) -> bool {
        self.scroll_to_axis(node, 1, y)
    }

    /// A wheel event at (`x`, `y`) CSS pixels: `dy` in the units of `mode` (`WheelEvent.deltaMode`). Whether the
    /// interface took it.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32, mode: u8) -> bool {
        self.wheel_xy(x, y, 0.0, dy, mode)
    }

    /// A two-axis wheel event at (`x`, `y`) CSS pixels (`dx`, `dy` in `mode` units). Horizontal-only scroll areas
    /// accept vertical wheel deltas too so standard mice can scroll them.
    pub fn wheel_xy(&mut self, x: f32, y: f32, dx: f32, dy: f32, mode: u8) -> bool {
        let scale = self.scale;
        let at = [x / scale, y / scale];
        let mut node = self.tree.hit(at[0], at[1], sense::WHEEL);
        let on_area = node.is_some();
        while let Some(area) = node {
            let rect = self.tree.rect(area);
            let step = |delta: f32, span: f32| match mode {
                0 => delta / scale,
                1 => delta * LINE,
                _ => delta * span,
            };
            let overflow = self.tree.overflow(area);
            let mut moved = false;
            if overflow[0] > 0.0 && overflow[1] <= 0.0 {
                let delta = if dx.abs() > dy.abs() { dx } else { dy };
                let from = self.tree.element(area).scroll[0];
                moved =
                    self.scroll_to_axis(area, 0, from + step(delta, rect.map_or(0.0, |r| r[2])));
            } else {
                if dy != 0.0 {
                    let from = self.tree.element(area).scroll[1];
                    moved |=
                        self.scroll_to_axis(area, 1, from + step(dy, rect.map_or(0.0, |r| r[3])));
                }
                if dx != 0.0 && overflow[0] > 0.0 {
                    let from = self.tree.element(area).scroll[0];
                    moved |=
                        self.scroll_to_axis(area, 0, from + step(dx, rect.map_or(0.0, |r| r[2])));
                }
            }
            if moved {
                break;
            }
            // (At its end: the area round it scrolls on.)
            node = std::iter::successors(self.tree.parent(area), |n| self.tree.parent(*n))
                .find(|n| self.tree.element(*n).sense & sense::WHEEL != 0);
        }
        on_area || self.tree.covers(at[0], at[1])
    }

    /// Scroll areas brought back inside their limits after a layout (their content shrank). Whether one moved.
    pub(crate) fn clamp_scrolls(&mut self) -> bool {
        let over: Vec<(NodeId, [f32; 2])> = self
            .tree
            .placed()
            .filter(|(_, e)| e.scroll[0] > 0.0 || e.scroll[1] > 0.0)
            .map(|(p, _)| (p.node, self.tree.overflow(p.node)))
            .collect();
        let mut moved = false;
        for (node, limit) in over {
            let element = self.tree.element_mut(node);
            for axis in [0, 1] {
                if element.scroll[axis] > limit[axis] {
                    element.scroll[axis] = limit[axis];
                    moved = true;
                }
            }
        }
        moved
    }

    /// Element `id` brought into view: the scroll areas round it scroll as little as it takes.
    pub fn show(&mut self, id: Id) {
        let Some(node) = self.kept.get(&id).map(|k| k.node) else {
            return;
        };
        let mut area = self.tree.parent(node);
        while let Some(at) = area {
            area = self.tree.parent(at);
            if self.tree.element(at).sense & sense::WHEEL == 0 {
                continue;
            }
            let (Some(target), Some(window)) = (self.tree.rect(node), self.tree.rect(at)) else {
                continue;
            };
            let overflow = self.tree.overflow(at);
            for axis in [0, 1] {
                if overflow[axis] <= 0.0 {
                    continue;
                }
                let scroll = self.tree.element(at).scroll[axis];
                let (start, end) = (
                    target[axis] - window[axis],
                    target[axis] + target[axis + 2] - window[axis] - window[axis + 2],
                );
                let by = if start < 0.0 {
                    start
                } else if end > 0.0 {
                    end.min(start)
                } else {
                    0.0
                };
                if by != 0.0 && self.scroll_to_axis(at, axis, scroll + by) {
                    self.tree.place(self.now);
                }
            }
        }
    }

    /// A key went down (`KeyboardEvent.key`); `editable`: it is being typed into a text field. Whether the
    /// interface took it (the game then leaves it alone).
    pub fn key(&mut self, key: &str, editable: bool) -> bool {
        // (A range and a select are form elements too, but nothing is typed into them.)
        let editable = editable && self.text_focused();
        // ("Shift+ArrowUp": the host puts Shift before an arrow key, for the elements that resize by it.)
        let plain = key.strip_prefix("Shift+").unwrap_or(key);
        if matches!(
            plain,
            "Tab" | "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight"
        ) && !self.keyboard
        {
            self.keyboard = true;
            self.repaint = true;
        }
        let focused = self
            .focus
            .and_then(|id| Some((id, self.kept.get(&id)?.node)));
        if key == "Escape" {
            // The topmost popup or dialog closes before anything else sees the key.
            let top = self
                .tree
                .children(self.overlay)
                .into_iter()
                .rev()
                .find_map(|n| {
                    let id = self.tree.element(n).id;
                    self.kept
                        .get(&id)
                        .is_some_and(|k| k.popup.is_some() && !k.leaving)
                        .then_some(id)
                });
            if let Some(id) = top {
                self.kept.get_mut(&id).expect("kept").dismissed = true;
                self.touch(Some(id));
                return true;
            }
            if let (true, Some((id, _))) = (editable, focused) {
                self.kept.get_mut(&id).expect("kept").cancelled = true;
                self.touch(Some(id));
                return true;
            }
            return false;
        }
        let Some((id, node)) = focused else {
            return editable;
        };
        if editable {
            if key == "Enter" {
                self.kept.get_mut(&id).expect("kept").submitted = true;
                self.touch(Some(id));
            }
            return true;
        }
        let moves = matches!(
            plain,
            "ArrowUp"
                | "ArrowDown"
                | "ArrowLeft"
                | "ArrowRight"
                | "Home"
                | "End"
                | "Delete"
                | "Backspace"
        );
        if moves && self.tree.element(node).sense & sense::KEYS != 0 {
            self.kept.get_mut(&id).expect("kept").keys.push(key.into());
            self.touch(Some(id));
            return true;
        }
        false
    }

    /// The window lost the focus: what was held is let go.
    pub fn blur(&mut self) {
        self.pointer(Pointer::Cancel, -1.0, -1.0, -1);
    }

    /// What happened on a mirror element.
    pub fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Activate(mirror) => {
                let id = self.by_mirror(mirror);
                if let Some(kept) = id.and_then(|id| self.kept.get_mut(&id)) {
                    kept.clicks = kept.clicks.saturating_add(1);
                }
                self.keyboard = true;
                self.touch(id);
            }
            Heard::Value(mirror, value) => {
                self.mirror.heard(mirror, &value);
                let id = self.by_mirror(mirror);
                if let Some(kept) = id.and_then(|id| self.kept.get_mut(&id)) {
                    kept.value = Some(value);
                }
                self.touch(id);
            }
            Heard::Focus(mirror, on) => {
                let id = self.by_mirror(mirror);
                let to = if on {
                    id
                } else if self.focus == id {
                    None
                } else {
                    return;
                };
                if self.focus != to {
                    self.touch(self.focus);
                    self.touch(to);
                    self.focus = to;
                    self.repaint = true;
                    if let Some(id) = to {
                        self.show(id);
                    }
                }
                if !on {
                    self.composing = false;
                }
            }
            Heard::Composing(_, on) => self.composing = on,
        }
    }
}
