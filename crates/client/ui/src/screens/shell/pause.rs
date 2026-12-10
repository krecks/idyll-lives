//! The pause menu: Resume, Save game (a name first), Load game, Settings, and Quit to main menu
//! (Save and quit, Quit without saving).

use super::{Ask, Overlay, Pause, Shell};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El, Field, MenuItem, Move};
use crate::layout::taffy::AlignItems;
use crate::layout::{Look, Paint, Shadow};
use crate::paint::rgb;
use crate::text::Style;
use client_logic::format::clock;

pub(super) fn pause(b: &mut Build, s: &mut Shell) {
    let layer = El::new()
        .key("pause")
        .cover()
        .center()
        .class("pause")
        .exit(Move::FADE.over(FAST));
    b.with(layer, |b| {
        let mut scrim = El::new().key("scrim").cover().enter(Move::FADE);
        scrim.look = Look {
            paint: Paint::Glass,
            color: BACKDROP,
            ..Look::NONE
        };
        b.add(scrim);
        let mut panel = El::column()
            .key("panel")
            .w(380.0)
            .pad_ltrb(28.0, 30.0, 28.0, 22.0)
            .gap(6.0)
            .role("dialog")
            .named("Pause menu")
            .attr("aria-modal", "true")
            .enter(Move::RISE);
        panel.look = Look {
            paint: Paint::Glass,
            color: rgb(0x161b26, 0.7),
            radius: 26.0,
            border: 1.0,
            border_color: GLASS_DARK_BORDER,
            shadow: Shadow {
                blur: 80.0,
                drop: 30.0,
                alpha: 0.4,
            },
        };
        let view = s.pause.unwrap_or_default();
        b.with(panel, |b| match view {
            Pause::Main => main(b, s),
            Pause::Save => save(b, s),
            Pause::Quit => quit(b, s),
        });
    });
}

const LIGHT: crate::paint::Color = rgb(0xf6f2ea, 1.0);

fn head(b: &mut Build, eyebrow: &str, title: &str, when: Option<&str>) {
    b.add(El::text(
        &eyebrow.to_uppercase(),
        EYEBROW,
        rgb(0xf6f2ea, 0.6),
    ));
    b.add(
        El::text(title, Style::new(26.0, 750), LIGHT)
            .wrapped()
            .access(Kind::Box, title)
            .role("heading")
            .attr("aria-level", "2"),
    );
    if let Some(when) = when {
        b.add(
            El::text(when, Style::new(14.0, 400), rgb(0xf6f2ea, 0.72)).margin(0.0, 0.0, 0.0, 14.0),
        );
    }
}

fn main(b: &mut Build, s: &mut Shell) {
    let when = format!(
        "Day {} · {}",
        s.game.day,
        clock(s.game.minute, s.settings.clock24h)
    );
    head(b, "Paused", &s.game.household.clone(), Some(&when));
    let icon = |b: &Build, name: &str| b.ui.drawings.named(name);
    b.with(El::column().key("nav").gap(4.0).role("navigation"), |b| {
        let mut entries = Vec::new();
        let r = b.menu_item(MenuItem {
            label: "Resume",
            icon: icon(b, "icon.ui.speed1"),
            variant: 1,
            ..MenuItem::default()
        });
        if r.clicked {
            s.pause = None;
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Save game",
            icon: icon(b, "icon.ui.save"),
            index: 1,
            ..MenuItem::default()
        });
        if r.clicked {
            s.save_name = format!("{} · Day {}", s.game.household, s.game.day);
            s.pause = Some(Pause::Save);
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Load game",
            icon: icon(b, "icon.ui.load"),
            index: 2,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Load);
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Settings",
            icon: icon(b, "icon.ui.settings"),
            index: 3,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Settings);
            s.graphics_at_open = Some(s.settings.graphics);
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Controls",
            icon: icon(b, "icon.ui.info"),
            index: 4,
            ..MenuItem::default()
        });
        if r.clicked {
            s.overlay = Some(Overlay::Controls);
        }
        entries.push((r, true));
        let r = b.menu_item(MenuItem {
            label: "Quit to main menu",
            variant: 2,
            index: 5,
            ..MenuItem::default()
        });
        if r.clicked {
            s.pause = Some(Pause::Quit);
        }
        entries.push((r, true));
        b.menu_keys(&entries);
    });
}

fn save(b: &mut Build, s: &mut Shell) {
    head(b, "Save game", "Name this save", None);
    b.with(
        El::column()
            .key("form")
            .gap(6.0)
            .margin(0.0, 14.0, 0.0, 0.0),
        |b| {
            let typed = b.field(
                Field::new("Save name").class("name").max(40).autofocus(),
                &mut s.save_name,
            );
            if typed.cancelled {
                s.pause = Some(Pause::Main);
                return;
            }
            let r = b.menu_item(MenuItem {
                label: if s.busy { "Saving…" } else { "Save" },
                icon: b.ui.drawings.named("icon.ui.save"),
                variant: 1,
                disabled: s.busy,
                ..MenuItem::default()
            });
            if (r.clicked || typed.submitted) && !s.busy {
                let name = s.save_name.trim();
                let name = if name.is_empty() {
                    s.game.household.clone()
                } else {
                    name.to_string()
                };
                s.busy = true;
                s.asks.push(Ask::Save { name, quit: false });
            }
            if b.menu_item(MenuItem {
                label: "Back",
                variant: 2,
                index: 1,
                ..MenuItem::default()
            })
            .clicked
            {
                s.pause = Some(Pause::Main);
            }
        },
    );
}

fn quit(b: &mut Build, s: &mut Shell) {
    head(
        b,
        "Quit to main menu",
        "Leave this game?",
        Some("Progress since your last save will be lost."),
    );
    let icon = |b: &Build, name: &str| b.ui.drawings.named(name);
    b.with(
        El::column()
            .key("nav")
            .gap(4.0)
            .role("navigation")
            .align(AlignItems::STRETCH),
        |b| {
            let mut entries = Vec::new();
            let r = b.menu_item(MenuItem {
                label: "Save and quit",
                icon: icon(b, "icon.ui.save"),
                variant: 1,
                disabled: s.busy,
                ..MenuItem::default()
            });
            if r.clicked && !s.busy {
                if s.save_name.is_empty() {
                    s.save_name = format!("{} · Day {}", s.game.household, s.game.day);
                }
                s.busy = true;
                s.asks.push(Ask::Save {
                    name: s.save_name.clone(),
                    quit: true,
                });
            }
            entries.push((r, !s.busy));
            let r = b.menu_item(MenuItem {
                label: "Quit without saving",
                icon: icon(b, "icon.ui.close"),
                variant: 3,
                index: 1,
                ..MenuItem::default()
            });
            if r.clicked {
                s.asks.push(Ask::Quit);
            }
            entries.push((r, true));
            let r = b.menu_item(MenuItem {
                label: "Cancel",
                variant: 2,
                index: 2,
                ..MenuItem::default()
            });
            if r.clicked {
                s.pause = Some(Pause::Main);
            }
            entries.push((r, true));
            b.menu_keys(&entries);
        },
    );
}
