//! The resident looked at: who they are, their mood and needs, and the tabs (Now, People,
//! Feelings, Career, Skills, Phone; Career and Phone for the player's household only).

use super::strip::timeline;
use super::{Hud, View, face, need_ink, rel_track, tool};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, Dimension, JustifyContent, LengthPercentage, Size};
use crate::paint::{faded, rgb};
use crate::text::Style;
use client_base::protocol_ui::SimView;
use client_logic::format::{
    chemistry_label, friend_label, grade_letter, kin_label, mood_label, romance_label,
};
use client_logic::place::taxi_text;
use std::sync::Arc;

const TABS: [&str; 6] = ["Now", "People", "Feelings", "Career", "Skills", "Phone"];

pub(super) fn panel(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let Some(sim) = g.people.inspected_sim().cloned() else {
        return;
    };
    let mine = v.players(sim.household);
    let grown_up = v.content.is_adult(sim.age.unwrap_or(30.0));
    let stage = sim.stage.clone().flatten();
    let stage_def = stage
        .as_deref()
        .and_then(|id| v.content.life_stages.iter().find(|s| s.id == id));
    let baby = stage_def.is_some_and(|s| s.baby == Some(true));
    let tabs: Vec<&str> = TABS
        .iter()
        .copied()
        .filter(|t| (*t != "Career" || (mine && grown_up)) && (*t != "Phone" || mine))
        .collect();
    let shown = if tabs.contains(&h.sim_tab) {
        h.sim_tab
    } else {
        "Now"
    };
    let canvas = b.canvas();
    let below = if g.live.strip_height > 0.0 {
        g.live.strip_height as f32 + GAP
    } else {
        88.0
    };
    let panel = El::column()
        .key("simpanel")
        .w(336.0)
        .max_h((canvas[1] - super::TOP - EDGE - below).max(120.0))
        .absolute(Some(EDGE), None, None, Some(EDGE + below))
        .access(Kind::Box, "")
        .role("region")
        .named(&sim.name)
        .class("panel");
    let id = sim.id;
    b.with(panel, |b| {
        b.scroll(
            El::column()
                .key("card")
                .gap(10.0)
                .pad(14.0)
                .look(glass())
                .sense(sense::CLICK)
                .access(Kind::Box, "")
                .class("card glass"),
            |b| {
                who(
                    b,
                    h,
                    v,
                    &sim,
                    mine,
                    baby,
                    stage_def.map(|s| s.label.as_str()),
                );
                traits(b, v, &sim);
                needs(b, v, &sim);
                // The tabs.
                let words: Vec<String> = tabs
                    .iter()
                    .map(|t| {
                        if *t == "Feelings" && !sim.feelings.is_empty() {
                            format!("Feelings {}", sim.feelings.len())
                        } else {
                            t.to_string()
                        }
                    })
                    .collect();
                // (Small tabs, as `.tabs` today: six fit the panel's width.)
                b.with(
                    El::row()
                        .key("tabs")
                        .gap(2.0)
                        .pad(3.0)
                        .bg(HAIRLINE, RADIUS_SM)
                        .access(Kind::Box, "")
                        .role("tablist")
                        .class("tabs"),
                    |b| {
                        for (i, t) in tabs.iter().enumerate() {
                            let on = *t == shown;
                            let el = El::text(
                                &words[i],
                                Style::new(12.0, 600),
                                if on { ACCENT } else { TEXT_MUTED },
                            )
                            .key(*t)
                            .h(26.0)
                            .pad_ltrb(7.0, 5.0, 7.0, 0.0)
                            .grow()
                            .centered()
                            .bg(if on { SURFACE } else { CLEAR }, RADIUS_SM - 3.0)
                            .access(Kind::Button, t)
                            .role("tab")
                            .attr("aria-selected", on.to_string())
                            .class(if on { "active" } else { "" })
                            .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
                            if b.add(el).clicked {
                                h.sim_tab = t;
                            }
                        }
                    },
                );
                if !sim.detail {
                    super::muted(b, "Looking closer…", 13.0);
                    return;
                }
                match shown {
                    "Now" => now(b, h, v, &sim, mine, baby, grown_up),
                    "People" => people(b, h, v, &sim),
                    "Career" => super::tabs::career(b, h, v, &sim),
                    "Skills" => super::tabs::skills(b, v, &sim),
                    "Phone" => super::tabs::phone(b, h, v, &sim),
                    _ => feelings(b, &sim),
                }
            },
        );
    });
    let _ = id;
}

