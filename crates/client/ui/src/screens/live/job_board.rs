//! The job board (`JobBoard.svelte`): every position of every career, by field and track or found by search, with
//! what the resident can take; and its display mirrors of the career rules (`sim-core/src/life.rs`, the
//! simulation stays the authority), which the Career and Skills tabs use too.

use super::{Hud, View, tool};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Field, Tone};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::paint::{Color, faded, rgb};
use crate::text::Style;
use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_ui::{CareerLevel, Catalog, WorkweekEntry};
use client_logic::format::day_list;

/// How a resident stands for a position: hired, hired on probation, too far off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Ok,
    Probation,
    No,
}

/// Position of a skill in `SimView.skills` (content order); -1 for none.
pub fn skill_slot(content: &Content, id: &str) -> i64 {
    content
        .skills
        .iter()
        .position(|s| s.id == id)
        .map_or(-1, |i| i as i64)
}

/// The resident's whole level in a skill.
pub fn whole_level(content: &Content, skills: &[f64], id: &str) -> f64 {
    let i = skill_slot(content, id);
    if i < 0 {
        0.0
    } else {
        skills.get(i as usize).copied().unwrap_or(0.0).floor()
    }
}

/// Levels above (+) or below (−) the requirements; the weakest skill counts.
pub fn level_fit(content: &Content, skills: &[f64], requires: &[(String, f64)]) -> f64 {
    let mut fit: Option<f64> = None;
    for (id, need) in requires {
        let f = whole_level(content, skills, id) - need;
        if fit.is_none_or(|x| f < x) {
            fit = Some(f);
        }
    }
    fit.unwrap_or(0.0)
}

pub fn standing(fit: f64, catalog: &Catalog) -> Standing {
    if fit >= 0.0 {
        Standing::Ok
    } else if fit >= -catalog.probation_levels {
        Standing::Probation
    } else {
        Standing::No
    }
}

/// The workweek rule with the highest `fit` not above the resident's.
pub fn workweek_rule(catalog: &Catalog, fit: f64) -> Option<&WorkweekEntry> {
    let mut best: Option<&WorkweekEntry> = None;
    for r in &catalog.workweek {
        if r.fit <= fit && best.is_none_or(|b| r.fit >= b.fit) {
            best = Some(r);
        }
    }
    best
}

/// Adds days after the last workday, or drops the latest workdays (at least one stays).
pub fn adjust_days(days: &[f64], delta: f64) -> Vec<f64> {
    let mut set: Vec<f64> = Vec::new();
    for d in days {
        if !set.contains(d) {
            set.push(*d);
        }
    }
    let last = |set: &Vec<f64>| set.iter().copied().fold(0.0_f64, f64::max);
    let mut n = 0.0;
    while n < delta {
        let from = last(&set);
        for k in 1..7 {
            let d = (from + f64::from(k)) % 7.0;
            if !set.contains(&d) {
                set.push(d);
                break;
            }
        }
        n += 1.0;
    }
    let mut n = 0.0;
    while n < -delta && set.len() > 1 {
        let l = last(&set);
        set.retain(|d| *d != l);
        n += 1.0;
    }
    set.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    set
}

/// The requirement furthest from being met (only when not all are met).
pub fn weakest<'a>(
    content: &Content,
    skills: &[f64],
    requires: &'a [(String, f64)],
) -> Option<&'a (String, f64)> {
    let mut worst = None;
    let mut gap = 0.0;
    for r in requires {
        let g = whole_level(content, skills, &r.0) - r.1;
        if g < gap {
            gap = g;
            worst = Some(r);
        }
    }
    worst
}

pub fn pay_per_hour(l: &CareerLevel) -> f64 {
    l.pay / l.hours
}

/// Weekly pay is fixed by the standard week, whatever the resident's workweek.
pub fn weekly_pay(l: &CareerLevel) -> f64 {
    l.pay * l.days.len() as f64
}

/// The search shows at most this many.
const SEARCH_CAP: usize = 150;

