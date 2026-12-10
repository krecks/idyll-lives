//! The making panel over the view and step 1's Shape panel.

use super::*;

/// The making panel over the view: its title, a bar, each part ticked off or under way.
pub(super) fn making(b: &mut Build, m: &Making) {
    let done = m.steps.iter().filter(|(k, _)| m.done.contains(k)).count();
    let share = done as f32 / m.steps.len().max(1) as f32;
    let current = m
        .steps
        .iter()
        .find(|(k, _)| !m.done.contains(k))
        .map(|(k, _)| *k);
    let wrap = El::row()
        .key("making-wrap")
        .cover()
        .justify(JustifyContent::CENTER)
        .align(AlignItems::CENTER)
        .through();
    b.with(wrap, |b| {
        let el = El::column()
            .key("making")
            // (`width: 320px; padding: 20px 24px; gap: 12px` inside the glass' 1 px border.)
            .w(320.0)
            .pad_xy(25.0, 21.0)
            .gap(12.0)
            .look(glass_menu())
            .role("status")
            .attr("aria-live", "polite")
            .named(&m.title)
            .class("making menu-glass")
            .enter(Move::FADE.over(FAST));
        b.with(el, |b| {
            b.add(
                El::text(&m.title.to_uppercase(), EYEBROW, EYEBROW_INK)
                    .key(("title", m.title.as_str()))
                    .class("eyebrow"),
            );
            b.with(
                El::new()
                    .key("bar")
                    .h(6.0)
                    .w_full()
                    .bg(rgb(0x121826, 0.12), 3.0)
                    .clip()
                    .class("bar"),
                |b| {
                    b.add(
                        El::new()
                            .key("fill")
                            .h(6.0)
                            .style(|st| st.size.width = Dimension::percent(share))
                            .bg(ACCENT, 3.0),
                    );
                },
            );
            b.with(El::column().key("list").gap(6.0).role("list"), |b| {
                for (k, label) in &m.steps {
                    let (is_done, now) = (m.done.contains(k), current == Some(*k));
                    let class = if is_done {
                        "done"
                    } else if now {
                        "now"
                    } else {
                        "next"
                    };
                    let row = El::row()
                        .key(*k)
                        .gap(8.0)
                        .align(AlignItems::CENTER)
                        .role("listitem")
                        .class(class);
                    b.with(row, |b| {
                        b.with(
                            El::new().key("mark").size(16.0, 14.0).fixed().center(),
                            |b| {
                                if is_done {
                                    // (A drawing: the shipped face has no "✓".)
                                    if let Some(tick) = b.ui.drawings.named("setup.tick") {
                                        b.add(El::icon(tick, 14.0, GOOD).key("tick"));
                                    }
                                } else if now {
                                    b.spinner(12.0);
                                }
                            },
                        );
                        let ink = if is_done || now {
                            TEXT_STRONG
                        } else {
                            TEXT_MUTED
                        };
                        b.add(El::text(label, Style::new(13.0, 600), ink).key("label"));
                    });
                }
            });
        });
    });
}

/// Step 1's Shape panel: the brushes (`LandPalette`, `screens::editor::land`) and the keys' line; "Surveying the land…"
/// until the land is.
pub(super) fn shape_panel(b: &mut Build, s: &mut Setup) {
    use crate::screens::editor::land::{Palette, PaletteAsk, palette};
    let el = El::column()
        .key("shape")
        .gap(12.0)
        .pad_ltrb(PAD, 4.0, PAD, 16.0)
        .class("shape");
    b.with(el, |b| {
        if !s.shape.ready {
            let status = El::row()
                .key("surveying")
                .gap(10.0)
                .margin(0.0, 18.0, 0.0, 18.0)
                .align(AlignItems::CENTER)
                .role("status")
                .class("surveying");
            b.with(status, |b| {
                b.spinner(16.0);
                let words = if s.making.is_some() {
                    "Making the land…"
                } else {
                    "Surveying the land…"
                };
                b.add(El::text(words, Style::new(13.0, 600), TEXT_STRONG).key("words"));
            });
            return;
        }
        let mut p = Palette {
            brush: s.shape.brush,
            can_undo: s.shape.can_undo,
            can_redo: s.shape.can_redo,
            can_reset: s.shape.can_reset,
            hint: s.shape.hint.as_deref(),
            confirming: s.shape.confirming,
            row: false,
            undo_redo: true,
        };
        let asked = palette(b, &mut p);
        s.shape.confirming = p.confirming;
        s.asks.extend(asked.into_iter().map(|a| match a {
            PaletteAsk::Brush(brush) => {
                s.shape.brush = brush;
                Ask::Brush(brush)
            }
            PaletteAsk::Undo => Ask::LandUndo,
            PaletteAsk::Redo => Ask::LandRedo,
            PaletteAsk::Reset => Ask::LandReset,
        }));
        // The keys' line (`.keys`).
        let keys = El::row()
            .key("keys")
            .wrap()
            .align(AlignItems::CENTER)
            .class("keys");
        b.with(keys, |b| {
            let style = Style::new(11.5, 400);
            let strong = Style::new(11.5, 650);
            // (Word by word, so the line wraps between words.)
            let words = [
                ("Left", true),
                ("paints", false),
                ("·", false),
                ("right", true),
                ("turns", false),
                ("·", false),
                ("middle", true),
                ("or", false),
                ("Space", false),
                ("pans", false),
                ("·", false),
                ("wheel", false),
                ("zooms", false),
            ];
            let space = b.ui.text.shape(" ", style, None, Flow::Line).width;
            for (k, (word, bold)) in words.into_iter().enumerate() {
                let gap = if k + 1 < words.len() { space } else { 0.0 };
                if word == "Space" {
                    let kbd = El::row()
                        .key(k)
                        .pad_xy(5.0, 0.0)
                        .margin(0.0, 0.0, gap, 0.0)
                        .bg(HAIRLINE, 4.0)
                        .class("kbd");
                    b.with(kbd, |b| {
                        b.add(El::text(word, Style::new(11.0, 400), TEXT_MUTED).leading(1.5));
                    });
                    continue;
                }
                let el = if bold {
                    El::text(word, strong, TEXT)
                } else {
                    El::text(word, style, TEXT_MUTED)
                };
                b.add(el.key(k).leading(1.5).margin(0.0, 0.0, gap, 0.0));
            }
        });
    });
}
