//! The top bar: clean floating islands of glass with the game between them. Household & mode on the left;
//! clock & speed centred; gameplay tools & funds beside a dedicated camera/view island on the right.

use super::{Hud, View, tool};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, Dimension};
use crate::layout::{Look, Paint};
use crate::paint::rgb;
use crate::text::Style;
use client_base::render_types::WallMode;
use client_logic::format::WEEKDAYS;
use client_logic::game_state::{BuildTab, GameMode, next_wall_mode};
use client_logic::speed::SUPER_SPEED;
use client_logic::town_small::day_bar;

/// The speeds' buttons: their speed, icon and words (the words before " (" are the day bar's).
const SPEEDS: [(f64, &str, &str); 5] = [
    (0.0, "icon.ui.pause", "Pause (Space)"),
    (1.0, "icon.ui.speed1", "Normal speed (1)"),
    (2.0, "icon.ui.speed2", "Fast (2)"),
    (3.0, "icon.ui.speed3", "Faster (3)"),
    (
        SUPER_SPEED,
        "icon.ui.speed4",
        "Super speed (4): up to 30×, and up to 60× while everyone at home sleeps or is out",
    ),
];

/// The switch's modes: the game mode, whether it is Build's Land tab, icon, label and tip.
const MODES: [(GameMode, bool, &str, &str, &str); 3] = [
    (
        GameMode::Live,
        false,
        "icon.ui.live",
        "Live",
        "Live (L): the household and the world, in motion",
    ),
    (
        GameMode::Build,
        false,
        "icon.ui.build",
        "Build",
        "Build (B): furnish, build, and see how the home is doing",
    ),
    (
        GameMode::Build,
        true,
        "build.land",
        "Land",
        "Land (G): shape the world: raise and lower the ground, make ponds and rivers, plant woods, raise mountains",
    ),
];

/// One island of the bar: 44 px of frosted glass.
fn zone(key: &str) -> El {
    let mut look = glass();
    look.radius = RADIUS_MD;
    El::row()
        .key(key)
        .gap(4.0)
        .h(44.0)
        .pad_xy(5.0, 0.0)
        .align(AlignItems::CENTER)
        .look(look)
        .sense(sense::CLICK)
}

pub(super) fn top_bar(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let live = g.live.mode == GameMode::Live;
    let canvas = b.canvas();
    b.with(
        El::new()
            .key("bar")
            .absolute(Some(0.0), Some(0.0), Some(0.0), None)
            .h(44.0 + EDGE)
            .through()
            .access(Kind::Box, "")
            .role("banner")
            .class(if live { "bar live" } else { "bar" }),
        |_| {},
    );
    // Left: the household and the mode.
    b.with(
        zone("left").absolute(Some(EDGE), Some(EDGE), None, None),
        |b| {
            let brand = if g.people.household.is_empty() {
                "Idyll Lives".to_string()
            } else {
                g.people.household.clone()
            };
            b.add(
                El::text(&brand, Style::new(15.0, 700), TEXT_STRONG)
                    .max_w(150.0)
                    .cut()
                    .pad_ltrb(8.0, 0.0, 6.0, 0.0)
                    .access(Kind::Box, &brand)
                    .class("brand"),
            );
            modes(b, h, v);
        },
    );
    // Right: view/camera controls on the far right, household tools & funds beside them.
    let view_w = b.rect(b.id_of("viewzone")).map_or(140.0, |r| r[2]);
    let right_offset = EDGE + view_w + 8.0;
    // The middle: the clock, centred on the screen (it moves aside rather than slip under either side).
    let width = b.rect(b.id_of("clockzone")).map_or(260.0, |r| r[2]);
    let left_end = b.rect(b.id_of("left")).map_or(0.0, |r| r[0] + r[2]);
    let right_start = b
        .rect(b.id_of("right"))
        .map_or(canvas[0] - right_offset - 120.0, |r| r[0]);
    let max_x = (right_start - GAP - width).max(left_end + GAP);
    let x = ((canvas[0] - width) / 2.0).min(max_x).max(left_end + GAP);
    b.with(
        zone("clockzone").absolute(Some(x), Some(EDGE), None, None),
        |b| clock_zone(b, h, v),
    );
    b.with(
        zone("right").absolute(None, Some(EDGE), Some(right_offset), None),
        |b| right_gameplay(b, h, v),
    );
    b.with(
        zone("viewzone").absolute(None, Some(EDGE), Some(EDGE), None),
        |b| right_view(b, h, v),
    );
}

