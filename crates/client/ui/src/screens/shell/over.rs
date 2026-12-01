//! What lies over the game: the stream pill (`StreamIndicator.svelte`), the performance overlay
//! (`PerfOverlay.svelte`'s rows) and the toasts (`Toasts.svelte`).

use super::Shell;
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El, Move};
use crate::layout::Motion;
use crate::layout::taffy::{AlignItems, Dimension, JustifyContent};
use crate::paint::rgb;
use crate::text::Style;

/// Shown while files stream in, then "Ready, and kept for next time" for 4 s.
pub(super) fn stream(b: &mut Build, s: &Shell, now: f64) {
    let st = &s.stream;
    let shown = st.total > 0 && (st.active || st.hide_at.is_some_and(|at| now < at));
    if !shown {
        return;
    }
    let percent = (f64::from(st.done) / f64::from(st.total.max(1)) * 100.0).round();
    let words = if st.active {
        if st.label.is_empty() {
            "Loading…".to_string()
        } else {
            st.label.clone()
        }
    } else {
        "Ready, and kept for next time".to_string()
    };
    let canvas = b.canvas();
    // (Centred: the pill's own width is known from its last layout.)
    let width = b.rect(b.id_of("stream")).map_or(220.0, |r| r[2]);
    let pill = El::row()
        .key("stream")
        .gap(8.0)
        .pad_ltrb(12.0, 7.0, 12.0, 8.0)
        .align(AlignItems::CENTER)
        .absolute(
            Some((canvas[0] - width) / 2.0),
            None,
            None,
            Some(EDGE + 42.0),
        )
        .bg(rgb(0x1d2230, 0.72), RADIUS_PILL)
        .shadow(SHADOW_SM)
        .through()
        // (Its words and percent as the TS's `role=status` reads them.)
        .access(Kind::Box, &format!("{words} {percent}%"))
        .role("status")
        .class("stream")
        .tip("Models and textures stream in while you play and stay cached for next time")
        .enter(Move::FADE);
    b.with(pill, |b| {
        let mut dot = El::new().size(6.0, 6.0).fixed();
        dot = if st.active {
            dot.bg(rgb(0x8fb7ff, 1.0), 3.0).motion(Motion::Pulse {
                period: 1200.0,
                from: 1.0,
                to: 0.35,
            })
        } else {
            dot.bg(rgb(0x8fe0a8, 1.0), 3.0)
        };
        b.add(dot);
        b.add(El::text(&words, Style::new(11.0, 550), TEXT_INVERSE));
        b.add(
            El::text(
                &format!("{percent}%"),
                Style::new(11.0, 550),
                rgb(0xffffff, 0.85),
            )
            .tabular(),
        );
        // A hairline under the pill: how much of the plan is cached (the TS's `.bar`; drawn at once, not eased).
        b.with(
            El::new()
                .absolute(Some(12.0), None, Some(12.0), Some(3.0))
                .h(1.0)
                .bg(rgb(0xffffff, 0.18), 1.0)
                .clip()
                .through(),
            |b| {
                b.add(
                    El::new()
                        .h(1.0)
                        .style(|s| s.size.width = Dimension::percent(percent as f32 / 100.0))
                        .bg(rgb(0x8fb7ff, 1.0), 0.0),
                );
            },
        );
    });
}

/// The performance overlay: rows of a label and its value, top right.
pub(super) fn perf(b: &mut Build, rows: &[(String, String)]) {
    let panel = El::column()
        .key("perf")
        .w(300.0)
        .gap(2.0)
        .pad(12.0)
        .absolute(None, Some(EDGE + 56.0), Some(EDGE), None)
        .look(glass())
        .through()
        .class("perf");
    b.with(panel, |b| {
        for (i, (label, value)) in rows.iter().enumerate() {
            if value.is_empty() {
                b.add(
                    El::text(&label.to_uppercase(), EYEBROW, TEXT_MUTED)
                        .key(i)
                        .margin(0.0, 6.0, 0.0, 2.0),
                );
                continue;
            }
            b.with(
                El::row()
                    .key(i)
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .gap(8.0),
                |b| {
                    b.add(El::text(label, Style::new(11.5, 500), TEXT_MUTED));
                    b.add(El::text(value, Style::new(11.5, 650), TEXT).tabular().cut());
                },
            );
        }
    });
}

/// The toasts, newest last, at the bottom; gone when their time is up.
pub(super) fn toasts(b: &mut Build, s: &mut Shell, now: f64) {
    s.toasts.retain(|t| t.until > now);
    if s.toasts.is_empty() {
        return;
    }
    let toasts = s.toasts.clone();
    b.with(
        El::column()
            .key("toasts")
            .cover()
            .through()
            .pad(EDGE)
            .gap(8.0)
            .justify(JustifyContent::END)
            .align(AlignItems::CENTER),
        |b| {
            for t in &toasts {
                b.with(El::new().key(t.id), |b| {
                    b.toast(&t.text);
                });
            }
        },
    );
}