fn who(
    b: &mut Build,
    h: &mut Hud,
    v: &View,
    sim: &Arc<SimView>,
    mine: bool,
    baby: bool,
    stage: Option<&str>,
) {
    let g = v.game;
    let id = sim.id;
    b.with(
        El::row().key("who").gap(10.0).align(AlignItems::START),
        |b| {
            face(
                b,
                v,
                sim.id,
                &sim.name,
                sim.detail.then(|| need_ink(sim.mood)),
                48.0,
            );
            b.with(El::column().gap(2.0).grow().min_w(0.0), |b| {
                let family = (!mine)
                    .then(|| {
                        g.people
                            .households
                            .get(sim.household as usize)
                            .map(|h| format!(" · the {}s", h.name))
                    })
                    .flatten()
                    .unwrap_or_default();
                b.add(
                    El::text(
                        &format!("{}{family}", sim.name),
                        Style::new(15.0, 700),
                        TEXT_STRONG,
                    )
                    .wrapped()
                    .access(Kind::Box, &format!("{}{family}", sim.name))
                    .class("name"),
                );
                if let (Some(age), Some(stage)) = (sim.age, stage) {
                    let school = sim.grade.map_or(String::new(), |gr| {
                        format!(" · school: {}", grade_letter(gr))
                    });
                    b.add(
                        El::text(
                            &format!("{stage} · {age}{school}"),
                            Style::new(12.0, 400),
                            TEXT_MUTED,
                        )
                        .access(Kind::Box, &format!("{stage} · {age}{school}"))
                        .class("age"),
                    );
                }
                b.with(
                    El::row().gap(6.0).access(Kind::Box, "").class("mood"),
                    |b| {
                        if sim.detail {
                            b.add(El::new().size(8.0, 8.0).fixed().bg(need_ink(sim.mood), 4.0));
                            b.add(El::text(mood_label(sim.mood), Style::new(12.0, 600), TEXT));
                        } else {
                            b.add(El::new().size(8.0, 8.0).fixed().bg(HAIRLINE, 4.0));
                            b.add(El::text(
                                "Looking closer…",
                                Style::new(12.0, 500),
                                TEXT_MUTED,
                            ));
                        }
                        if let Some(e) = v.content.emotion(sim.emotion.as_deref()) {
                            b.chip(&e.label, Some(&e.icon), TEXT, HAIRLINE);
                        }
                    },
                );
            });
            b.with(El::row().gap(2.0), |b| {
                if mine && !baby {
                    let on = g.people.walking == Some(id);
                    let tip = if on {
                        "Stop walking (Esc)".to_string()
                    } else {
                        format!("Walk as {}: WASD QE, F to use or talk", sim.name)
                    };
                    if tool(b, "icon.ui.move", "Walk", &tip, on, Some(on), false, 30.0).clicked {
                        h.act(move |p| if on { p.exit_walk() } else { p.enter_walk(id) });
                    }
                }
                let on = g.people.follow == Some(id);
                let tip = if on {
                    "Stop following (F)".to_string()
                } else {
                    format!("Follow {} (F)", sim.name)
                };
                if tool(
                    b,
                    "icon.ui.follow",
                    "Follow",
                    &tip,
                    on,
                    Some(on),
                    false,
                    30.0,
                )
                .clicked
                {
                    h.act(move |p| p.follow(if on { None } else { Some(id) }));
                }
                if tool(
                    b,
                    "icon.ui.close",
                    "Close",
                    "Close (Esc)",
                    false,
                    None,
                    false,
                    30.0,
                )
                .clicked
                {
                    h.act(|p| p.inspect(None));
                }
            });
        },
    );
}

fn traits(b: &mut Build, v: &View, sim: &SimView) {
    if sim.traits.is_empty() && sim.perks.is_empty() {
        return;
    }
    b.with(
        El::row()
            .key("tags")
            .gap(4.0)
            .wrap()
            .access(Kind::Box, "")
            .class("tags"),
        |b| {
            let tag = |b: &mut Build, icon: &str, label: &str, tip: &str, perk: bool| {
                b.with(
                    El::row()
                        .gap(4.0)
                        .pad_xy(8.0, 3.0)
                        .bg(
                            if perk {
                                rgb(0xf0b54a, 0.18)
                            } else {
                                ACCENT_SOFT
                            },
                            RADIUS_PILL,
                        )
                        .tip(tip)
                        .sense(sense::HOVER)
                        .access(Kind::Box, label)
                        .class(if perk { "tag perk" } else { "tag" }),
                    |b| {
                        let ink = if perk { rgb(0xb07a14, 1.0) } else { ACCENT };
                        b.icon(icon, 12.0, ink);
                        b.add(El::text(label, Style::new(11.0, 600), ink));
                    },
                );
            };
            for t in &sim.traits {
                let def = v.content.trait_(t);
                tag(
                    b,
                    def.map_or("", |d| d.icon.as_str()),
                    def.map_or(t.as_str(), |d| d.label.as_str()),
                    def.map_or("", |d| d.description.as_str()),
                    false,
                );
            }
            for p in &sim.perks {
                let def = v.content.perk(p);
                tag(
                    b,
                    def.map_or("", |d| d.icon.as_str()),
                    def.map_or(p.as_str(), |d| d.label.as_str()),
                    def.map_or("", |d| d.description.as_str()),
                    true,
                );
            }
        },
    );
}