/// The board's own state: the search, its filters, the field picked.
#[derive(Default)]
pub struct JobBoard {
    query: String,
    only_eligible: bool,
    grades: Vec<String>,
    picked: Option<String>,
}

/// One position.
struct Row<'a> {
    career: usize,
    level: usize,
    category: &'a str,
    track: &'a str,
    def: &'a CareerLevel,
    grade: String,
    text: String,
}

fn shift(v: &View, l: &CareerLevel) -> String {
    format!(
        "{}–{}",
        v.time(l.start * 60.0),
        v.time(((l.start + l.hours) % 24.0) * 60.0)
    )
}

fn tone_ink(s: Standing) -> (Color, Color) {
    match s {
        Standing::Ok => (rgb(0x2f8f5b, 1.0), faded(GOOD, 0.16)),
        Standing::Probation => (rgb(0xa86a12, 1.0), faded(WARN, 0.2)),
        Standing::No => (BAD, faded(BAD, 0.12)),
    }
}

pub(super) fn board(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    if !g.live.job_board_open {
        return;
    }
    let close = |h: &mut Hud| {
        h.job_board.query.clear();
        h.job_board.picked = None;
        h.act(|p| p.game_mut().live.job_board_open = false);
    };
    let canvas = b.canvas();
    // The scrim: a press on it closes the board.
    let scrim = b.add(
        El::new()
            .key("jobscrim")
            .cover()
            .bg(BACKDROP, 0.0)
            .sense(sense::CLICK)
            .class("scrim"),
    );
    if scrim.clicked {
        close(h);
        return;
    }
    let width = (canvas[0] - 2.0 * EDGE).min(920.0);
    let height = (canvas[1] - 2.0 * EDGE).min(680.0);
    let dialog = El::column()
        .key("jobboard")
        .size(width, height)
        .absolute(
            Some((canvas[0] - width) / 2.0),
            Some((canvas[1] - height) / 2.0),
            None,
            None,
        )
        .pad(18.0)
        .gap(12.0)
        .look(glass_menu())
        .sense(sense::CLICK)
        .access(Kind::Box, "")
        .role("dialog")
        .named("Job board")
        .attr("aria-modal", "true")
        .class("board");
    let sim = g.people.selected_sim().cloned();
    let catalog = g.place.catalog.clone();
    let mut closing = false;
    b.with(dialog, |b| {
        let rows: Vec<Row> = catalog
            .as_ref()
            .map(|c| {
                let mut out = Vec::new();
                for (ci, career) in c.careers.iter().enumerate() {
                    let cat = career.category.as_deref().unwrap_or("");
                    let cat_label = v.content.career_category(Some(cat)).map_or(cat, |d| d.label.as_str());
                    for (li, l) in career.levels.iter().enumerate() {
                        out.push(Row {
                            career: ci,
                            level: li,
                            category: cat,
                            track: &career.label,
                            def: l,
                            grade: l.grade.clone().unwrap_or_else(|| char::from(65 + li as u8).to_string()),
                            text: format!("{} {} {cat_label}", l.title, career.label).to_lowercase(),
                        });
                    }
                }
                out
            })
            .unwrap_or_default();
        let skills: Vec<f64> = sim.as_ref().map(|s| s.skills.iter().map(|x| x.floor()).collect()).unwrap_or_default();
        let fits: Vec<f64> = rows.iter().map(|r| level_fit(v.content, &skills, &r.def.requires)).collect();
        b.with(El::row().key("head").gap(10.0).align(AlignItems::CENTER), |b| {
            b.with(El::column().grow(), |b| {
                b.add(El::text("Job board", HEADING, TEXT_STRONG).access(Kind::Box, "Job board").role("heading"));
                if let (Some(sim), Some(c)) = (&sim, &catalog) {
                    let eligible = fits.iter().filter(|f| **f >= -c.probation_levels).count();
                    super::muted(b, &format!("{} positions · {} can take {eligible}", js::group_en_us(rows.len() as f64), sim.name), 12.0);
                }
            });
            if tool(b, "icon.ui.close", "Close job board", "", false, None, false, 32.0).clicked {
                closing = true;
            }
        });
        let (Some(catalog), Some(sim)) = (catalog.as_ref(), sim.as_ref()) else {
            super::muted(b, "Loading careers…", 13.0);
            return;
        };
        let jb = &mut h.job_board;
        // The filters.
        b.with(El::row().key("filters").gap(12.0).align(AlignItems::CENTER).wrap(), |b| {
            b.with(El::new().w(280.0), |b| {
                let typed = b.field(Field::new("Search jobs").kind("search").placeholder("Search titles, tracks, fields…").autofocus(), &mut jb.query);
                if typed.cancelled && !jb.query.is_empty() {
                    jb.query.clear();
                }
            });
            b.checkbox("Only jobs I can take", &mut jb.only_eligible);
            b.with(El::row().gap(2.0).access(Kind::Box, "").role("group").named("Filter by grade").class("grades"), |b| {
                for gr in &catalog.grades {
                    let on = jb.grades.contains(&gr.id);
                    let r = b.button(Button::new(&gr.id).tone(Tone::Ghost).pressed(on).tip(&format!("Grade {} · {}", gr.id, gr.label)).class("gchip"));
                    if r.clicked {
                        if on {
                            jb.grades.retain(|x| *x != gr.id);
                        } else {
                            jb.grades.push(gr.id.clone());
                        }
                    }
                }
                if !jb.grades.is_empty() && b.button(Button::new("All").tone(Tone::Ghost).class("gclear")).clicked {
                    jb.grades.clear();
                }
            });
        });
        let visible = |i: usize| {
            (!jb.only_eligible || fits[i] >= -catalog.probation_levels) && (jb.grades.is_empty() || jb.grades.contains(&rows[i].grade))
        };
        let tokens: Vec<String> = jb.query.trim().to_lowercase().split_whitespace().map(str::to_string).collect();
        let searching = !tokens.is_empty();
        let job = sim.job.as_ref();
        let category = jb
            .picked
            .clone()
            .or_else(|| job.and_then(|j| j.category.clone()))
            .or_else(|| catalog.categories.first().cloned())
            .unwrap_or_default();
        let mut picked = None;
        let mut joined = None;
        b.with(El::row().key("columns").gap(14.0).grow().min_h(0.0).align(AlignItems::STRETCH), |b| {
            // The fields.
            b.scroll(El::column().key("cats").w(220.0).gap(2.0).access(Kind::Box, "").role("navigation").named("Career fields").class("cats"), |b| {
                for id in &catalog.categories {
                    let def = v.content.career_category(Some(id));
                    let n = rows.iter().enumerate().filter(|(i, r)| r.category == id && fits[*i] >= -catalog.probation_levels).count();
                    let active = !searching && *id == category;
                    let mut el = El::row()
                        .key(id.as_str())
                        .gap(8.0)
                        .pad_xy(10.0, 7.0)
                        .bg(if active { ACCENT_SOFT } else { CLEAR }, RADIUS_SM)
                        .access(Kind::Button, def.map_or(id.as_str(), |d| d.label.as_str()))
                        .class(if job.and_then(|j| j.category.as_deref()) == Some(id) { "cat mine" } else { "cat" })
                        .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
                    if active {
                        el = el.attr("aria-current", "true");
                    }
                    let r = b.with(el, |b| {
                        b.icon(def.map_or("icon.ui.career", |d| d.icon.as_str()), 16.0, if active { ACCENT } else { TEXT_MUTED });
                        b.add(El::text(def.map_or(id.as_str(), |d| d.label.as_str()), Style::new(13.0, 600), TEXT).grow().cut().leading(1.25));
                        b.add(El::text(&n.to_string(), Style::new(11.0, 650), if n == 0 { TEXT_MUTED } else { ACCENT }).tip(&format!("{n} positions {} can take", sim.name)).sense(sense::HOVER));
                    });
                    if r.clicked {
                        picked = Some(id.clone());
                    }
                }
            });
            // The positions.
            b.scroll(El::column().key("list").gap(10.0).grow().min_w(0.0).class("list"), |b| {
                let mut row = |b: &mut Build, i: usize, show_track: bool| {
                    let r = &rows[i];
                    let l = r.def;
                    let fit = fits[i];
                    let st = standing(fit, catalog);
                    let rule = (st != Standing::No).then(|| workweek_rule(catalog, fit)).flatten();
                    let current = job.is_some_and(|j| j.index == r.career as f64 && j.level == r.level as f64);
                    let class = if current { "pos current" } else if st == Standing::No { "pos locked" } else { "pos" };
                    b.with(El::row().key(i).gap(10.0).pad_xy(10.0, 8.0).bg(if current { ACCENT_SOFT } else { SURFACE }, RADIUS_SM).access(Kind::Box, "").role("listitem").class(class), |b| {
                        b.add(El::text(&r.grade, Style::new(13.0, 750), TEXT_MUTED).w(22.0).centered().tip(catalog.grades.iter().find(|gr| gr.id == r.grade).map_or("", |gr| gr.label.as_str())).sense(sense::HOVER));
                        b.with(El::column().gap(3.0).grow().min_w(0.0), |b| {
                            b.with(El::row().gap(6.0).wrap(), |b| {
                                b.add(El::text(&l.title, Style::new(13.5, 700), TEXT_STRONG));
                                if show_track {
                                    b.add(El::text(&format!("· {}", r.track), Style::new(12.0, 400), TEXT_MUTED));
                                }
                                if current {
                                    b.badge("Current job", ACCENT, ACCENT_SOFT);
                                }
                            });
                            b.with(El::row().gap(10.0).wrap(), |b| {
                                b.add(El::text(&format!("{}/h · {}/wk", v.money(pay_per_hour(l)), v.money(weekly_pay(l))), Style::new(11.5, 550), TEXT_MUTED).tabular());
                                b.add(El::text(&format!("{} · {}", shift(v, l), day_list(&l.days)), Style::new(11.5, 550), TEXT_MUTED).tabular());
                                if let Some(rule) = rule.filter(|r| r.days != 0.0) {
                                    let (ink, fill) = if rule.days > 0.0 { (rgb(0xa86a12, 1.0), faded(WARN, 0.2)) } else { (rgb(0x2f8f5b, 1.0), faded(GOOD, 0.16)) };
                                    b.badge(&format!("{} · {} days", rule.label, adjust_days(&l.days, rule.days).len()), ink, fill);
                                }
                            });
                            if l.requires.iter().any(|r| r.1 > 0.0) {
                                b.with(El::row().gap(4.0).wrap().class("chips"), |b| {
                                    for (id, need) in l.requires.iter().filter(|r| r.1 > 0.0) {
                                        let have = whole_level(v.content, &skills, id);
                                        let (ink, fill) = tone_ink(standing(have - need, catalog));
                                        let label = v.content.skill(id).map_or(id.as_str(), |s| s.label.as_str());
                                        b.with(El::row().key(id.as_str()).gap(3.0).pad_xy(6.0, 2.0).bg(fill, RADIUS_PILL).tip(&format!("{label}: needs {need}, has {have}")).sense(sense::HOVER), |b| {
                                            b.icon(v.content.skill(id).map_or("", |s| s.icon.as_str()), 12.0, ink);
                                            b.add(El::text(&js::number_to_string(*need), Style::new(11.0, 700), ink));
                                        });
                                    }
                                });
                            }
                        });
                        if current {
                            b.add(El::text("Working here", Style::new(12.0, 650), ACCENT));
                        } else if st == Standing::Ok {
                            let name = format!("Join as {}", l.title);
                            if b.with(El::new().access(Kind::Box, ""), |b| {
                                if b.button(Button::new("Join").primary().tip(&name).class("btn primary small")).clicked {
                                    joined = Some((r.career, r.level));
                                }
                            }).clicked {}
                        } else if st == Standing::Probation {
                            if b.button(Button::new("Join on probation").class("btn small probation")).clicked {
                                joined = Some((r.career, r.level));
                            }
                        } else {
                            let worst = weakest(v.content, &skills, &l.requires);
                            let words = worst.map_or("Needs skills".to_string(), |w| format!("Needs {} {}", v.content.skill(&w.0).map_or(w.0.as_str(), |s| s.label.as_str()), w.1));
                            b.button(Button::new(&words).disabled(true));
                        }
                    });
                };
                if searching {
                    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
                    let mut total = 0;
                    for (i, r) in rows.iter().enumerate() {
                        if !tokens.iter().all(|t| r.text.contains(t.as_str())) || !visible(i) {
                            continue;
                        }
                        total += 1;
                        if total > SEARCH_CAP {
                            continue;
                        }
                        match groups.iter_mut().find(|g| g.0 == r.category) {
                            Some(g) => g.1.push(i),
                            None => groups.push((r.category, vec![i])),
                        }
                    }
                    if groups.is_empty() {
                        let filters = if jb.only_eligible || !jb.grades.is_empty() { " with these filters" } else { "" };
                        super::muted(b, &format!("No jobs match “{}”{filters}.", jb.query.trim()), 13.0);
                    }
                    for (cat, hits) in &groups {
                        let def = v.content.career_category(Some(cat));
                        b.with(El::column().key(*cat).gap(4.0), |b| {
                            b.with(El::row().gap(6.0), |b| {
                                b.icon(def.map_or("icon.ui.career", |d| d.icon.as_str()), 15.0, TEXT_MUTED);
                                b.add(El::text(def.map_or(*cat, |d| d.label.as_str()), Style::new(13.0, 700), TEXT_STRONG));
                            });
                            for i in hits {
                                row(b, *i, true);
                            }
                        });
                    }
                    if total > SEARCH_CAP {
                        super::muted(b, &format!("Showing {SEARCH_CAP} of {total} matches — refine your search."), 12.0);
                    }
                } else {
                    let def = v.content.career_category(Some(&category));
                    b.with(El::row().key("intro").gap(10.0).align(AlignItems::START), |b| {
                        b.with(El::new().size(40.0, 40.0).fixed().center().bg(ACCENT_SOFT, 20.0), |b| b.icon(def.map_or("icon.ui.career", |d| d.icon.as_str()), 24.0, ACCENT));
                        b.with(El::column().grow(), |b| {
                            b.add(El::text(def.map_or(category.as_str(), |d| d.label.as_str()), TITLE, TEXT_STRONG).access(Kind::Box, def.map_or(category.as_str(), |d| d.label.as_str())).class("name"));
                            super::muted(b, def.map_or("", |d| d.description.as_str()), 12.5);
                        });
                    });
                    let mut tracks: Vec<(usize, &str, Vec<usize>)> = Vec::new();
                    for (i, r) in rows.iter().enumerate() {
                        if r.category != category {
                            continue;
                        }
                        if !tracks.iter().any(|t| t.0 == r.career) {
                            tracks.push((r.career, r.track, Vec::new()));
                        }
                        if visible(i) {
                            tracks.iter_mut().find(|t| t.0 == r.career).expect("track").2.push(i);
                        }
                    }
                    for (career, label, list) in &tracks {
                        b.with(El::column().key(*career).gap(4.0), |b| {
                            b.with(El::row().gap(6.0).justify(JustifyContent::START), |b| {
                                b.add(El::text(label, Style::new(13.0, 700), TEXT_STRONG));
                                for s in &catalog.careers[*career].skills {
                                    let def = v.content.skill(s);
                                    b.with(El::new().key(s.as_str()).tip(def.map_or(s.as_str(), |d| d.label.as_str())).sense(sense::HOVER), |b| b.icon(def.map_or("", |d| d.icon.as_str()), 13.0, TEXT_MUTED));
                                }
                            });
                            if list.is_empty() {
                                super::muted(b, "No positions match the filters.", 12.0);
                            }
                            for i in list {
                                row(b, *i, false);
                            }
                        });
                    }
                }
            });
        });
        if let Some(id) = picked {
            jb.picked = Some(id);
            jb.query.clear();
        }
        if let Some((career, level)) = joined {
            h.act(move |p| p.join_career(career as f64, level as f64));
            closing = true;
        }
    });
    if closing {
        close(h);
    }
}
