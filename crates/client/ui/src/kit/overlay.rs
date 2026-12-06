//! What lies over the screen (RUST-PLAN.md 4.3 "Kit": Modal, popup, SetupConfirm; inventory `ui.md` 0, 2): each is
//! built into the overlay from where its owner is built, so it goes when its owner stops saying it.
//!
//! | Widget | Mirror | Keys |
//! |---|---|---|
//! | `modal` | `role="dialog" aria-modal`, named by its title; the rest of the mirror `inert` | Escape closes (before the game sees it); Tab stays inside; the focus goes back where it was |
//! | `confirm` | `role="alertdialog"` | as a dialog; the focus starts on Cancel |
//! | `popup` | what its element says (a `listbox`, a `menu`, a `dialog`) | Escape closes |
//! | `menu` | `role="menu"` of `<button role="menuitem">` | ↑ ↓ Home End move the focus; Enter picks; Escape closes |
//! | `toast` | `role="status" aria-live="polite"` | - |
//!
//! A popup has no backdrop: the scene behind it keeps the pointer. It closes on a press outside it (but on the
//! element that opens it), on a click on the scene, and on Escape; a dialog on its scrim, its Close and Escape.
//! A popup sits by its anchor on the side asked for, on the other side when it would leave the canvas there, and
//! is moved along to stay on the canvas.

use super::build::{Build, Response};
use super::el::{El, Move};
use super::theme::{self, *};
use super::widgets::{Button, Tone};
use super::{Id, Popup, Ui};
use crate::a11y::Kind;
use crate::layout::taffy::prelude::*;
use crate::layout::{Look, Paint, sense};
use crate::text::Style;

/// Which side of its anchor a popup sits on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Under it, their left edges in line.
    #[default]
    Below,
    Above,
    /// Beside it, their tops in line.
    Right,
    Left,
    /// A dialog: its layer covers the canvas (nothing is moved).
    Cover,
}

/// The gap between a popup and its anchor, and the least room to the canvas' edge.
const GAP: f32 = 6.0;
const EDGE: f32 = 8.0;

/// Where a popup of `size` goes on a `canvas` for its `anchor` (left, top, width, height) and `side`.
pub fn popup_place(anchor: [f32; 4], side: Side, size: [f32; 2], canvas: [f32; 2]) -> [f32; 2] {
    let [ax, ay, aw, ah] = anchor;
    let [w, h] = size;
    let fits = |side: Side| match side {
        Side::Below => ay + ah + GAP + h <= canvas[1] - EDGE,
        Side::Above => ay - GAP - h >= EDGE,
        Side::Right => ax + aw + GAP + w <= canvas[0] - EDGE,
        Side::Left => ax - GAP - w >= EDGE,
        Side::Cover => true,
    };
    let other = match side {
        Side::Below => Side::Above,
        Side::Above => Side::Below,
        Side::Right => Side::Left,
        Side::Left => Side::Right,
        Side::Cover => Side::Cover,
    };
    let side = if !fits(side) && fits(other) {
        other
    } else {
        side
    };
    let (x, y) = match side {
        Side::Below => (ax, ay + ah + GAP),
        Side::Above => (ax, ay - GAP - h),
        Side::Right => (ax + aw + GAP, ay),
        Side::Left => (ax - GAP - w, ay),
        Side::Cover => (0.0, 0.0),
    };
    [
        x.clamp(EDGE, (canvas[0] - w - EDGE).max(EDGE)),
        y.clamp(EDGE, (canvas[1] - h - EDGE).max(EDGE)),
    ]
}

impl Ui {
    /// Popups put by their anchors, after a layout said their sizes. Whether one moved (a layout is due again).
    pub(crate) fn place_popups(&mut self) -> bool {
        let mut moved = false;
        for layer in self.tree.children(self.overlay) {
            let id = self.tree.element(layer).id;
            let Some(popup) = self.kept.get(&id).and_then(|k| k.popup) else {
                continue;
            };
            let Some([_, _, w, h]) = self.tree.rect(layer).filter(|_| popup.side != Side::Cover)
            else {
                continue;
            };
            let [x, y] = popup_place(popup.anchor, popup.side, [w, h], self.size);
            let mut style = self.tree.style(layer).clone();
            let inset = Rect {
                left: length(x),
                top: length(y),
                right: auto(),
                bottom: auto(),
            };
            if style.inset != inset {
                style.inset = inset;
                self.tree.set_style(layer, style);
                moved = true;
            }
        }
        moved
    }
}

