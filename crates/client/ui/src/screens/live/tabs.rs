//! The resident panel's Career, Skills and Phone tabs.

use super::job_board::{level_fit, pay_per_hour, skill_slot, weekly_pay};
use super::{Hud, View, face, rel_track};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Tone};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::paint::{faded, rgb};
use crate::text::Style;
use client_base::js;
use client_base::protocol_ui::{Requirement, SimView};
use client_logic::format::{day_list, friend_label, kin_label, romance_label};

fn chips(b: &mut Build, v: &View, reqs: &[Requirement]) {
    b.with(El::row().key("chips").gap(4.0).wrap().class("chips"), |b| {
        for r in reqs.iter().filter(|r| r.level > 0.0) {
            let met = r.have >= r.level;
            let def = v.content.skill(&r.skill);
            let label = def.map_or(r.skill.as_str(), |d| d.label.as_str());
            let (ink, fill) = if met {
                (rgb(0x2f8f5b, 1.0), faded(GOOD, 0.16))
            } else {
                (TEXT_MUTED, HAIRLINE)
            };
            let words = if met {
                js::number_to_string(r.level)
            } else {
                format!(
                    "{}/{}",
                    js::number_to_string(r.have),
                    js::number_to_string(r.level)
                )
            };
            b.with(
                El::row()
                    .key(r.skill.as_str())
                    .gap(3.0)
                    .pad_xy(6.0, 2.0)
                    .bg(fill, RADIUS_PILL)
                    .tip(&format!(
                        "{label}: {} of {}",
                        js::number_to_string(r.have),
                        js::number_to_string(r.level)
                    ))
                    .sense(sense::HOVER)
                    .class(if met { "chip met" } else { "chip" }),
                |b| {
                    b.icon(def.map_or("", |d| d.icon.as_str()), 11.0, ink);
                    b.add(El::text(&words, Style::new(11.0, 700), ink));
                },
            );
        }
    });
}

fn badge_icon(b: &mut Build, icon: &str, size: f32) {
    b.with(
        El::new()
            .size(size + 14.0, size + 14.0)
            .fixed()
            .center()
            .bg(ACCENT_SOFT, RADIUS_SM),
        |b| b.icon(icon, size, ACCENT),
    );
}

