//! The household at a glance along the foot of the screen: each member's card (what
//! they are doing, where, how they feel, their day on a thin bar), guests, and an empty
//! home's way to Creation.

use super::feed::JOURNAL_WIDTH;
use super::{Hud, View, face, need_ink};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, Dimension, LengthPercentageAuto};
use crate::paint::faded;
use crate::screens::planner::hex;
use crate::text::Style;
use client_base::protocol_ui::SimView;
use client_logic::game_state::GameMode;
use client_logic::place::{plot_info, way_text};
use client_logic::planner::{DAY, DayStatus, day_blocks, hhmm, reason_text, status_text};

/// Where a member is, in words.
fn where_(v: &View, s: &SimView, home: Option<f64>) -> String {
    let time = |m: f64| v.time(m);
    let way = way_text(&super::sim_way(s), home, &v.lots(), &v.households(), &time);
    if !way.is_empty() {
        return way;
    }
    if let Some(back) = s.away_until {
        // (A pupil is at school: no job, as sim-core's own "At school" goes by.)
        let at = if s.job.is_none() && v.content.school.is_some() {
            "At school"
        } else {
            "At work"
        };
        return format!("{at} · back {}", v.time(back));
    }
    if let Some(visiting) = s.visiting {
        return format!(
            "Visiting {}",
            plot_info(&v.lots(), Some(visiting)).map_or("friends".into(), |p| p.name)
        );
    }
    if s.plot.is_some() && s.plot == home {
        return "Home".into();
    }
    match s.plot {
        None => "Out and about".into(),
        Some(p) => format!(
            "At {}",
            plot_info(&v.lots(), Some(p)).map_or("a friend’s".into(), |p| p.name)
        ),
    }
}

/// The need that's worst off, if it's getting low: its label, icon.
fn low<'a>(v: &'a View, s: &SimView) -> Option<(&'a str, &'a str)> {
    let needs = &v.content.needs;
    let mut worst: Option<usize> = None;
    for i in 0..needs.len() {
        let value = s.needs.get(i).copied().unwrap_or(f64::NAN);
        if worst.is_none_or(|w| value < s.needs.get(w).copied().unwrap_or(f64::NAN)) {
            worst = Some(i);
        }
    }
    let w = worst?;
    (s.needs.get(w).copied().unwrap_or(1.0) < 0.25)
        .then(|| (needs[w].label.as_str(), needs[w].icon.as_str()))
}

