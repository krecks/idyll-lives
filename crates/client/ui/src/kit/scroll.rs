//! Scrolling and lists.
//!
//! - `scroll`: a box whose content is cut at its edges and moved by the wheel (the browser's deltas as they come,
//!   a trackpad's momentum with them), by its bar, and by the focus going to something out of view. Scrolling
//!   moves places; nothing is laid out again.
//! - `rows`: a scroll area of `count` rows of one height where only the rows near the window are built (within
//!   160 pixels of it): the catalog, the job board, a long settings page.
//! - `reorder`: rows that are put in another order by dragging one by its grip, or by the arrow keys on the grip.

use super::build::{Build, Response};
use super::el::El;
use super::key;
use super::theme::*;
use crate::a11y::Kind;
use crate::layout::sense;
use crate::layout::taffy::Overflow;

/// Rows this far outside the window are built too.
const AHEAD: f32 = 160.0;

/// The rows of `count` to build for a window `height` high scrolled by `scroll`, rows `row` high: from, to
/// (exclusive).
pub fn window(count: usize, row: f32, scroll: f32, height: f32) -> (usize, usize) {
    if row <= 0.0 {
        return (0, count);
    }
    let from = ((scroll - AHEAD) / row).floor().max(0.0) as usize;
    let to = ((scroll + height + AHEAD) / row).ceil().max(0.0) as usize;
    (from.min(count), to.min(count))
}

impl Build<'_> {
    /// A scroll area: `el` (a column) with what `inside` builds, cut at its edges.
    pub fn scroll(&mut self, el: El, inside: impl FnOnce(&mut Build)) -> Response {
        let mut el = el.clip().sense(sense::WHEEL).grow();
        el.style.overflow.y = Overflow::Scroll;
        self.with(el, inside)
    }

    /// A horizontal scroll area: `el` (a row) cut at its edges and scrolled sideways.
    pub fn scroll_x(&mut self, el: El, inside: impl FnOnce(&mut Build)) -> Response {
        let mut el = el.clip().sense(sense::WHEEL).min_w(0.0);
        el.style.overflow.x = Overflow::Scroll;
        self.with(el, inside)
    }

    /// A scroll area of `count` rows, each `row` pixels high, of which only those near the window are built:
    /// `build(b, index)` says a row (inside a box of the row's height).
    pub fn rows(
        &mut self,
        el: El,
        count: usize,
        row: f32,
        mut build: impl FnMut(&mut Build, usize),
    ) -> Response {
        let mut el = el.clip().sense(sense::WHEEL).grow();
        el.style.overflow.y = Overflow::Scroll;
        el.style.flex_direction = crate::layout::taffy::FlexDirection::Column;
        let response = self.open(el);
        let node = self.ui.kept.get_mut(&response.id).map(|k| {
            k.rows = true;
            k.node
        });
        let scroll = node.map_or(0.0, |n| self.ui.tree.element(n).scroll[1]);
        // (Before the first layout the canvas' height stands in for the window's.)
        let height = response.rect.map_or(self.canvas()[1], |r| r[3]);
        let (from, to) = window(count, row, scroll, height);
        self.add(El::new().key("before").h(from as f32 * row).fixed());
        for index in from..to {
            self.with(El::new().key(index).h(row).w_full().fixed(), |b| {
                build(b, index)
            });
        }
        self.add(El::new().key("after").h((count - to) as f32 * row).fixed());
        self.close();
        response
    }

    /// Rows that can be put in another order: `names` name them (each must be its row's own: it is its key),
    /// `row` is their height, `build(b, index)` says the rest of a row after its grip. Dragging a grip moves its
    /// row with the pointer, the others making room; ↑ and ↓ on a grip move its row by one. Some((from, to)) when
    /// a row was dropped at another place.
    pub fn reorder(
        &mut self,
        el: El,
        names: &[&str],
        row: f32,
        mut build: impl FnMut(&mut Build, usize),
    ) -> Option<(usize, usize)> {
        let count = names.len();
        let mut moved = None;
        let grip = self.ui.drawings.named("kit.grip");
        self.with(el, |b| {
            // The row that is held, and the place it would drop at.
            let held = (0..count).find_map(|i| {
                let id = super::build::id_under(
                    b.id_of(key(("row", names[i]))),
                    key(("grip", names[i])),
                );
                let press = b.ui.press.filter(|p| p.id == id && p.moved)?;
                let by = b.pointer()[1] - press.at[1];
                let to = (i as f32 + by / row).round().clamp(0.0, count as f32 - 1.0) as usize;
                Some((i, to, by))
            });
            for (i, name) in names.iter().enumerate() {
                // (A row between the held one's place and where it would drop makes room.)
                let aside = match held {
                    Some((from, to, _)) if from < i && i <= to => -row,
                    Some((from, to, _)) if to <= i && i < from => row,
                    _ => 0.0,
                };
                let own = key(("row", name));
                let id = b.id_of(own);
                let lifted = held.filter(|h| h.0 == i).map(|h| h.2);
                let shift = lifted.unwrap_or_else(|| b.tween_of(id, "aside", aside, FAST));
                let mut line = El::row()
                    .key(own)
                    .h(row)
                    .w_full()
                    .fixed()
                    .gap(8.0)
                    .shift(0.0, shift);
                if lifted.is_some() {
                    line = line.bg(SURFACE, RADIUS_SM).shadow(SHADOW_MD);
                }
                b.with(line, |b| {
                    let mut handle = El::new()
                        .key(key(("grip", name)))
                        .size(24.0, 24.0)
                        .fixed()
                        .center()
                        .radius(6.0)
                        .access(Kind::Button, "")
                        .named(&format!("Move {name}"))
                        .class("grip")
                        .sense(
                            sense::CLICK | sense::DRAG | sense::HOVER | sense::FOCUS | sense::KEYS,
                        );
                    if b.held(b.id_of(key(("grip", name)))).0 {
                        handle = handle.bg(HAIRLINE, 6.0);
                    }
                    let response = b.with(handle, |b| {
                        if let Some(grip) = grip {
                            b.add(El::icon(grip, 16.0, TEXT_MUTED));
                        }
                    });
                    if let Some(by) = response.dropped {
                        let to = (i as f32 + by[1] / row)
                            .round()
                            .clamp(0.0, count as f32 - 1.0)
                            as usize;
                        moved = Some((i, to));
                    }
                    match response.key.as_deref() {
                        Some("ArrowUp") if i > 0 => moved = Some((i, i - 1)),
                        Some("ArrowDown") if i + 1 < count => moved = Some((i, i + 1)),
                        _ => {}
                    }
                    build(b, i);
                });
            }
        });
        moved.filter(|(from, to)| from != to)
    }
}

#[cfg(test)]
mod tests {
    use super::window;

    #[test]
    fn only_the_rows_near_the_window_are_built() {
        // 1,000 rows of 40 in a window of 400: at the top the first 14 (400 + 160 ahead), no more.
        assert_eq!(window(1000, 40.0, 0.0, 400.0), (0, 14));
        // Scrolled to row 100: 4 rows before it, 14 after.
        assert_eq!(window(1000, 40.0, 4000.0, 400.0), (96, 114));
        // At the end, and with fewer rows than the window holds.
        assert_eq!(window(1000, 40.0, 39_600.0, 400.0), (986, 1000));
        assert_eq!(window(3, 40.0, 0.0, 400.0), (0, 3));
        assert_eq!(window(0, 40.0, 0.0, 400.0), (0, 0));
    }
}
