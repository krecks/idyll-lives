//! The loading screen (`LoadingScreen.svelte`): the backdrop, the game's name, what is loading and a bar that never
//! runs backwards; after 30 s a way back to the menu. A game that would not start says why, with the way back.

use super::{Ask, SLOW_MS, Shell};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Move};
use crate::layout::taffy::AlignItems;
use crate::text::Style;

pub(super) fn loading(b: &mut Build, s: &mut Shell, now: f64) {
    let shown = s.progress.clamp(0.0, 1.0);
    let percent = (shown * 100.0).round();
    let layer = El::new()
        .key("loading")
        .cover()
        .center()
        .class("loading")
        .exit(Move::FADE.over(LEAVE))
        .access(Kind::Box, "")
        .role("progressbar")
        .attr("aria-valuemin", "0")
        .attr("aria-valuemax", "100")
        .attr("aria-valuenow", percent.to_string())
        .attr("aria-valuetext", s.progress_label.clone());
    b.with(layer, |b| {
        super::menu::backdrop(b, s);
        let card = El::column()
            .key("card")
            .w(360.0)
            .pad_ltrb(36.0, 32.0, 36.0, 28.0)
            .gap(14.0)
            .align(AlignItems::CENTER)
            .look(glass())
            .enter(Move {
                opacity: 0.0,
                shift: [0.0, 10.0],
                ms: LEAVE,
                delay: 0.0,
            });
        b.with(card, |b| {
            b.add(El::text("Idyll Lives", Style::new(26.0, 750), TEXT_STRONG));
            if let Some((title, why)) = s.failed.clone() {
                b.add(
                    El::text(&title, TITLE, TEXT_STRONG)
                        .wrapped()
                        .access(Kind::Box, &title)
                        .role("alert"),
                );
                b.add(
                    El::text(
                        &why,
                        Style {
                            weight: 500,
                            ..SMALL
                        },
                        BAD,
                    )
                    .wrapped()
                    .access(Kind::Box, &why)
                    .class("error"),
                );
                if b.button(Button::new("Back to menu")).clicked {
                    s.asks.push(Ask::Back);
                }
                return;
            }
            let fill = b.tween("fill", shown, LEAVE);
            b.with(
                El::row()
                    .w_full()
                    .h(6.0)
                    .bg(ACCENT_SOFT, RADIUS_PILL)
                    .clip(),
                |b| {
                    b.add(El::new().h_full().w(fill * 288.0).bg(ACCENT, RADIUS_PILL));
                },
            );
            let label = format!("{}{}", s.progress_label, if shown < 1.0 { "…" } else { "" });
            b.add(
                El::text(&label, Style::new(13.0, 400), TEXT_MUTED)
                    .tabular()
                    .class("label"),
            );
            if now - s.loading_since > SLOW_MS && shown < 1.0 {
                b.add(El::text(
                    "This is taking a while.",
                    Style::new(13.0, 400),
                    TEXT_MUTED,
                ));
                if b.button(Button::new("Back to menu")).clicked {
                    s.asks.push(Ask::Back);
                }
            }
        });
    });
}