fn needs(b: &mut Build, v: &View, sim: &SimView) {
    b.with(
        El::new()
            .key("needs")
            .grid(2)
            .style(|s| {
                s.gap = Size {
                    width: LengthPercentage::length(12.0),
                    height: LengthPercentage::length(8.0),
                }
            })
            .access(Kind::Box, "")
            .named("Needs")
            .class("needs"),
        |b| {
            for (i, need) in v.content.needs.iter().enumerate() {
                let value = sim.needs.get(i).copied();
                let pct = value.map(|x| client_base::js::round(x * 100.0));
                let tip = pct.map_or(need.label.clone(), |p| format!("{}: {p}%", need.label));
                b.with(
                    El::column()
                        .key(i)
                        .gap(4.0)
                        .min_w(0.0)
                        .tip(&tip)
                        .sense(sense::HOVER)
                        .access(Kind::Box, "")
                        .class("need"),
                    |b| {
                        b.with(
                            El::row()
                                .gap(5.0)
                                .min_w(0.0)
                                .align(AlignItems::CENTER)
                                .justify(JustifyContent::SPACE_BETWEEN),
                            |b| {
                                b.with(
                                    El::row()
                                        .gap(5.0)
                                        .min_w(0.0)
                                        .grow()
                                        .align(AlignItems::CENTER),
                                    |b| {
                                        b.icon(
                                            &need.icon,
                                            13.0,
                                            if value.is_some_and(|x| x < 0.25) {
                                                BAD
                                            } else {
                                                TEXT_MUTED
                                            },
                                        );
                                        b.add(
                                            El::text(&need.label, Style::new(11.5, 600), TEXT)
                                                .cut(),
                                        );
                                    },
                                );
                                if let Some(p) = pct {
                                    b.add(
                                        El::text(
                                            &format!("{p}%"),
                                            Style::new(10.5, 600),
                                            TEXT_MUTED,
                                        )
                                        .tabular()
                                        .fixed(),
                                    );
                                }
                            },
                        );
                        match value {
                            Some(x) => super::bar(b, x, need_ink(x), 6.0),
                            None => super::bar(b, 0.0, HAIRLINE, 6.0),
                        }
                    },
                );
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn now(
    b: &mut Build,
    h: &mut Hud,
    v: &View,
    sim: &Arc<SimView>,
    mine: bool,
    baby: bool,
    grown_up: bool,
) {
    let id = sim.id;
    if mine && !baby {
        b.with(El::row().key("plan").gap(8.0), |b| {
            b.with(El::new().grow(), |b| timeline(b, h, v, sim, 14.0, true));
            let r = b.button(
                Button::new("Plan")
                    .with_icon(b.ui.drawings.named("icon.ui.calendar"))
                    .class("btn small"),
            );
            if r.clicked {
                h.act(move |p| p.open_planner(Some(Some(id))));
            }
        });
        if let Some(plan) = sim.plan.as_ref().filter(|p| !p.goals.is_empty()) {
            b.with(
                El::column()
                    .key("goals")
                    .gap(4.0)
                    .access(Kind::Box, "")
                    .role("list")
                    .class("mini-goals"),
                |b| {
                    for (i, goal) in plan.goals.iter().enumerate() {
                        let text = crate::screens::planner::goal_text(
                            v.content,
                            &goal.def,
                            goal.target,
                            goal.skill.as_deref(),
                            goal.category.as_deref(),
                            goal.object.as_deref(),
                        );
                        b.with(
                            El::column()
                                .key(i)
                                .gap(2.0)
                                .tip(&format!(
                                    "{}%",
                                    client_base::js::round(goal.progress * 100.0)
                                ))
                                .sense(sense::HOVER),
                            |b| {
                                b.add(El::text(&text, Style::new(12.0, 550), TEXT).wrapped());
                                super::bar(b, goal.progress, ACCENT, 4.0);
                            },
                        );
                    }
                },
            );
        }
    }
    let taxi = super::sim_taxi(sim).map(|t| taxi_text(&t, sim.job.is_some(), &|m| v.time(m)));
    b.with(
        El::column()
            .key("queue")
            .gap(4.0)
            .access(Kind::Box, "")
            .role("list")
            .class("queue"),
        |b| {
            if sim.actions.is_empty() {
                let idle = taxi.clone().unwrap_or_else(|| {
                    if sim.away_until.is_some() {
                        if grown_up { "At work" } else { "At school" }.to_string()
                    } else {
                        "Deciding what to do next".to_string()
                    }
                });
                b.add(
                    El::text(&idle, Style::new(12.5, 400), TEXT_MUTED)
                        .access(Kind::Box, &idle)
                        .class("idle"),
                );
            }
            for (i, action) in sim.actions.iter().enumerate() {
                let label = match (&taxi, action.active) {
                    (Some(t), true) => t.clone(),
                    _ => match action.target.and_then(|t| v.name_of(t)) {
                        Some(with) => format!("{} · {with}", action.label),
                        None => action.label.clone(),
                    },
                };
                let class = match (action.active, action.directed) {
                    (true, false) => "active auto",
                    (true, true) => "active",
                    (false, false) => "auto",
                    (false, true) => "",
                };
                let bg = if action.active { ACCENT_SOFT } else { HAIRLINE };
                b.with(
                    El::column()
                        .key(i)
                        .gap(4.0)
                        .pad_xy(10.0, 6.0)
                        .bg(bg, RADIUS_SM)
                        .access(Kind::Box, "")
                        .role("listitem")
                        .class(class),
                    |b| {
                        b.with(
                            El::row().gap(6.0).justify(JustifyContent::SPACE_BETWEEN),
                            |b| {
                                b.add(
                                    El::text(
                                        &label,
                                        Style::new(12.5, if action.active { 650 } else { 550 }),
                                        if action.directed { TEXT } else { TEXT_MUTED },
                                    )
                                    .wrapped()
                                    .grow(),
                                );
                                if mine
                                    && tool(
                                        b,
                                        "icon.ui.close",
                                        &format!("Cancel {}", action.label),
                                        "",
                                        false,
                                        None,
                                        false,
                                        22.0,
                                    )
                                    .clicked
                                {
                                    h.act(move |p| p.cancel_action(i as f64));
                                }
                            },
                        );
                        if action.active {
                            b.with(
                                El::new().h(3.0).w_full().bg(faded(ACCENT, 0.2), 2.0).clip(),
                                |b| {
                                    b.add(
                                        El::new()
                                            .h(3.0)
                                            .style(|s| {
                                                s.size.width = Dimension::percent(
                                                    action.progress.clamp(0.0, 1.0) as f32,
                                                )
                                            })
                                            .bg(ACCENT, 2.0),
                                    );
                                },
                            );
                        }
                    },
                );
            }
        },
    );
    if baby {
        super::muted(
            b,
            "Grown-ups at home feed, change, cuddle and play with them at the crib.",
            12.0,
        );
    }
}

fn people(b: &mut Build, h: &mut Hud, v: &View, sim: &SimView) {
    let rels = &v.game.people.relationships;
    let mut list: Vec<_> = rels.iter().filter(|r| r.a == sim.id).collect();
    list.sort_by(|x, y| {
        let w = |r: &client_base::protocol_ui::RelationshipView| r.friendship.abs() + r.romance;
        w(y).partial_cmp(&w(x)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let show_filter = list.len() > 5 || !h.people_query.is_empty();
    b.with(
        El::column()
            .key("people")
            .gap(8.0)
            .access(Kind::Box, "")
            .role("list")
            .class("people"),
        |b| {
            if list.is_empty() {
                b.add(
                    El::text(
                        &format!("{} hasn't met anyone yet.", sim.name),
                        Style::new(12.5, 400),
                        TEXT_MUTED,
                    )
                    .access(Kind::Box, &format!("{} hasn't met anyone yet.", sim.name))
                    .class("idle"),
                );
                return;
            }
            if show_filter {
                let typed = b.field(
                    crate::kit::Field::new("Filter people")
                        .kind("search")
                        .placeholder("Filter by name or relationship…"),
                    &mut h.people_query,
                );
                if typed.cancelled && !h.people_query.is_empty() {
                    h.people_query.clear();
                }
            }
            let query = h.people_query.trim().to_lowercase();
            let mut shown_count = 0usize;
            for rel in list {
                let back = rels.iter().find(|x| x.a == rel.b && x.b == rel.a);
                let who = v.game.people.roster.iter().find(|r| r.id == rel.b);
                let name = who.map_or("", |w| w.name.as_str());
                let family = kin_label(rel.kin, who.map(|w| w.gender.as_str()));
                let romance = romance_label(Some(rel));
                let status = format!(
                    "{}{}{}",
                    family.map_or(String::new(), |f| format!("{f} · ")),
                    friend_label(rel.friendship, back.map_or(0.0, |b| b.friendship)),
                    romance.map_or(String::new(), |r| format!(" · {r}"))
                );
                if !query.is_empty()
                    && !name.to_lowercase().contains(&query)
                    && !status.to_lowercase().contains(&query)
                {
                    continue;
                }
                shown_count += 1;
                let target_id = rel.b;
                let row_id = b.id_of(("person", target_id as i64));
                let (hovered, _) = b.held(row_id);
                let row = El::row()
                    .key(("person", target_id as i64))
                    .gap(8.0)
                    .pad_xy(6.0, 4.0)
                    .align(AlignItems::START)
                    .bg(if hovered { HAIRLINE } else { CLEAR }, RADIUS_SM)
                    .tip(&format!("Look at {name}"))
                    .access(Kind::Button, name)
                    .role("listitem")
                    .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
                if b.with(row, |b| {
                    face(b, v, rel.b, name, None, 30.0);
                    b.with(El::column().gap(3.0).grow().min_w(0.0), |b| {
                        b.with(El::row().gap(6.0).wrap(), |b| {
                            b.add(El::text(name, Style::new(12.5, 700), TEXT_STRONG));
                            b.add(El::text(&status, Style::new(11.5, 400), TEXT_MUTED).wrapped());
                        });
                        rel_track(b, rel.friendship, false);
                        if rel.romance > 0.0 {
                            rel_track(b, rel.romance, true);
                        }
                        b.add(El::text(
                            chemistry_label(rel.chemistry),
                            Style::new(11.0, 400),
                            TEXT_MUTED,
                        ));
                    });
                })
                .clicked
                {
                    h.act(move |p| p.inspect(Some(target_id)));
                }
            }
            if shown_count == 0 && !query.is_empty() {
                super::muted(b, "No matching people.", 12.5);
            }
        },
    );
}

fn feelings(b: &mut Build, sim: &SimView) {
    let hours = |m: f64| {
        if m >= 60.0 {
            format!("{} h", client_base::js::round(m / 60.0))
        } else {
            format!("{} min", client_base::js::round(m).max(1.0))
        }
    };
    b.with(
        El::column()
            .key("feelings")
            .gap(4.0)
            .access(Kind::Box, "")
            .role("list")
            .class("feelings"),
        |b| {
            if sim.feelings.is_empty() {
                b.add(
                    El::text(
                        "No strong feelings right now.",
                        Style::new(12.5, 400),
                        TEXT_MUTED,
                    )
                    .access(Kind::Box, "No strong feelings right now.")
                    .class("idle"),
                );
            }
            for f in &sim.feelings {
                let (ink, class) = if f.mood > 0.0 {
                    (GOOD, "good")
                } else if f.mood < 0.0 {
                    (BAD, "bad")
                } else {
                    (TEXT_MUTED, "")
                };
                b.with(
                    El::row()
                        .key(f.id.as_str())
                        .gap(8.0)
                        .pad_xy(8.0, 5.0)
                        .bg(HAIRLINE, RADIUS_SM)
                        .access(Kind::Box, "")
                        .role("listitem")
                        .class(class),
                    |b| {
                        let delta = client_base::js::round(f.mood * 100.0);
                        b.add(
                            El::text(
                                &format!("{}{delta}", if f.mood > 0.0 { "+" } else { "" }),
                                Style::new(12.0, 750),
                                ink,
                            )
                            .min_w(30.0)
                            .tabular(),
                        );
                        b.add(
                            El::text(&f.label, Style::new(12.5, 550), TEXT)
                                .grow()
                                .wrapped(),
                        );
                        b.add(
                            El::text(&hours(f.minutes_left), Style::new(11.0, 400), TEXT_MUTED)
                                .tabular(),
                        );
                    },
                );
            }
        },
    );
}