fn modes(b: &mut Build, h: &mut Hud, v: &View) {
    let mode = v.game.live.mode;
    let on_land = v.game.build.build_tab == BuildTab::Land;
    let current = (mode, mode == GameMode::Build && on_land);
    let group = El::row()
        .key("modes")
        .gap(2.0)
        .pad(3.0)
        .bg(HAIRLINE, RADIUS_SM)
        .access(Kind::Box, "")
        .role("tablist")
        .named("Mode")
        .class("segmented modes");
    b.with(group, |b| {
        for (m, land, icon, label, title) in MODES {
            let on = (m, land) == current;
            let id = b.id_of(label);
            let (hovered, _) = b.held(id);
            let fill = if !on {
                CLEAR
            } else if land {
                LAND
            } else if m == GameMode::Build {
                BUILD
            } else {
                ACCENT
            };
            let ink = if on {
                TEXT_INVERSE
            } else if hovered {
                TEXT_STRONG
            } else {
                TEXT_MUTED
            };
            let el = El::row()
                .key(label)
                .gap(6.0)
                .h(30.0)
                .pad_xy(11.0, 0.0)
                .align(AlignItems::CENTER)
                .bg(fill, RADIUS_SM - 3.0)
                .access(Kind::Button, label)
                .role("tab")
                .attr("aria-selected", on.to_string())
                .class(if on { "active" } else { "" })
                .tip(title)
                .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
            let drawing = b.ui.drawings.named(icon);
            let r = b.with(el, |b| {
                if let Some(d) = drawing {
                    b.add(El::icon(d, 15.0, ink));
                }
                b.add(El::text(label, Style::new(13.0, 650), ink));
            });
            if r.clicked {
                // Land is Build's Land tab; Build from it (or into a Build left on Land) is the tab before.
                h.act(move |p| match m {
                    _ if land => p.set_build_tab(BuildTab::Land),
                    GameMode::Build => p.open_build(),
                    _ => p.set_mode(m),
                });
            }
        }
    });
}

fn clock_zone(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let live = g.live.mode == GameMode::Live;
    let day = day_bar(g.clock.minute);
    let speed_label = if live {
        SPEEDS
            .iter()
            .find(|s| s.0 == g.clock.speed)
            .map_or("", |s| s.2.split(" (").next().unwrap_or(""))
    } else {
        "Paused"
    };
    let title = format!(
        "{} · sunrise {}, sunset {} · {speed_label}",
        if day.day { "Day" } else { "Night" },
        v.time(day.sunrise),
        v.time(day.sunset)
    );
    let weekday = WEEKDAYS
        .get(g.clock.weekday as usize)
        .copied()
        .unwrap_or("");
    let date = format!("{weekday} · Day {}", g.clock.day);
    if !live {
        // Slim, calm Build-mode time indicator; clicking resumes Live mode.
        let time = v.time(g.clock.minute);
        let r = b.with(
            El::row()
                .key("paused")
                .gap(8.0)
                .h(32.0)
                .pad_xy(10.0, 0.0)
                .align(AlignItems::CENTER)
                .tip("Time stands still while you build. Click or press L to return to Live.")
                .sense(sense::CLICK | sense::HOVER | sense::FOCUS)
                .access(Kind::Button, "Resume Live mode")
                .class("paused"),
            |b| {
                b.add(
                    El::text(&date, Style::new(12.0, 600), TEXT_MUTED)
                        .tabular()
                        .access(Kind::Box, &date)
                        .class("day tabular"),
                );
                b.add(
                    El::text(&time, Style::new(13.5, 700), TEXT_STRONG)
                        .tabular()
                        .access(Kind::Box, &time)
                        .class("clock tabular"),
                );
                b.with(
                    El::row()
                        .gap(5.0)
                        .h(22.0)
                        .pad_xy(8.0, 0.0)
                        .align(AlignItems::CENTER)
                        .bg(BUILD_SOFT, RADIUS_PILL),
                    |b| {
                        b.add(El::new().size(6.0, 6.0).fixed().bg(BUILD, 3.0));
                        b.add(El::text("Paused", Style::new(11.5, 650), BUILD));
                    },
                );
            },
        );
        if r.clicked {
            h.act(|p| p.set_mode(GameMode::Live));
        }
        return;
    }
    // The day bar along the island's foot: sunrise to sunset, the day gone by filled; greyed when time stands.
    let still = g.clock.speed == 0.0;
    b.with(
        El::new()
            .key("daybar")
            .absolute(Some(12.0), None, Some(12.0), Some(3.0))
            .h(3.0)
            .bg(HAIRLINE, 2.0)
            .clip()
            .through(),
        |b| {
            let mut fill = El::new()
                .h(3.0)
                .style(|s| s.size.width = Dimension::percent(day.share as f32));
            fill.look = if !day.day {
                Look::fill(rgb(0x5b7cfa, 0.35), 2.0)
            } else {
                Look {
                    paint: Paint::Linear {
                        angle: 90.0,
                        to: rgb(0xf2a15a, 1.0),
                    },
                    color: rgb(0xf2b366, 1.0),
                    radius: 2.0,
                    ..Look::NONE
                }
            };
            if still {
                fill = fill.opacity(0.45);
            }
            b.add(fill);
        },
    );
    b.with(
        El::column()
            .key("time")
            .min_w(96.0)
            .pad_ltrb(8.0, 0.0, 6.0, 0.0)
            .tip(&title)
            .sense(sense::HOVER)
            .access(Kind::Box, "")
            .class("time"),
        |b| {
            b.add(
                El::text(&date.to_uppercase(), Style::new(10.0, 650), TEXT_MUTED)
                    .tabular()
                    .leading(1.1)
                    .access(Kind::Box, &date)
                    .class("day tabular"),
            );
            b.add(
                El::text(&v.time(g.clock.minute), Style::new(16.5, 700), TEXT_STRONG)
                    .tabular()
                    .leading(1.1)
                    .access(Kind::Box, &v.time(g.clock.minute))
                    .class("clock tabular"),
            );
        },
    );
    let group = El::row()
        .key("speeds")
        .gap(2.0)
        .pad(3.0)
        .margin(4.0, 0.0, 0.0, 0.0)
        .bg(HAIRLINE, RADIUS_SM)
        .access(Kind::Box, "")
        .class("segmented speeds");
    b.with(group, |b| {
        for (speed, icon, label) in SPEEDS {
            let on = g.clock.speed == speed;
            let id = b.id_of(label);
            let (hovered, _) = b.held(id);
            let ink = if on {
                ACCENT
            } else if hovered {
                TEXT_STRONG
            } else {
                TEXT_MUTED
            };
            let el = El::new()
                .key(label)
                .size(28.0, 30.0)
                .fixed()
                .center()
                .look(if on {
                    Look::fill(SURFACE, RADIUS_SM - 3.0).shadow(SHADOW_SM)
                } else {
                    Look::NONE
                })
                .access(Kind::Button, "")
                .named(label)
                .attr("aria-pressed", on.to_string())
                .class(if on { "active" } else { "" })
                .tip(label)
                .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
            let drawing = b.ui.drawings.named(icon);
            let r = b.with(el, |b| {
                if let Some(d) = drawing {
                    b.add(El::icon(d, 15.0, ink));
                }
            });
            if r.clicked {
                h.act(move |p| p.set_speed(speed));
            }
        }
    });
}