impl Build<'_> {
    /// A popup by `anchor` (a rectangle of the last layout: an element's `Response::rect`), on `side` of it:
    /// `el` over the screen with what `inside` builds. `toggle`: the element that opens and closes it (a press
    /// there is not a press outside). True when it is to close: a press outside it, a click on the scene, Escape.
    pub fn popup(
        &mut self,
        el: El,
        anchor: [f32; 4],
        side: Side,
        toggle: Option<Id>,
        inside: impl FnOnce(&mut Build),
    ) -> bool {
        let mut el = el
            .absolute(Some(anchor[0]), Some(anchor[1] + anchor[3]), None, None)
            .sense(sense::CLICK)
            .enter(Move::RISE.over(FAST))
            .exit(Move::FADE.over(FAST));
        el.style.overflow.y = crate::layout::taffy::Overflow::Hidden;
        if !el.look.shows() {
            el.look = theme::glass_menu();
            el.look.radius = RADIUS_MD;
            el.look.color = GLASS_STRONG;
        }
        let response = self.portal(el, inside);
        self.ui.kept.get_mut(&response.id).expect("kept").popup = Some(Popup {
            anchor,
            side,
            toggle,
            modal: false,
        });
        response.dismissed
    }

    /// A dialog over everything (`kit/Modal.svelte`): a scrim, and on it a panel `width` wide with `title`, a
    /// Close button and what `inside` builds (in a scroll area). True when it is to close: Close, the scrim,
    /// Escape. The focus goes into it when it opens and back to where it was when it goes.
    pub fn modal(&mut self, title: &str, width: f32, inside: impl FnOnce(&mut Build)) -> bool {
        self.dialog("dialog", title, width, true, inside)
    }

    fn dialog(
        &mut self,
        role: &'static str,
        title: &str,
        width: f32,
        chrome: bool,
        inside: impl FnOnce(&mut Build),
    ) -> bool {
        let canvas = self.canvas();
        let before = self.ui.focus;
        let layer = El::new()
            .key((role, title))
            .cover()
            .center()
            .role(role)
            .named(title)
            .attr("aria-modal", "true")
            .exit(Move::FADE.over(FAST));
        let mut close = false;
        let response = self.portal(layer, |b| {
            let mut scrim = El::new()
                .key("scrim")
                .cover()
                .sense(sense::CLICK)
                .enter(Move::FADE);
            scrim.look = Look {
                paint: Paint::Glass,
                color: BACKDROP,
                ..Look::NONE
            };
            close |= b.add(scrim).clicked;
            let mut panel = El::column()
                .key("panel")
                .w(width.min(canvas[0] - 32.0))
                .max_h(canvas[1] - 48.0)
                .sense(sense::CLICK)
                .enter(Move::RISE);
            panel.look = Look {
                paint: Paint::Glass,
                color: GLASS_STRONG,
                radius: 24.0,
                border: 1.0,
                border_color: GLASS_BORDER,
                shadow: SHADOW_DIALOG,
            };
            b.with(panel, |b| {
                if !chrome {
                    return inside(b);
                }
                let header = El::row()
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .pad_ltrb(26.0, 20.0, 22.0, 8.0)
                    .fixed();
                b.with(header, |b| {
                    b.add(El::text(title, HEADING, TEXT_STRONG).cut().grow());
                    let icon = b.ui.drawings.named("kit.close").unwrap_or(0);
                    close |= b.button(Button::icon(icon, "Close")).clicked;
                });
                b.scroll(El::column().pad_ltrb(26.0, 8.0, 26.0, 24.0), inside);
            });
        });
        let kept = self.ui.kept.get_mut(&response.id).expect("kept");
        kept.popup = Some(Popup {
            anchor: [0.0; 4],
            side: Side::Cover,
            toggle: None,
            modal: true,
        });
        if response.new {
            kept.restore = before;
            // (Nothing inside asked for the focus: it goes to the dialog's first button.)
            if self.ui.focus == before {
                let first = self.ui.first_focusable(response.id);
                self.ui.focus_on(first);
            }
        }
        close | response.dismissed
    }

    /// A question over everything (`SetupConfirm.svelte`): `title`, what it means, and two buttons. Some(true):
    /// confirmed; Some(false): cancelled (Cancel, the scrim, Escape); None: still open. `danger`: the confirming
    /// button is red.
    pub fn confirm(&mut self, title: &str, message: &str, yes: &str, danger: bool) -> Option<bool> {
        let mut answer = None;
        let closed = self.dialog("alertdialog", title, 420.0, false, |b| {
            b.with(El::column().gap(10.0).pad(24.0), |b| {
                b.add(El::text(title, TITLE, TEXT_STRONG).wrapped());
                b.add(El::text(message, BODY, TEXT_MUTED).wrapped());
                b.with(
                    El::row()
                        .gap(10.0)
                        .justify(JustifyContent::END)
                        .margin(0.0, 10.0, 0.0, 0.0),
                    |b| {
                        if b.button(Button::new("Cancel")).clicked {
                            answer = Some(false);
                        }
                        let tone = if danger {
                            Tone::DangerSolid
                        } else {
                            Tone::Primary
                        };
                        if b.button(Button::new(yes).tone(tone)).clicked {
                            answer = Some(true);
                        }
                    },
                );
            });
        });
        answer.or(closed.then_some(false))
    }

    /// A menu by `anchor`: `entries` are each one's words, icon and whether it can be chosen. Some(Some(i)):
    /// entry `i` was picked; Some(None): it is to close; None: still open.
    pub fn menu(
        &mut self,
        label: &str,
        anchor: [f32; 4],
        side: Side,
        toggle: Option<Id>,
        entries: &[(&str, Option<u32>, bool)],
    ) -> Option<Option<usize>> {
        let mut picked = None;
        let list = El::column()
            .key(("menu", label))
            .pad(4.0)
            .min_w(160.0)
            .role("menu")
            .named(label);
        let closed = self.popup(list, anchor, side, toggle, |b| {
            let mut built = Vec::new();
            for (i, (words, icon, enabled)) in entries.iter().enumerate() {
                let id = b.id_of(i);
                let (hovered, _) = b.held(id);
                let lit = hovered || (b.ui.focus == Some(id) && b.ui.keyboard);
                let mut item = El::row()
                    .key(i)
                    .gap(10.0)
                    .h(34.0)
                    .pad_xy(10.0, 0.0)
                    .bg(if lit && *enabled { HAIRLINE } else { CLEAR }, 8.0)
                    .access(Kind::Button, words)
                    .role("menuitem");
                item = if *enabled {
                    item.sense(sense::CLICK | sense::HOVER | sense::FOCUS | sense::KEYS)
                } else {
                    item.attr("disabled", "").opacity(0.4)
                };
                // (The focus starts on the first entry that can be chosen.)
                if entries.iter().position(|e| e.2) == Some(i) {
                    item = item.autofocus();
                }
                let response = b.with(item, |b| {
                    if let Some(icon) = icon {
                        b.add(El::icon(*icon, 16.0, TEXT_MUTED));
                    }
                    b.add(El::text(words, BODY, TEXT));
                });
                if response.clicked {
                    picked = Some(i);
                }
                built.push((response, *enabled));
            }
            b.menu_keys(&built);
        });
        match (picked, closed) {
            (Some(i), _) => Some(Some(i)),
            (None, true) => Some(None),
            _ => None,
        }
    }

    /// A line that is read out when it changes (`Toasts.svelte`'s entries, a card's status): a dark pill.
    pub fn toast(&mut self, words: &str) -> Response {
        let toast = El::text(words, Style::new(13.0, 550), TEXT_INVERSE)
            .key(words)
            .pad_xy(14.0, 9.0)
            .bg(crate::paint::rgb(0x1d2230, 0.92), RADIUS_PILL)
            .shadow(SHADOW_MD)
            .access(Kind::Box, words)
            .role("status")
            .attr("aria-live", "polite")
            .enter(Move::RISE)
            .exit(Move::FADE);
        self.add(toast)
    }
}

