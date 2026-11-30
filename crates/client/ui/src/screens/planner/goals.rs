//! A resident's life goals, the ones they would like to take on, and what they wish for (places, the home):
//! `web/src/ui/planner/GoalsPanel.svelte`.

use super::words::{WishAction, describe_home_wish, goal_text};
use super::{Broken, Cmd, Data};
use crate::kit::theme::*;
use crate::kit::widgets::number;
use crate::kit::{Build, Button, El, Field};
use crate::layout::taffy::AlignItems;
use client_base::content_types_b::GoalKind;
use client_base::protocol_ui::{GoalIn, GoalStep, GoalStepKind, GoalView, SimView};
use client_logic::format::money;
use client_logic::planner::{activity_label, reason_text};
use std::collections::HashMap;

/// Goals only grown-ups have (sim-core `for_their_age`).
const GROWN_UP: [GoalKind; 5] = [
    GoalKind::HasJob,
    GoalKind::JobLevel,
    GoalKind::Promoted,
    GoalKind::Partner,
    GoalKind::Funds,
];

const ROW: f32 = 64.0;

/// What is being typed into the form that adds a goal.
#[derive(Default)]
pub struct Form {
    /// The picked goal (an index into the goals this resident can have, +1; 0: none).
    pub def: usize,
    pub skill: usize,
    pub category: usize,
    pub target: String,
    pub object: String,
    pub query: String,
    /// Who and what the target was last set for.
    set_for: Option<(u64, usize, usize)>,
}

impl Form {
    fn target(&self) -> f64 {
        self.target.trim().parse().unwrap_or(0.0)
    }
}

fn step_text(d: &Data, s: &GoalStep) -> String {
    match s.kind {
        GoalStepKind::Skill => {
            let id = s.skill.as_deref().unwrap_or("");
            let label = d.content.skill(id).map_or(id, |k| k.label.as_str());
            format!("{label} {}/{}", s.have.floor(), number(s.need))
        }
        GoalStepKind::Performance => format!("Performance {}%", client_base::js::round(s.have)),
        _ => {
            let symbol = &d.content.economy.currency;
            if s.have >= s.need {
                format!("{} saved", money(s.need, symbol))
            } else {
                format!(
                    "{} of {}",
                    money(s.have.max(0.0), symbol),
                    money(s.need, symbol)
                )
            }
        }
    }
}

fn trend(g: &GoalView) -> (&'static str, &'static str) {
    if g.progress >= 1.0 {
        ("", "")
    } else if g.trend > 0.01 {
        ("+", "Getting there")
    } else if g.trend < -0.01 {
        ("-", "Slipping")
    } else {
        ("=", "No progress lately")
    }
}

fn heading(b: &mut Build, words: &str) {
    b.add(El::text(&words.to_uppercase(), EYEBROW, TEXT_MUTED).margin(0.0, 8.0, 0.0, 0.0));
}

fn icon_button(b: &mut Build, icon: &str, name: &str) -> bool {
    match b.ui.drawings.named(icon) {
        Some(id) => b.button(Button::icon(id, name)).clicked,
        None => b.button(Button::new(name)).clicked,
    }
}