/// Gameplay island: Planner, Journal, Town map (in Live), and Household funds.
fn right_gameplay(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let live = g.live.mode == GameMode::Live;
    if live {
        b.with(El::row().key("tools").gap(2.0), |b| {
            if g.people.occupied()
                && tool(
                    b,
                    "icon.ui.calendar",
                    "Planner",
                    "Planner (P): routines and goals",
                    g.live.planner_open,
                    None,
                    false,
                    32.0,
                )
                .clicked
            {
                h.act(|p| p.open_planner(None));
            }
            if tool(
                b,
                "icon.ui.journal",
                "Journal",
                "Journal (J)",
                g.live.journal_open,
                Some(g.live.journal_open),
                false,
                32.0,
            )
            .clicked
            {
                h.act(|p| p.toggle_journal());
            }
            if tool(
                b,
                "icon.ui.town",
                "Town map",
                "Town map (M)",
                g.live.town_open,
                Some(g.live.town_open),
                false,
                32.0,
            )
            .clicked
            {
                h.act(|p| {
                    let live = &mut p.game_mut().live;
                    live.town_open = !live.town_open;
                    if live.town_open {
                        live.journal_open = false;
                    }
                });
            }
        });
        b.vdivider("divider", 20.0, [3.0, 0.0, 3.0, 0.0]);
    }
    funds(b, h, v);
}