impl Ui {
    /// The first element inside `id` that takes the focus, in paint order.
    pub(crate) fn first_focusable(&self, id: Id) -> Option<Id> {
        fn find(ui: &Ui, node: crate::layout::taffy::NodeId) -> Option<Id> {
            let element = ui.tree.element(node);
            if element.sense & sense::FOCUS != 0 {
                return Some(element.id);
            }
            ui.tree.children(node).into_iter().find_map(|c| find(ui, c))
        }
        find(self, self.kept.get(&id)?.node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_sits_by_its_anchor_and_stays_on_the_canvas() {
        let canvas = [800.0, 600.0];
        let anchor = [100.0, 100.0, 80.0, 30.0];
        // Under it, left edges in line.
        assert_eq!(
            popup_place(anchor, Side::Below, [200.0, 150.0], canvas),
            [100.0, 136.0]
        );
        assert_eq!(
            popup_place(anchor, Side::Right, [200.0, 150.0], canvas),
            [186.0, 100.0]
        );
        // No room under an anchor near the bottom: over it.
        let low = [100.0, 520.0, 80.0, 30.0];
        assert_eq!(
            popup_place(low, Side::Below, [200.0, 150.0], canvas),
            [100.0, 364.0]
        );
        // Near the right edge it is moved along to stay on the canvas.
        let right = [700.0, 100.0, 80.0, 30.0];
        assert_eq!(
            popup_place(right, Side::Below, [200.0, 150.0], canvas),
            [592.0, 136.0]
        );
        // Room on neither side: where asked, kept on the canvas.
        assert_eq!(
            popup_place(anchor, Side::Above, [200.0, 500.0], canvas),
            [100.0, 8.0]
        );
    }
}