pub(super) fn career(b: &mut Build, h: &mut Hud, v: &View, sim: &SimView) {
    let job = sim.job.as_ref();
    let retired = sim.pension.is_some();
    let open_board = |h: &mut Hud| h.act(|p| p.game_mut().live.job_board_open = true);
    if let (Some(pension), None) = (sim.pension, job) {
        super::muted(
            b,
            &format!(
                "Retired · a pension of {} a week. {} can still take a job.",
                v.money(pension),
                sim.name
            ),
            12.5,
        );
    }
    let Some(catalog) = v.game.place.catalog.as_ref() else {
        super::muted_500(b, "Loading careers…", 12.5);
        return;
    };
    b.with(El::column().key("job").gap(10.0).access(Kind::Box, "").class("job"), |b| {
        if let Some(job) = job {
            let category = v.content.career_category(job.category.as_deref());
            b.with(El::row().key("head").gap(10.0), |b| {
                badge_icon(b, category.map_or("icon.ui.career", |c| c.icon.as_str()), 18.0);
                b.with(El::column().gap(1.0), |b| {
                    b.add(El::text(&job.title, Style::new(14.0, 700), TEXT_STRONG));
                    if let Some(grade) = &job.grade {
                        let label = job.grade_label.as_ref().map_or(String::new(), |l| format!(" · {l}"));
                        b.add(El::text(&format!("Grade {grade}{label}"), Style::new(12.0, 600), TEXT));
                    }
                    let cat = category.map_or(String::new(), |c| format!(" · {}", c.label));
                    super::muted_500(b, &format!("{}{cat}", job.career_label), 12.0);
                });
            });
            let time = |hour: f64| v.time((hour % 24.0) * 60.0);
            let row = |b: &mut Build, k: &str, value: &str| {
                b.with(El::row().key(k).gap(10.0), |b| {
                    b.add(El::text(k, Style::new(12.0, 600), TEXT_MUTED).w(54.0));
                    b.add(El::text(value, Style::new(12.5, 550), TEXT).wrapped().grow().tabular());
                });
            };
            row(b, "Hours", &format!("{}–{}", time(job.start_hour), time(job.start_hour + job.hours)));
            let week = job.workweek.as_ref().map_or(String::new(), |w| {
                format!(" · {w} · {} {}", job.days.len(), if job.days.len() == 1 { "day" } else { "days" })
            });
            row(b, "Days", &format!("{}{week}", day_list(&job.days)));
            row(b, "Pay", &format!("{}/shift · {}/h · {}/wk", v.money(job.pay), v.money(job.pay_per_hour), v.money(job.weekly_pay)));
            b.with(El::column().key("perf").gap(3.0), |b| {
                b.with(El::row().justify(JustifyContent::SPACE_BETWEEN), |b| {
                    b.add(El::text("Performance", Style::new(12.0, 600), TEXT_MUTED));
                    b.add(El::text(&format!("{}%", js::round(job.performance)), Style::new(12.0, 650), TEXT).tabular());
                });
                b.with(
                    El::new()
                        .access(Kind::Box, "")
                        .role("progressbar")
                        .named("Performance")
                        .attr("aria-valuemin", "0")
                        .attr("aria-valuemax", "100")
                        .attr("aria-valuenow", js::number_to_string(js::round(job.performance))),
                    |b| super::bar(b, (job.performance / 100.0).min(1.0), ACCENT, 6.0),
                );
            });
            if let Some(next) = &job.next {
                let ready = next.requires.iter().all(|r| r.have >= r.level);
                let left = job.shifts_to_full_bar.map(|n| n.max(1.0));
                let days = left.map_or(String::new(), |n| format!("about {n} more {}", if n == 1.0 { "workday" } else { "workdays" }));
                let mood = if job.shift_mood < 0.5 { " A better mood before work would speed it up." } else { "" };
                let pace = if !ready {
                    if job.performance >= 100.0 {
                        "Bar full — waiting on the skills shown.".to_string()
                    } else {
                        format!("Needs the skills shown, and {}.{mood}", if days.is_empty() { "a full bar" } else { &days })
                    }
                } else if left.is_none() {
                    format!("The bar isn't filling at this pace.{mood}")
                } else {
                    format!("Skills ready — {days} at this pace.{mood}")
                };
                b.with(El::column().key("next").gap(4.0), |b| {
                    let grade = next.grade.as_ref().map_or(String::new(), |g| format!(" (grade {g})"));
                    b.add(El::text(&format!("Next: {}{grade}", next.title), Style::new(12.5, 600), TEXT).wrapped());
                    chips(b, v, &next.requires);
                    super::muted_500(b, &pace, 12.0);
                });
            } else {
                super::muted_500(b, "Top of the field.", 12.0);
            }
            if let Some(back) = sim.away_until {
                b.add(El::text(&format!("At work until {}", v.time(back)), Style::new(12.0, 600), ACCENT));
            }
            b.with(El::row().key("buttons").gap(8.0), |b| {
                if b.button(Button::new("Find a job").class("btn small")).clicked {
                    open_board(h);
                }
                if b.button(Button::new("Quit").tone(Tone::Danger).class("btn ghost danger small")).clicked {
                    h.act(|p| p.quit_career());
                }
            });
            return;
        }
        let positions: usize = catalog.careers.iter().map(|c| c.levels.len()).sum();
        let positions = js::group_en_us(positions as f64);
        if !retired {
            super::muted(
                b,
                &format!(
                    "{} is between jobs. Pick from {positions} positions in {} fields — skills unlock better grades and shorter weeks.",
                    sim.name,
                    catalog.categories.len()
                ),
                12.5,
            );
        }
        if b.button(Button::new(&format!("Browse {positions} jobs")).primary().class("btn primary small")).clicked {
            open_board(h);
        }
        // Up to three good fits from different fields.
        let skills: Vec<f64> = sim.skills.iter().map(|s| s.floor()).collect();
        let mut picks: Vec<(usize, usize, f64, &str)> = Vec::new();
        for (ci, c) in catalog.careers.iter().enumerate() {
            let Some(level) = (0..c.levels.len()).rev().find(|li| level_fit(v.content, &skills, &c.levels[*li].requires) >= 0.0) else {
                continue;
            };
            let top = &c.levels[c.levels.len() - 1].requires;
            let weight = top.iter().map(|r| r.1).sum::<f64>();
            let weight = if weight == 0.0 { 1.0 } else { weight };
            let score = top
                .iter()
                .map(|(id, n)| {
                    let slot = skill_slot(v.content, id);
                    (if slot < 0 { 0.0 } else { sim.skills.get(slot as usize).copied().unwrap_or(0.0) }) * n
                })
                .sum::<f64>()
                / weight
                + level as f64;
            picks.push((ci, level, score, c.category.as_deref().unwrap_or("")));
        }
        picks.sort_by(|a, b2| {
            let pa = pay_per_hour(&catalog.careers[a.0].levels[a.1]);
            let pb = pay_per_hour(&catalog.careers[b2.0].levels[b2.1]);
            (b2.2 - a.2).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal).then((pb - pa).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut seen: Vec<&str> = Vec::new();
        let picks: Vec<_> = picks.into_iter().filter(|p| !seen.contains(&p.3) && { seen.push(p.3); true }).take(3).collect();
        if picks.is_empty() || retired && job.is_none() && false {
            return;
        }
        b.eyebrow("Good fits");
        b.with(El::column().key("suggest").gap(6.0).access(Kind::Box, "").role("list").class("suggest"), |b| {
            for (ci, li, _, cat) in &picks {
                let def = &catalog.careers[*ci].levels[*li];
                let category = v.content.career_category(Some(cat));
                b.with(El::row().key(*ci).gap(8.0).align(AlignItems::CENTER).access(Kind::Box, "").role("listitem"), |b| {
                    badge_icon(b, category.map_or("icon.ui.career", |c| c.icon.as_str()), 15.0);
                    b.with(El::column().grow().min_w(0.0), |b| {
                        b.add(El::text(&def.title, Style::new(12.5, 700), TEXT_STRONG));
                        super::muted_500(b, &format!("{} · {}/h · {}/wk", catalog.careers[*ci].label, v.money(pay_per_hour(def)), v.money(weekly_pay(def))), 11.5);
                    });
                    let name = format!("Join as {}", def.title);
                    let r = b.button(Button { name: &name, ..Button::new("Join").primary().class("btn primary mini") });
                    if r.clicked {
                        let (c, l) = (*ci as f64, *li as f64);
                        h.act(move |p| p.join_career(c, l));
                    }
                });
            }
        });
    });
}

pub(super) fn skills(b: &mut Build, v: &View, sim: &SimView) {
    let max = v.game.place.catalog.as_ref().map_or(10.0, |c| c.max_skill);
    // What the job (now) and the next promotion ask of each skill.
    let mut targets: Vec<(String, f64, f64)> = Vec::new();
    if let Some(job) = &sim.job {
        for r in job.requires.iter().filter(|r| r.level > 0.0) {
            targets.push((r.skill.clone(), r.level, 0.0));
        }
        for r in job
            .next
            .iter()
            .flat_map(|n| n.requires.iter())
            .filter(|r| r.level > 0.0)
        {
            match targets.iter_mut().find(|t| t.0 == r.skill) {
                Some(t) => t.2 = r.level,
                None => targets.push((r.skill.clone(), 0.0, r.level)),
            }
        }
    }
    let mut rows: Vec<_> = v
        .content
        .skills
        .iter()
        .enumerate()
        .map(|(i, def)| {
            let value = sim.skills.get(i).copied().unwrap_or(0.0);
            let level = value.floor();
            let t = targets.iter().find(|t| t.0 == def.id).map(|t| (t.1, t.2));
            (
                def,
                value,
                level,
                if level >= max { 1.0 } else { value - level },
                t,
            )
        })
        .collect();
    // (Stable: the needed ones first, then the higher.)
    rows.sort_by(|a, b2| {
        u8::from(b2.4.is_some()).cmp(&u8::from(a.4.is_some())).then(
            (b2.1 - a.1)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    b.with(
        El::column()
            .key("skills")
            .gap(6.0)
            .access(Kind::Box, "")
            .role("list")
            .class("skills"),
        |b| {
            for (def, _, level, progress, t) in rows {
                let mut tip = vec![def.description.clone()];
                if let Some((job, next)) = t {
                    if job > 0.0 {
                        tip.push(format!("Current job needs {job}."));
                    }
                    if next > 0.0 {
                        tip.push(format!("Next promotion needs {next}."));
                    }
                }
                b.with(
                    El::row()
                        .key(def.id.as_str())
                        .gap(8.0)
                        .tip(&tip.join(" "))
                        .sense(sense::HOVER)
                        .access(Kind::Box, "")
                        .role("listitem")
                        .class(if t.is_some() { "needed" } else { "" }),
                    |b| {
                        b.icon(
                            &def.icon,
                            15.0,
                            if t.is_some() { ACCENT } else { TEXT_MUTED },
                        );
                        b.with(El::column().gap(3.0).grow(), |b| {
                            b.with(El::row().gap(6.0), |b| {
                                b.add(El::text(&def.label, Style::new(12.5, 600), TEXT).grow());
                                if let Some((job, next)) = t {
                                    let target = job.max(next);
                                    let met = level >= target;
                                    b.add(
                                        El::text(
                                            &format!(
                                                "{} → {target}",
                                                if next > 0.0 && next > job {
                                                    "Next"
                                                } else {
                                                    "Job"
                                                }
                                            ),
                                            Style::new(11.0, 650),
                                            if met { GOOD } else { WARN },
                                        )
                                        .access(Kind::Box, "")
                                        .named(&format!("Job target {target}"))
                                        .class(if met {
                                            "target met"
                                        } else {
                                            "target"
                                        }),
                                    );
                                }
                                b.add(
                                    El::text(
                                        &js::number_to_string(level),
                                        Style::new(12.5, 700),
                                        TEXT_STRONG,
                                    )
                                    .tabular(),
                                );
                            });
                            b.with(
                                El::new()
                                    .access(Kind::Box, "")
                                    .role("progressbar")
                                    .named(&format!(
                                        "{} progress to level {}",
                                        def.label,
                                        (level + 1.0).min(max)
                                    ))
                                    .attr("aria-valuemin", "0")
                                    .attr("aria-valuemax", "100")
                                    .attr(
                                        "aria-valuenow",
                                        js::number_to_string(js::round(progress * 100.0)),
                                    ),
                                |b| super::bar(b, progress, ACCENT, 5.0),
                            );
                        });
                    },
                );
            }
        },
    );
}

pub(super) fn phone(b: &mut Build, h: &mut Hud, v: &View, sim: &SimView) {
    let Some(phone) = &sim.phone else {
        super::muted(b, "No phones in this town.", 12.5);
        return;
    };
    if let Some(off) = &phone.off {
        super::muted(b, &format!("{off}."), 12.5);
        return;
    }
    let actions = &v.content.phone_actions;
    let with_someone: Vec<usize> = (0..actions.len())
        .filter(|i| actions[*i].contact == Some(true))
        .collect();
    let alone: Vec<usize> = (0..actions.len())
        .filter(|i| actions[*i].contact != Some(true))
        .collect();
    let rels = &v.game.people.relationships;
    let rel = |a: f64, b: f64| rels.iter().find(|r| r.a == a && r.b == b);
    let closeness = |r: Option<&std::sync::Arc<client_base::protocol_ui::RelationshipView>>| {
        r.map_or(-100.0, |r| {
            r.friendship + r.romance.max(0.0) * 0.5 + if r.partners { 50.0 } else { 0.0 }
        })
    };
    let mut contacts: Vec<_> = phone.contacts.iter().collect();
    contacts.sort_by(|x, y| {
        closeness(rel(sim.id, y.id))
            .partial_cmp(&closeness(rel(sim.id, x.id)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let describe = |action: usize, contact: f64| {
        let name = v.name_of(contact).unwrap_or("");
        let label = format!(
            "{} · {name}",
            actions.get(action).map_or("", |a| a.label.as_str())
        );
        let why = phone
            .contacts
            .iter()
            .find(|c| c.id == contact)
            .and_then(|c| c.why.get(action).cloned().flatten());
        match why {
            Some(why) => format!("{label}: {why}"),
            None => label,
        }
    };
    let mut hovered = None;
    b.with(El::column().key("phone").gap(10.0).class("phone"), |b| {
        if !alone.is_empty() {
            b.with(El::row().key("alone").gap(6.0).wrap(), |b| {
                for i in &alone {
                    let a = &actions[*i];
                    let r = b.button(
                        Button::new(&a.label)
                            .with_icon(
                                b.ui.drawings
                                    .named(a.icon.as_deref().unwrap_or("icon.ui.phone")),
                            )
                            .class("btn small"),
                    );
                    if r.clicked {
                        let i = *i as f64;
                        h.act(move |p| p.phone(i, None));
                    }
                }
            });
        }
        let show_filter = contacts.len() > 5 || !h.phone_query.is_empty();
        if show_filter {
            let typed = b.field(
                crate::kit::Field::new("Filter contacts")
                    .kind("search")
                    .placeholder("Filter contacts…"),
                &mut h.phone_query,
            );
            if typed.cancelled && !h.phone_query.is_empty() {
                h.phone_query.clear();
            }
        }
        let query = h.phone_query.trim().to_lowercase();
        let mut shown_contacts = 0usize;
        b.with(
            El::column()
                .key("contacts")
                .gap(8.0)
                .access(Kind::Box, "")
                .role("list")
                .named("Contacts")
                .class("contacts"),
            |b| {
                if contacts.is_empty() {
                    super::muted(
                        b,
                        &format!("{} hasn't met anyone with a phone yet.", sim.name),
                        12.5,
                    );
                }
                for c in &contacts {
                    let r = rel(sim.id, c.id);
                    let back = rel(c.id, sim.id);
                    let who = v.game.people.roster.iter().find(|x| x.id == c.id);
                    let name = who.map_or("", |w| w.name.as_str());
                    if !query.is_empty() && !name.to_lowercase().contains(&query) {
                        continue;
                    }
                    shown_contacts += 1;
                    let family = kin_label(r.and_then(|r| r.kin), who.map(|w| w.gender.as_str()));
                    let romance = romance_label(r.map(|r| &**r));
                    b.with(
                        El::row()
                            .key(c.id as i64)
                            .gap(8.0)
                            .access(Kind::Box, "")
                            .role("listitem"),
                        |b| {
                            face(b, v, c.id, name, None, 30.0);
                            b.with(El::column().gap(3.0).grow().min_w(0.0), |b| {
                                b.with(El::row().gap(6.0), |b| {
                                    b.add(El::text(name, Style::new(12.5, 700), TEXT_STRONG));
                                    let out = c.status.is_some();
                                    b.add(
                                        El::new()
                                            .size(6.0, 6.0)
                                            .fixed()
                                            .bg(if out { WARN } else { GOOD }, 3.0),
                                    );
                                    b.add(
                                        El::text(
                                            c.status.as_deref().unwrap_or("Free"),
                                            Style::new(11.0, 600),
                                            TEXT_MUTED,
                                        )
                                        .access(Kind::Box, c.status.as_deref().unwrap_or("Free"))
                                        .class(if out {
                                            "state out"
                                        } else {
                                            "state"
                                        }),
                                    );
                                });
                                let status = format!(
                                    "{}{}{}",
                                    family.map_or(String::new(), |f| format!("{f} · ")),
                                    friend_label(
                                        r.map_or(0.0, |r| r.friendship),
                                        back.map_or(0.0, |b| b.friendship)
                                    ),
                                    romance.map_or(String::new(), |r| format!(" · {r}"))
                                );
                                super::muted(b, &status, 11.5);
                                rel_track(b, r.map_or(0.0, |r| r.friendship), false);
                            });
                            b.with(El::row().gap(2.0), |b| {
                                for i in &with_someone {
                                    let a = &actions[*i];
                                    let why = c.why.get(*i).cloned().flatten();
                                    let text = describe(*i, c.id);
                                    let r = super::tool(
                                        b,
                                        a.icon.as_deref().unwrap_or("icon.ui.phone"),
                                        &text,
                                        &text,
                                        false,
                                        None,
                                        why.is_some(),
                                        28.0,
                                    );
                                    if r.hovered || r.focused {
                                        hovered = Some((*i, c.id));
                                    }
                                    if r.clicked {
                                        let (i, id) = (*i as f64, c.id);
                                        h.act(move |p| p.phone(i, Some(id)));
                                    }
                                }
                            });
                        },
                    );
                }
                if !contacts.is_empty() && shown_contacts == 0 && !query.is_empty() {
                    super::muted(b, "No matching contacts.", 12.5);
                }
            },
        );
        let hint = match h.phone_hover {
            Some((a, c)) => describe(a, c),
            None => with_someone
                .iter()
                .map(|i| actions[*i].label.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
        };
        super::muted(b, &hint, 11.5);
    });
    h.phone_hover = hovered;
}