/// Camera & viewport island: Frame house, Storeys, Walls, Pause menu.
fn right_view(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    if tool(
        b,
        "icon.ui.home",
        "Frame house",
        "Frame whole house (H)",
        false,
        None,
        false,
        32.0,
    )
    .clicked
    {
        h.act(|p| p.frame_house());
    }
    if g.place.storeys - g.place.lowest_storey > 1.0 {
        let storey = g.place.storey;
        b.with(
            El::row()
                .key("storeys")
                .gap(2.0)
                .align(AlignItems::CENTER)
                .access(Kind::Box, "")
                .role("group")
                .named("Storey")
                .class("storeys"),
            |b| {
                if tool(
                    b,
                    "hud.down",
                    "Storey down",
                    "Storey down (Page Down)",
                    false,
                    None,
                    storey <= g.place.lowest_storey,
                    26.0,
                )
                .clicked
                {
                    h.act(move |p| p.set_storey(storey - 1.0));
                }
                let label = if storey < 0.0 {
                    "Basement".to_string()
                } else if storey == 0.0 {
                    "Ground".to_string()
                } else {
                    format!("Floor {storey}")
                };
                b.add(
                    El::text(&label, Style::new(12.0, 650), TEXT)
                        .min_w(50.0)
                        .centered()
                        .tip("Storey in view: higher ones are hidden")
                        .sense(sense::HOVER)
                        .access(Kind::Box, "")
                        .class("storey"),
                );
                if tool(
                    b,
                    "hud.up",
                    "Storey up",
                    "Storey up (Page Up)",
                    false,
                    None,
                    storey >= g.place.storeys - 1.0,
                    26.0,
                )
                .clicked
                {
                    h.act(move |p| p.set_storey(storey + 1.0));
                }
            },
        );
    }
    let walls = g.place.wall_mode;
    let wall_name = match walls {
        WallMode::Up => "up",
        WallMode::Cutaway => "cutaway",
        WallMode::Down => "down",
    };
    if tool(
        b,
        if walls == WallMode::Up {
            "icon.ui.wallsUp"
        } else {
            "icon.ui.wallsDown"
        },
        "Toggle walls",
        &format!("Walls: {wall_name} (W: up → cutaway → down)"),
        walls != WallMode::Up,
        None,
        false,
        32.0,
    )
    .clicked
    {
        h.act(move |p| p.set_wall_mode(next_wall_mode(walls)));
    }
    b.vdivider("menu-divider", 20.0, [2.0, 0.0, 2.0, 0.0]);
    if tool(
        b,
        "icon.ui.menu",
        "Pause menu",
        "Menu (Esc)",
        false,
        None,
        false,
        32.0,
    )
    .clicked
    {
        h.act(|p| p.open_pause_menu());
    }
}

/// The funds, red in debt; each change floats off under them for 1.6 s.
fn funds(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let title = if g.place.creative {
        "Household funds · Creative game: building and buying are free, and your home pays no rates or bills."
            .to_string()
    } else if let (Some(rent), Some(r)) = (g.people.rent, v.content.economy.rent.as_ref()) {
        format!(
            "Household funds · rates {} + bills {} every {} at {}. Bills grow with the value of everything you own and with how many of you there are.",
            v.money(rent),
            v.money(g.people.bills.unwrap_or(0.0)),
            WEEKDAYS.get(r.weekday as usize).copied().unwrap_or(""),
            v.time(r.hour * 60.0)
        )
    } else {
        "Household funds".to_string()
    };
    let debt = g.people.funds < 0.0;
    let ink = if debt { BAD } else { GOOD };
    let drawing = b.ui.drawings.named("icon.ui.funds");
    let still = v.settings.reduced_motion;
    let now = h.now;
    let floats = h.floats.shown.clone();
    b.with(
        El::row()
            .key("funds")
            .gap(6.0)
            .pad_xy(8.0, 0.0)
            .h(32.0)
            .align(AlignItems::CENTER)
            .tip(&title)
            .sense(sense::HOVER)
            .access(Kind::Box, "")
            .class(if debt {
                "funds tabular debt"
            } else {
                "funds tabular"
            }),
        |b| {
            if let Some(d) = drawing {
                b.add(El::icon(d, 15.0, ink));
            }
            b.add(El::text(&v.money(g.people.funds), Style::new(14.0, 700), ink).tabular());
            for (i, f) in floats.iter().enumerate() {
                let t = (1.0 - (f.until - now) / 1600.0).clamp(0.0, 1.0) as f32;
                // (In over the first 15 %, drifting down 14 px, out over the last 30 %.)
                let alpha = if still {
                    1.0
                } else {
                    (t / 0.15).min(1.0).min((1.0 - t) / 0.3)
                };
                let drop = if still { 0.0 } else { -6.0 + 20.0 * ease(t) };
                let words = format!(
                    "{}{}",
                    if f.amount > 0.0 { "+" } else { "−" },
                    v.money(f.amount.abs())
                );
                b.add(
                    El::text(
                        &words,
                        Style::new(12.0, 750),
                        if f.amount > 0.0 { GOOD } else { BAD },
                    )
                    .key(("float", f.id))
                    .absolute(None, Some(38.0 + i as f32 * 2.0), Some(8.0), None)
                    .pad_xy(8.0, 2.0)
                    .look(Look {
                        border: 1.0,
                        border_color: GLASS_BORDER,
                        shadow: SHADOW_SM,
                        ..Look::fill(GLASS_STRONG, RADIUS_PILL)
                    })
                    .opacity(alpha.max(0.0))
                    .shift(0.0, drop)
                    .through()
                    .access(Kind::Box, "")
                    .attr("aria-hidden", "true")
                    .class(if f.amount > 0.0 {
                        "float gain"
                    } else {
                        "float"
                    }),
                );
            }
        },
    );
}