impl Form {
    pub fn view(&mut self, b: &mut Build, d: &Data, sim: &SimView, out: &mut Vec<Cmd>) {
        let content = d.content;
        let Some(plan) = &sim.plan else { return };
        let full = plan.goals.len() as f64 >= content.planner.max_goals;
        let name = sim.name.as_str();
        let label = |g: &GoalView| {
            goal_text(
                content,
                &g.def,
                g.target,
                g.skill.as_deref(),
                g.category.as_deref(),
                g.object.as_deref(),
            )
        };

        // The last week in a line: kept, cut short, skipped, and the most common reason.
        let count = |s: client_base::protocol_ui::BlockStatus| {
            plan.history.iter().filter(|b| b.status == s).count()
        };
        use client_base::protocol_ui::BlockStatus as S;
        let (kept, cut, missed) = (
            count(S::Kept),
            count(S::Cut),
            count(S::Skipped) + count(S::NoPlace),
        );
        if kept + cut + missed > 0 {
            let mut reasons: Vec<(String, usize)> = Vec::new();
            for h in plan.history.iter().filter(|h| h.status != S::Kept) {
                if h.reason.is_none() {
                    continue;
                }
                let text = reason_text(content, h.reason.as_ref(), name);
                match reasons.iter_mut().find(|r| r.0 == text) {
                    Some(r) => r.1 += 1,
                    None => reasons.push((text, 1)),
                }
            }
            // (The first of the most common: a sort that keeps the order of equals.)
            let top = reasons
                .iter()
                .fold(None::<&(String, usize)>, |best, r| match best {
                    Some(b) if b.1 >= r.1 => Some(b),
                    _ => Some(r),
                });
            let sticks = match plan.adherence {
                a if a >= 1.15 => "very well",
                a if a >= 0.9 => "fairly well",
                a if a >= 0.65 => "now and then",
                _ => "hardly",
            };
            b.with(El::column().key("week").gap(2.0).w_full(), |b| {
                b.label("Last 7 days", STRONG, TEXT);
                b.label(
                    &format!("{kept} kept · {cut} cut short · {missed} missed"),
                    SMALL,
                    TEXT,
                );
                if let Some((why, _)) = top {
                    b.label(&format!("Mostly: {why}"), SMALL, TEXT_MUTED);
                }
                b.label(&format!("Sticks to plans: {sticks}"), SMALL, TEXT_MUTED);
            });
        }

        if let Some(p) = &plan.purchase {
            heading(b, &format!("{name} would like"));
            let thing = content.object(&p.object);
            b.with(
                El::row()
                    .key("purchase")
                    .w_full()
                    .gap(8.0)
                    .pad(8.0)
                    .bg(SURFACE_MUTED, RADIUS_SM),
                |b| {
                    if let Some(icon) = thing.and_then(|t| t.icon.as_deref()) {
                        b.icon(icon, 15.0, TEXT_MUTED);
                    }
                    let what = format!(
                        "{} · {}",
                        thing.map_or(p.object.as_str(), |t| t.name.as_str()),
                        money(p.price, &content.economy.currency)
                    );
                    b.with(El::column().grow().gap(2.0), |b| {
                        b.add(El::text(&what, BODY, TEXT).cut());
                        if p.declines > 0.0 {
                            b.add(
                                El::text(
                                    &format!("Asked before. Another no and {name} will be cross."),
                                    SMALL,
                                    TEXT_MUTED,
                                )
                                .wrapped(),
                            );
                        }
                    });
                    if b.button(
                        Button::new("Buy")
                            .primary()
                            .tip("Buy it and place it at home"),
                    )
                    .clicked
                    {
                        out.push(Cmd::AcceptPurchase(sim.id));
                    }
                    if b.button(Button::new("No")).clicked {
                        out.push(Cmd::DeclinePurchase(sim.id));
                    }
                },
            );
        }

        heading(b, "Goals");
        if plan.goals.is_empty() {
            b.add(
                El::text(
                    &format!("No goals yet. Pick one below, or wait for {name}'s own ideas."),
                    SMALL,
                    TEXT_MUTED,
                )
                .wrapped(),
            );
        } else {
            // (Rows are named by their words; a second of the same words is told apart by its place.)
            let mut seen: HashMap<String, usize> = HashMap::new();
            let names: Vec<String> = plan
                .goals
                .iter()
                .map(|g| {
                    let words = label(g);
                    let n = seen.entry(words.clone()).or_insert(0);
                    *n += 1;
                    if *n > 1 {
                        format!("{words} ({n})")
                    } else {
                        words
                    }
                })
                .collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let moved = b.reorder(
                El::column()
                    .key("goals")
                    .w_full()
                    .role("list")
                    .named("Goals"),
                &refs,
                ROW,
                |b, i| {
                    let g = &plan.goals[i];
                    b.add(
                        El::text(&(i + 1).to_string(), SMALL, TEXT_MUTED)
                            .tabular()
                            .w(12.0)
                            .fixed(),
                    );
                    if let Some(icon) = Some(g.icon.as_str()).filter(|i| !i.is_empty()) {
                        b.icon(icon, 15.0, TEXT_MUTED);
                    }
                    b.with(El::column().grow().gap(3.0).min_w(0.0), |b| {
                        b.add(El::text(&names[i], BODY, TEXT).cut());
                        let share = g.progress as f32;
                        b.meter(
                            &format!("Progress of {}", names[i]),
                            share,
                            ACCENT,
                            &format!("{}%", (share * 100.0).round()),
                        );
                        if !g.steps.is_empty() {
                            let steps: Vec<String> =
                                g.steps.iter().map(|s| step_text(d, s)).collect();
                            b.add(El::text(&steps.join(" · "), SMALL, TEXT_MUTED).cut());
                        }
                    });
                    let (mark, tip) = trend(g);
                    if !mark.is_empty() {
                        b.add(El::text(mark, STRONG, TEXT_MUTED).tip(tip).w(10.0).fixed());
                    }
                    if icon_button(b, "icon.ui.close", &format!("Drop goal {}", names[i])) {
                        out.push(Cmd::RemoveGoal(sim.id, i));
                    }
                },
            );
            if let Some((from, to)) = moved {
                out.push(Cmd::MoveGoal(sim.id, from, to));
            }
            if plan.goals.len() > 1 {
                b.add(
                    El::text(
                        &format!("Drag to reorder: higher on the list steers {name} more."),
                        SMALL,
                        TEXT_MUTED,
                    )
                    .wrapped(),
                );
            }
        }

        if !plan.suggestions.is_empty() {
            heading(b, &format!("Ideas from {name}"));
            for (i, g) in plan.suggestions.iter().enumerate() {
                b.with(El::row().key(("idea", i)).w_full().gap(8.0), |b| {
                    if !g.icon.is_empty() {
                        b.icon(&g.icon, 15.0, TEXT_MUTED);
                    }
                    b.add(El::text(&label(g), BODY, TEXT).cut().grow());
                    let tip = if full {
                        format!("{} goals at a time", number(content.planner.max_goals))
                    } else {
                        "Take it on".into()
                    };
                    if b.button(
                        Button::new("Yes")
                            .disabled(full)
                            .tip(&tip)
                            .class("idea-yes"),
                    )
                    .clicked
                    {
                        out.push(Cmd::AcceptSuggestion(sim.id, i));
                    }
                    if icon_button(b, "icon.ui.close", "Not now") {
                        out.push(Cmd::DismissSuggestion(sim.id, i));
                    }
                });
            }
        }

        if !full {
            self.add_form(b, d, sim, out);
        }

        let wishes: Vec<_> = plan
            .home_wishes
            .iter()
            .filter(|w| w.fix.as_deref().is_none_or(|f| broken(d, f).is_some()))
            .map(|w| describe_home_wish(content, w))
            .collect();
        if !plan.wishes.is_empty() || !wishes.is_empty() {
            heading(b, "Wishes");
            for w in &wishes {
                b.with(El::row().key(("wish", &w.key)).w_full().gap(8.0), |b| {
                    b.icon(&w.icon, 15.0, TEXT_MUTED);
                    b.add(El::text(&w.text, BODY, TEXT).wrapped().grow());
                    match &w.action {
                        Some(a) => {
                            let words = match a {
                                WishAction::Catalog { .. } => "Find in catalog".to_string(),
                                WishAction::Build => "Build".to_string(),
                                WishAction::Repair(def) => {
                                    match broken(d, def).and_then(|o| o.repair_cost) {
                                        Some(c) if !d.creative => format!(
                                            "Repair · {}",
                                            money(c, &content.economy.currency)
                                        ),
                                        _ => "Repair".to_string(),
                                    }
                                }
                            };
                            if b.button(Button::new(&words)).clicked {
                                match a {
                                    WishAction::Catalog { label, defs } => {
                                        out.push(Cmd::OpenCatalog {
                                            label: format!("For {name}: {label}"),
                                            activity: None,
                                            defs: defs.clone(),
                                        })
                                    }
                                    WishAction::Build => out.push(Cmd::Build),
                                    WishAction::Repair(def) => {
                                        if let Some(o) = broken(d, def) {
                                            out.push(Cmd::Repair(o.id));
                                        }
                                    }
                                }
                            }
                        }
                        None => {
                            b.label("Someone should tidy up", SMALL, TEXT_MUTED);
                        }
                    }
                });
            }
            for (activity, skill) in &plan.wishes {
                let words = activity_label(content, activity, skill.as_deref()).to_lowercase();
                b.with(
                    El::row().key(("place", activity, skill)).w_full().gap(8.0),
                    |b| {
                        b.add(
                            El::text(&format!("Somewhere to {words}"), BODY, TEXT)
                                .cut()
                                .grow(),
                        );
                        if b.button(Button::new("Find in catalog")).clicked {
                            out.push(Cmd::OpenCatalog {
                                label: format!(
                                    "For {name}: {}",
                                    activity_label(content, activity, skill.as_deref())
                                ),
                                activity: Some((activity.clone(), skill.clone())),
                                defs: Vec::new(),
                            });
                        }
                    },
                );
            }
        }
    }

