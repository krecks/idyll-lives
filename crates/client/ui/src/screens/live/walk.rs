//! Walk mode: the crosshair F aims with, the keys, and the typed chat with a resident (the
//! language model answers: `GameControls::answer`, the reply in `Live::talk_reply`).

use super::{Hud, View, first_name};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Field};
use crate::layout::sense;
use crate::layout::taffy::AlignItems;
use crate::text::Style;
use client_logic::game_state::GameMode;

pub(super) fn walk(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let canvas = b.canvas();
    if g.people.walking.is_some() && g.live.mode == GameMode::Live {
        b.add(
            El::new()
                .key("cross")
                .size(6.0, 6.0)
                .absolute(
                    Some(canvas[0] / 2.0 - 3.0),
                    Some(canvas[1] / 2.0 - 3.0),
                    None,
                    None,
                )
                .look(
                    crate::layout::Look::fill([1.0, 1.0, 1.0, 0.9], 3.0)
                        .border(1.0, [0.0, 0.0, 0.0, 0.5]),
                )
                .through(),
        );
        if g.people.talk_with.is_none() {
            const HINTS: [(&str, &str); 5] = [
                ("WASD", "Walk"),
                ("Shift", "Run"),
                ("Drag", "Look"),
                ("F", "Use / Talk"),
                ("Esc", "Leave"),
            ];
            let words = HINTS.map(|(cap, label)| format!("{cap} {}", label.to_lowercase()));
            let w = b.rect(b.id_of("keys")).map_or(440.0, |r| r[2]);
            let mut look = glass();
            look.radius = RADIUS_PILL;
            let bar = El::row()
                .key("keys")
                .gap(12.0)
                .pad_xy(14.0, 7.0)
                .align(AlignItems::CENTER)
                .absolute(Some((canvas[0] - w) / 2.0), None, None, Some(112.0))
                .look(look)
                .through()
                .access(Kind::Box, &format!("Walk controls: {}", words.join(", ")))
                .class("keys glass");
            b.with(bar, |b| {
                for (cap, label) in HINTS {
                    b.with(El::row().key(cap).gap(5.0).align(AlignItems::CENTER), |b| {
                        b.keycap(cap);
                        b.add(El::text(label, Style::new(11.5, 550), TEXT_MUTED));
                    });
                }
            });
        }
    }
    let Some(with) = g.people.talk_with else {
        return;
    };
    let other = first_name(v, Some(with));
    let name = format!("Talk with {other}");
    let w = 420.0_f32.min(canvas[0] - 2.0 * EDGE);
    let chat = El::column()
        .key("chat")
        .w(w)
        .gap(10.0)
        .pad(14.0)
        .absolute(Some((canvas[0] - w) / 2.0), None, None, Some(EDGE + 96.0))
        .look(glass())
        .sense(sense::CLICK)
        .access(Kind::Box, "")
        .role("dialog")
        .named(&name)
        .class("chat glass");
    b.with(chat, |b| {
        b.with(
            El::row().key("head").gap(8.0).align(AlignItems::CENTER),
            |b| {
                b.add(
                    El::text(
                        &format!("Talking with {other}"),
                        Style::new(14.0, 700),
                        TEXT_STRONG,
                    )
                    .grow(),
                );
                if b.button(Button::new("Close")).clicked {
                    h.act(|p| p.open_talk(None));
                }
            },
        );
        b.scroll(
            El::column()
                .key("lines")
                .gap(4.0)
                .max_h(220.0)
                .access(Kind::Box, "")
                .attr("aria-live", "polite")
                .class("lines"),
            |b| {
                for (i, (who, text)) in h.chat.iter().enumerate() {
                    b.add(
                        El::text(&format!("{who}: {text}"), Style::new(13.0, 400), TEXT)
                            .key(i)
                            .wrapped(),
                    );
                }
                if h.waiting.is_some() {
                    b.add(
                        El::text(
                            &format!("{other} is thinking…"),
                            Style::new(13.0, 400),
                            TEXT_MUTED,
                        )
                        .key("thinking"),
                    );
                }
            },
        );
        let mut send = false;
        b.with(El::row().key("form").gap(8.0), |b| {
            b.with(El::new().grow(), |b| {
                let typed = b.field(
                    Field::new("What you say")
                        .placeholder("Say something…")
                        .max(200)
                        .autofocus(),
                    &mut h.words,
                );
                if typed.cancelled {
                    h.act(|p| p.open_talk(None));
                }
                send |= typed.submitted;
            });
            let waiting = h.waiting.is_some();
            send |= b
                .button(Button::new("Say").disabled(waiting || h.words.trim().is_empty()))
                .clicked;
        });
        let said = h.words.trim().to_string();
        if send && !said.is_empty() && h.waiting.is_none() {
            let before = h.chat[h.chat.len().saturating_sub(8)..]
                .iter()
                .map(|(who, text)| format!("{who}: \"{text}\""))
                .collect::<Vec<_>>()
                .join("\n");
            let me = first_name(v, g.people.talk_from);
            h.chat.push((me, said.clone()));
            h.words.clear();
            // (The reply comes as the next of the chat's numbered answers.)
            h.waiting = Some(g.live.talk_reply.0 + 1);
            h.act(move |p| p.answer(&said, &before));
        }
    });
}
