//! Load game (`LoadGame.svelte`): the saves kept in this browser, newest first, each to load, export or delete
//! (asked first); a save file imported.

use super::{Ask, Screen, Shell};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Tone};
use crate::layout::taffy::AlignItems;
use crate::layout::{Look, Paint};
use crate::paint::rgb;
use crate::text::Style;
use client_logic::format::clock;

pub(super) fn load(b: &mut Build, s: &mut Shell) {
    if s.screen == Screen::Game {
        notice(
            b,
            "Loading replaces the current game. Unsaved progress will be lost.",
            false,
        );
    }
    if !s.load_error.is_empty() {
        let error = s.load_error.clone();
        notice(b, &error, true);
    }
    match &s.saves {
        None => empty(b, "Loading saves…"),
        Some(saves) if saves.is_empty() => empty(
            b,
            "No saved games yet. Saves appear here after you save from the pause menu, or after an autosave.",
        ),
        Some(saves) => {
            let saves = saves.clone();
            b.with(El::column().key("list").gap(8.0).role("list"), |b| {
                for save in &saves {
                    row(b, s, save);
                }
            });
        }
    }
    b.with(
        El::row()
            .key("files")
            .gap(12.0)
            .align(AlignItems::CENTER)
            .margin(0.0, 16.0, 0.0, 0.0),
        |b| {
            b.add(
                El::text(
                    "Saves are kept in this browser. Export one to keep a copy, or to play it in another browser.",
                    SMALL,
                    TEXT_MUTED,
                )
                .wrapped()
                .grow(),
            );
            let label = if s.importing { "Importing…" } else { "Import a save…" };
            let r = b.button(Button::new(label).tone(Tone::Ghost).disabled(s.importing));
            if r.clicked && !s.importing {
                s.load_error.clear();
                s.asks.push(Ask::Import);
            }
        },
    );
}

fn notice(b: &mut Build, words: &str, bad: bool) {
    let (ink, fill) = if bad {
        (rgb(0xb3412f, 1.0), rgb(0xec6a5c, 0.12))
    } else {
        (rgb(0x7a5a12, 1.0), rgb(0xf0b54a, 0.16))
    };
    b.add(
        El::text(words, Style::new(13.0, 550), ink)
            .key(words)
            .wrapped()
            .pad_xy(12.0, 8.0)
            .margin(0.0, 0.0, 0.0, 10.0)
            .bg(fill, RADIUS_SM)
            .access(Kind::Box, words)
            .class(if bad { "notice bad" } else { "notice" }),
    );
}

fn empty(b: &mut Build, words: &str) {
    b.add(
        El::text(words, BODY, TEXT_MUTED)
            .key("empty")
            .wrapped()
            .pad_xy(0.0, 24.0)
            .access(Kind::Box, words)
            .class("empty"),
    );
}

fn row(b: &mut Build, s: &mut Shell, save: &client_base::saves_rules::SaveMeta) {
    let thumb = s.thumbs.get(&save.id).copied().filter(|t| t.0 != 0);
    let el = El::row()
        .key(save.id.as_str())
        .gap(12.0)
        .pad(10.0)
        .align(AlignItems::CENTER)
        .bg(SURFACE, RADIUS_MD)
        .border(1.0, HAIRLINE)
        .role("listitem")
        .attr("data-save", save.id.clone());
    let when = format!(
        "Day {} · {} · saved {}",
        save.day,
        clock(save.minute, s.settings.clock24h),
        super::ago(s, save.saved_at)
    );
    let refused = save.too_new_for.as_deref() == Some(super::APP_VERSION);
    let failed = save.failed_in.is_some();
    b.with(el, |b| {
        let mut picture = El::new().size(84.0, 54.0).fixed();
        picture.look = match thumb {
            Some((image, _, _)) => Look {
                paint: Paint::Image {
                    id: image,
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
                color: [1.0; 4],
                radius: 10.0,
                ..Look::NONE
            },
            None => Look::fill(SURFACE_MUTED, 10.0),
        };
        b.add(picture);
        b.with(El::column().grow().gap(2.0).min_w(0.0), |b| {
            b.add(El::text(&save.name, STRONG, TEXT_STRONG).cut());
            b.add(El::text(&save.members.join(", "), SMALL, TEXT).cut());
            b.add(El::text(&when, SMALL, TEXT_MUTED).cut());
            if refused || failed {
                let why = if failed {
                    "This version couldn't open it last time"
                } else {
                    "Needs a newer version of Idyll Lives"
                };
                b.add(El::text(why, Style::new(12.0, 600), rgb(0xb3412f, 1.0)).cut());
            }
        });
        b.with(El::row().gap(6.0).align(AlignItems::CENTER), |b| {
            if s.confirm_delete.as_deref() == Some(save.id.as_str()) {
                if b.button(Button::new("Delete").tone(Tone::DangerSolid))
                    .clicked
                {
                    s.confirm_delete = None;
                    s.asks.push(Ask::Delete(save.id.clone()));
                }
                if b.button(Button::new("Keep").tone(Tone::Ghost)).clicked {
                    s.confirm_delete = None;
                }
            } else {
                let trash = b.ui.drawings.named("icon.ui.trash").unwrap_or(0);
                let name = format!("Delete {}", save.name);
                if b.button(Button::icon(trash, &name).tone(Tone::Ghost))
                    .clicked
                {
                    s.confirm_delete = Some(save.id.clone());
                }
                let export = Button::new("Export")
                    .tone(Tone::Ghost)
                    .tip("Download this save as a file");
                if b.button(export).clicked {
                    s.load_error.clear();
                    s.asks.push(Ask::Export(save.id.clone()));
                }
                if b.button(Button::new("Load").primary().disabled(refused))
                    .clicked
                    && !refused
                {
                    s.asks.push(Ask::Open(save.id.clone()));
                }
            }
        });
    });
}