    fn add_form(&mut self, b: &mut Build, d: &Data, sim: &SimView, out: &mut Vec<Cmd>) {
        let content = d.content;
        let adult = sim.age.is_none_or(|a| content.is_adult(a));
        let allowed: Vec<_> = content
            .goals
            .iter()
            .filter(|g| adult || !GROWN_UP.contains(&g.kind))
            .collect();
        heading(b, "Add a goal");
        let mut names: Vec<String> = vec!["Add a goal…".into()];
        names.extend(allowed.iter().map(|g| {
            g.label
                .replace("{skill}", "a skill")
                .replace("{n}", "N")
                .replace("{category}", "a field")
                .replace("$N", "money")
                .replace("a {object}", "something")
        }));
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.def = self.def.min(allowed.len());
        b.select("New goal", &refs, &mut self.def);
        let Some(goal) = self.def.checked_sub(1).and_then(|i| allowed.get(i)) else {
            return;
        };
        let kind = goal.kind;
        let skills: Vec<&str> = content.skills.iter().map(|s| s.label.as_str()).collect();
        self.skill = self.skill.min(skills.len().saturating_sub(1));
        // A sensible target for the kind of goal picked (again when the resident or the skill changes).
        let at = (sim.id.to_bits(), self.def, self.skill);
        if self.set_for != Some(at) {
            self.set_for = Some(at);
            let have = sim.skills.get(self.skill).copied().unwrap_or(0.0).floor();
            let target = match kind {
                GoalKind::Skill => Some((have + 2.0).min(10.0)),
                GoalKind::Friends => Some(3.0),
                GoalKind::Funds => Some(5000.0),
                GoalKind::JobLevel => {
                    Some((sim.job.as_ref().map_or(0.0, |j| j.level) + 3.0).min(10.0))
                }
                _ => None,
            };
            if let Some(t) = target {
                self.target = number(t);
            }
        }
        let wants_target = matches!(
            kind,
            GoalKind::Skill | GoalKind::Friends | GoalKind::Funds | GoalKind::JobLevel
        );
        if kind == GoalKind::Skill {
            b.select("Skill", &skills, &mut self.skill);
        }
        if goal.label.contains("{category}") {
            let fields: Vec<&str> = content
                .career_categories
                .iter()
                .map(|c| c.label.as_str())
                .collect();
            self.category = self.category.min(fields.len().saturating_sub(1));
            b.select("Field", &fields, &mut self.category);
        }
        if kind == GoalKind::Own {
            self.pick_object(b, d);
        }
        if wants_target {
            b.field(Field::new("Target").kind("number"), &mut self.target);
        }
        let ready = kind != GoalKind::Own || !self.object.is_empty();
        if b.button(Button::new("Add").primary().disabled(!ready))
            .clicked
            && ready
        {
            out.push(Cmd::AddGoal(
                sim.id,
                GoalIn {
                    def: goal.id.clone(),
                    skill: (kind == GoalKind::Skill)
                        .then(|| content.skills.get(self.skill).map(|s| s.id.clone()))
                        .flatten(),
                    category: goal
                        .label
                        .contains("{category}")
                        .then(|| {
                            content
                                .career_categories
                                .get(self.category)
                                .map(|c| c.id.clone())
                        })
                        .flatten(),
                    object: (kind == GoalKind::Own).then(|| self.object.clone()),
                    target: wants_target.then(|| self.target()),
                },
            ));
            self.def = 0;
            self.object.clear();
        }
    }