pub(super) fn strip(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let home = v.home();
    let household = v.members();
    let guests: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| {
            !v.players(s.household) && home.is_some() && s.plot == home && s.away_until.is_none()
        })
        .collect();
    let right = if g.live.journal_open {
        EDGE + JOURNAL_WIDTH + GAP
    } else {
        EDGE
    };
    let section = El::row()
        .key("strip")
        .gap(8.0)
        .align(AlignItems::END)
        .absolute(Some(EDGE), None, Some(right), Some(EDGE))
        .access(Kind::Box, "")
        .role("region")
        .named("Household")
        .class(if g.live.journal_open {
            "strip beside"
        } else {
            "strip"
        });
    let r = b.scroll_x(section, |b| {
        if !g.people.occupied() {
            let r = card(b, "empty", false, false, 230.0, |b, _| {
                b.with(
                    El::row()
                        .gap(10.0)
                        .access(Kind::Button, "")
                        .named("Creation: a family to live here")
                        .class("main")
                        .sense(sense::CLICK | sense::HOVER | sense::FOCUS)
                        .tip("Creation: a family to live here"),
                    |b| {
                        b.with(
                            El::new()
                                .size(38.0, 38.0)
                                .fixed()
                                .center()
                                .bg(ACCENT_SOFT, 19.0),
                            |b| b.icon("icon.ui.plus", 18.0, ACCENT),
                        );
                        b.with(El::column(), |b| {
                            b.add(El::text(
                                "Nobody lives here yet",
                                Style {
                                    line: 1.25,
                                    ..Style::new(13.0, 650)
                                },
                                TEXT_STRONG,
                            ));
                            b.add(El::text(
                                "Creation: move a family in",
                                Style {
                                    line: 1.25,
                                    ..Style::new(11.5, 400)
                                },
                                TEXT_MUTED,
                            ));
                            b.add(El::text(
                                "The home stands empty",
                                Style {
                                    line: 1.25,
                                    ..Style::new(11.5, 400)
                                },
                                TEXT_MUTED,
                            ));
                        });
                    },
                )
            });
            if r.clicked {
                h.act(|p| p.set_mode(GameMode::Create));
            }
        }
        for s in &household {
            let action = s.actions.iter().find(|a| a.active).or(s.actions.first());
            let now = match action {
                Some(a) => a.label.clone(),
                None if s.away_until.is_some() => "Working".into(),
                None => "Taking a moment".into(),
            };
            let need = low(v, s);
            let away = s.plot != home;
            let active = g.people.inspected == Some(s.id);
            let following = g.people.follow == Some(s.id);
            let walking = g.people.walking == Some(s.id);
            let id = s.id;
            let title = format!("{} · {now}: inspect (Tab). Double-click to follow.", s.name);
            let place = where_(v, s, home);
            let can_follow = s.away_until.is_none();
            if let Some(r) = card(
                b,
                ("sim", id as i64),
                active,
                away,
                206.0,
                |b, card_hovered| {
                    let mut main = None;
                    let show_follow = can_follow && (following || away || card_hovered);
                    b.with(El::row().gap(4.0).align(AlignItems::CENTER), |b| {
                        let r = b.with(
                            El::row()
                                .key("main")
                                .gap(10.0)
                                .grow()
                                .min_w(0.0)
                                .align(AlignItems::CENTER)
                                .access(Kind::Button, &s.name)
                                .class("main")
                                .tip(&title)
                                .sense(sense::CLICK | sense::HOVER | sense::FOCUS),
                            |b| {
                                face(b, v, s.id, &s.name, Some(need_ink(s.mood)), 40.0);
                                b.with(El::column().gap(1.0).min_w(0.0).grow(), |b| {
                                    b.with(
                                        El::row().gap(5.0).align(AlignItems::CENTER).min_w(0.0),
                                        |b| {
                                            b.add(
                                                El::text(
                                                    &s.name,
                                                    Style {
                                                        line: 1.2,
                                                        ..Style::new(13.0, 700)
                                                    },
                                                    TEXT_STRONG,
                                                )
                                                .cut()
                                                .access(Kind::Box, &s.name)
                                                .class("name"),
                                            );
                                            if walking {
                                                b.add(
                                                    El::text(
                                                        "Walking",
                                                        Style::new(10.0, 650),
                                                        ACCENT,
                                                    )
                                                    .pad_xy(6.0, 1.0)
                                                    .bg(ACCENT_SOFT, RADIUS_PILL)
                                                    .fixed(),
                                                );
                                            }
                                        },
                                    );
                                    b.add(
                                        El::text(
                                            &now,
                                            Style {
                                                line: 1.25,
                                                ..Style::new(11.5, 500)
                                            },
                                            TEXT,
                                        )
                                        .cut()
                                        .access(Kind::Box, &now)
                                        .class("doing"),
                                    );
                                    // Only show location when away from home, avoiding repetitive "Home" lines.
                                    if away {
                                        b.add(
                                            El::text(
                                                &place,
                                                Style {
                                                    line: 1.2,
                                                    ..Style::new(11.0, 400)
                                                },
                                                TEXT_MUTED,
                                            )
                                            .cut()
                                            .access(Kind::Box, &place)
                                            .class("where"),
                                        );
                                    }
                                });
                                if let Some((label, icon)) = need {
                                    b.with(
                                        El::new()
                                            .size(24.0, 24.0)
                                            .fixed()
                                            .center()
                                            .bg(faded(BAD, 0.14), 12.0)
                                            .tip(&format!("{label} is low"))
                                            .sense(sense::HOVER),
                                        |b| b.icon(icon, 14.0, BAD),
                                    );
                                }
                            },
                        );
                        main = Some(r);
                        if show_follow {
                            let follow_tip = if following {
                                format!("Stop following {}", s.name)
                            } else {
                                format!("Follow {}", s.name)
                            };
                            if super::tool(
                                b,
                                "icon.ui.follow",
                                "Follow",
                                &follow_tip,
                                following,
                                Some(following),
                                false,
                                26.0,
                            )
                            .clicked
                            {
                                h.act(move |p| p.follow(if following { None } else { Some(id) }));
                            }
                        }
                    });
                    timeline(b, h, v, s, 5.0, false);
                    if let Some(a) = action.filter(|a| a.active) {
                        b.with(
                            El::new()
                                .key("progress")
                                .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                                .h(3.0)
                                .clip()
                                .through(),
                            |b| {
                                b.add(
                                    El::new()
                                        .h(3.0)
                                        .style(|st| {
                                            st.size.width = Dimension::percent(
                                                a.progress.clamp(0.0, 1.0) as f32,
                                            )
                                        })
                                        .bg(ACCENT, 0.0),
                                );
                            },
                        );
                    }
                    main
                },
            ) {
                if r.double {
                    h.act(move |p| p.follow(Some(id)));
                } else if r.clicked {
                    h.act(move |p| p.inspect(if active { None } else { Some(id) }));
                }
            }
        }
        if !guests.is_empty() {
            let mut look = glass();
            look.radius = RADIUS_MD;
            b.with(
                El::row()
                    .key("guests")
                    .gap(4.0)
                    .pad(6.0)
                    .look(look)
                    .sense(sense::CLICK | sense::HOVER)
                    .tip("Guests")
                    .access(Kind::Box, "")
                    .class("guests glass"),
                |b| {
                    for guest in &guests {
                        let id = guest.id;
                        let on = g.people.inspected == Some(id);
                        let r = b.with(
                            El::new()
                                .key(id as i64)
                                .access(Kind::Button, &guest.name)
                                .class(if on { "guest active" } else { "guest" })
                                .tip(&format!("{} is visiting", guest.name))
                                .sense(sense::CLICK | sense::HOVER | sense::FOCUS),
                            |b| face(b, v, id, &guest.name, on.then_some(ACCENT), 28.0),
                        );
                        if r.clicked {
                            h.act(move |p| p.inspect(Some(id)));
                        }
                    }
                },
            );
        }
    });
    // (Its height while shown, for the town map to stop above it.)
    let height = r.rect.map_or(0.0, |r| f64::from(r[3]));
    if height != g.live.strip_height {
        h.act(move |p| p.game_mut().live.strip_height = height);
    }
}