    /// What can be wanted: everything for sale that can be used, found by a search (a list of 200 is no select).
    fn pick_object(&mut self, b: &mut Build, d: &Data) {
        let content = d.content;
        b.field(
            Field::new("Search items")
                .kind("search")
                .placeholder("Search items"),
            &mut self.query,
        );
        let q = self.query.trim().to_lowercase();
        let found: Vec<_> = content
            .object_list
            .iter()
            .filter(|o| o.price.is_some() && !o.interactions.is_empty())
            .filter(|o| q.is_empty() || o.name.to_lowercase().contains(&q))
            .collect();
        if !self.object.is_empty()
            && let Some(o) = content.object(&self.object)
        {
            b.label(&format!("Picked: {}", o.name), SMALL, TEXT);
        }
        b.with(
            El::column()
                .key("found")
                .w_full()
                .h(150.0)
                .fixed()
                .bg(SURFACE_MUTED, RADIUS_SM),
            |b| {
                b.rows(
                    El::column().key("items").role("listbox").named("Items"),
                    found.len(),
                    30.0,
                    |b, i| {
                        let o = found[i];
                        let price = money(o.price.unwrap_or(0.0), &content.economy.currency);
                        let words = format!("{} · {price}", o.name);
                        let on = self.object == o.id;
                        let row = El::row()
                            .pad_xy(10.0, 0.0)
                            .h_full()
                            .w_full()
                            .align(AlignItems::CENTER)
                            .bg(if on { ACCENT_SOFT } else { CLEAR }, 8.0)
                            .access(crate::a11y::Kind::Button, &words)
                            .role("option")
                            .attr("aria-selected", on.to_string())
                            .sense(
                                crate::layout::sense::CLICK
                                    | crate::layout::sense::HOVER
                                    | crate::layout::sense::FOCUS,
                            );
                        let r = b.with(row, |b| {
                            b.add(El::text(&words, BODY, TEXT).cut());
                        });
                        if r.clicked {
                            self.object.clone_from(&o.id);
                        }
                    },
                );
            },
        );
    }
}

fn broken<'a>(d: &'a Data, def: &str) -> Option<&'a Broken> {
    d.broken.iter().find(|o| o.def == def)
}