/// One card of the strip (`.card.glass`); `inside` is told whether the pointer is over the card.
fn card<R: Default>(
    b: &mut Build,
    key: impl std::hash::Hash,
    active: bool,
    away: bool,
    basis: f32,
    inside: impl FnOnce(&mut Build, bool) -> R,
) -> R {
    let mut look = glass();
    look.radius = RADIUS_MD;
    if active {
        look.border_color = ACCENT;
        look.border = 2.0;
    }
    let mut out = R::default();
    b.with(
        El::column()
            .key(key)
            .gap(6.0)
            .pad_ltrb(8.0, 8.0, 10.0, 8.0)
            .min_w(168.0)
            // `flex: 0 1 200px` (230 the empty home's): cards stay readable and scroll horizontally when many.
            .style(|st| st.flex_basis = Dimension::length(basis))
            .look(look)
            .opacity(if away { 0.82 } else { 1.0 })
            .sense(sense::CLICK | sense::HOVER)
            .access(Kind::Box, "")
            .class(match (active, away) {
                (true, true) => "card glass active away",
                (true, false) => "card glass active",
                (false, true) => "card glass away",
                (false, false) => "card glass",
            })
            .clip(),
        |b| {
            // (By the pointer in its rect, not `held`: over the main row or the follow button, they are what's hovered.)
            let [x, y] = b.pointer();
            let hovered = b
                .rect(b.id())
                .is_some_and(|r| crate::layout::inside(r, x, y));
            out = inside(b, hovered);
        },
    );
    out
}

/// One resident's day on a thin bar: planned blocks (and how they went), work, and now.
/// A press on a block opens the planner.
pub(super) fn timeline(
    b: &mut Build,
    h: &mut Hud,
    v: &View,
    s: &SimView,
    height: f32,
    labels: bool,
) {
    let g = v.game;
    let blocks = day_blocks(v.content, s, &g.people.household_routines, g.clock.day);
    let id = s.id;
    let bar = El::new()
        .key(("today", id as i64))
        .h(height)
        .w_full()
        .bg(HAIRLINE, height / 2.0)
        .access(Kind::Box, "")
        .named(&format!("{}'s day", s.name))
        .class(if labels {
            "timeline labels"
        } else {
            "timeline"
        });
    let pct = |m: f64| (m / DAY) as f32;
    b.with(bar, |b| {
        for (i, blk) in blocks.iter().enumerate() {
            let status = match blk.status {
                DayStatus::Block(st) => format!(" · {}", status_text(st)),
                _ => String::new(),
            };
            let reason = reason_text(v.content, blk.reason.as_ref(), &s.name);
            let title = format!(
                "{}–{} {}{status}{}",
                hhmm(blk.from, v.settings.clock24h),
                hhmm(blk.to, v.settings.clock24h),
                blk.label,
                if reason.is_empty() {
                    String::new()
                } else {
                    format!(" ({reason})")
                }
            );
            let color = hex(&blk.color);
            let skipped = matches!(
                blk.status,
                DayStatus::Block(
                    client_base::protocol_ui::BlockStatus::Skipped
                        | client_base::protocol_ui::BlockStatus::NoPlace
                )
            );
            let (from, width) = (pct(blk.from), pct(blk.to - blk.from));
            let el = El::new()
                .key(i)
                .absolute(None, Some(0.0), None, Some(0.0))
                .style(|st| {
                    st.inset.left = LengthPercentageAuto::percent(from);
                    st.size.width = Dimension::percent(width);
                })
                .bg(faded(color, if skipped { 0.35 } else { 0.9 }), height / 2.0)
                .tip(&title)
                .access(Kind::Button, "")
                .named(&title)
                .attr("tabindex", "-1")
                .sense(sense::CLICK | sense::HOVER);
            let r = b.with(el, |b| {
                if labels && blk.to - blk.from >= 90.0 {
                    b.add(
                        El::text(&blk.label, Style::new(10.0, 600), TEXT_INVERSE)
                            .cut()
                            .pad_xy(4.0, 0.0),
                    );
                }
            });
            if r.clicked {
                h.act(move |p| p.open_planner(Some(Some(id))));
            }
        }
        let now = pct(g.clock.minute);
        b.add(
            El::new()
                .key("now")
                .absolute(None, Some(-2.0), None, Some(-2.0))
                .w(2.0)
                .style(|st| st.inset.left = LengthPercentageAuto::percent(now))
                .bg(TEXT_STRONG, 1.0)
                .through(),
        );
    });
}
