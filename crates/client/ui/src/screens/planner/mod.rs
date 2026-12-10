//! The planner and goals: each
//! resident's week (routine blocks they are strongly nudged toward) and life goals, plus the household's template
//! that everyone follows. Edits apply as they are made: a change shows at once and is sent 300 ms after the last one
//! (never while two blocks overlap).
//!
//! The screen takes what the game knows as `Data` and says what it wants as `Cmd`s (`Planner::take`): the session
//! shows `Planner::view` in its frame, passes the `Cmd`s on to the sim, and asks `Planner::due` for a frame
//! when a send is waiting.

mod goals;
mod grid;
pub mod sample;
pub mod words;

pub use grid::{HOUR, Work, rotate, slot_at};
pub use words::{WishAction, WishInfo, describe_home_wish, goal_text};

use crate::kit::theme::*;
use crate::kit::{Build, Button, El, Field, Tone};
use crate::layout::taffy::AlignItems;
use crate::paint::Color;
use client_base::content_index::Content;
use client_base::protocol_ui::{GoalIn, Routine, RoutineIn, SimView};
use client_logic::format::WEEKDAYS;
use client_logic::planner::{DAY, SNAP, activity_color, activity_label, conflicts, duration, hhmm};
use serde::Serialize;

/// A colour from "#rrggbb".
pub(crate) fn hex(s: &str) -> Color {
    crate::paint::rgb(
        u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0),
        1.0,
    )
}

/// `c` lightened by `by` towards white.
pub(crate) fn mix_white(c: Color, by: f32) -> Color {
    mix(c, [1.0; 4], by)
}

/// A thing at home that is worn out (a fix wish shows while it is still broken).
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    pub id: f64,
    pub def: String,
    pub repair_cost: Option<f64>,
}

/// What the screen shows.
pub struct Data<'a> {
    pub content: &'a Content,
    /// Everyone in the player's household who plans their days (not babies).
    pub sims: &'a [SimView],
    pub household: &'a [Routine],
    /// Game day (from 1).
    pub day: f64,
    pub clock24h: bool,
    /// Creative mode: repairs are free.
    pub creative: bool,
    pub broken: &'a [Broken],
    /// Where resident `id`'s portrait is in `live::PORTRAITS_IMAGE`, once drawn.
    pub portrait: &'a dyn Fn(f64) -> Option<[f32; 4]>,
}

/// What the screen asks the game to do.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Cmd {
    /// A resident's week (None: the household's).
    SetRoutines(Option<f64>, Vec<RoutineIn>),
    SkipHousehold {
        sim: f64,
        routine: f64,
        skip: bool,
    },
    AddGoal(f64, GoalIn),
    RemoveGoal(f64, usize),
    MoveGoal(f64, usize, usize),
    AcceptSuggestion(f64, usize),
    DismissSuggestion(f64, usize),
    AcceptPurchase(f64),
    DeclinePurchase(f64),
    /// The catalog narrowed to what helps: objects (`defs`) or what lets `activity` (and its skill) be done.
    OpenCatalog {
        label: String,
        activity: Option<(String, Option<String>)>,
        defs: Vec<String>,
    },
    /// Build mode (the planner closes).
    Build,
    Repair(f64),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
struct Tool {
    activity: String,
    skill: Option<String>,
}

/// A whole week in one go: activity, skill, days (bit 0 Monday), start, minutes.
type Preset = (
    &'static str,
    &'static [(&'static str, Option<&'static str>, u32, u32, u32)],
);
const PRESETS: [Preset; 4] = [
    (
        "Early bird",
        &[
            ("sleep", None, 0x7f, 22 * 60, 8 * 60),
            ("workout", None, 0x1f, 6 * 60 + 30, 45),
            ("read", None, 0x7f, 20 * 60, 60),
        ],
    ),
    (
        "Night owl",
        &[
            ("sleep", None, 0x7f, 60, 9 * 60),
            ("fun", None, 0x7f, 22 * 60, 120),
        ],
    ),
    (
        "Fitness",
        &[
            ("workout", None, 0x15, 7 * 60, 60),
            ("train", Some("endurance"), 0x2a, 18 * 60, 60),
            ("eat", None, 0x7f, 19 * 60 + 15, 45),
        ],
    ),
    (
        "Homebody",
        &[
            ("cook", None, 0x7f, 18 * 60, 60),
            ("relax", None, 0x7f, 20 * 60, 120),
            ("garden", None, 0x60, 10 * 60, 90),
        ],
    ),
];

/// Send 300 ms after the last edit; take what the sim says again 400 ms after that.
const SEND_MS: f64 = 300.0;
const SYNC_MS: f64 = 400.0;

#[derive(Clone, Debug, PartialEq)]
enum PendingReplace {
    Preset(usize),
    Copy {
        label: String,
        routines: Vec<RoutineIn>,
    },
}

#[derive(Default)]
pub struct Planner {
    pub open: bool,
    /// Whose plan: a resident's id, None for the household's.
    pub for_: Option<f64>,
    /// Who is shown (`for_`, or the household when that resident is gone or is a baby).
    who: Option<f64>,
    /// Edits not taken by the sim yet.
    local: Option<Vec<RoutineIn>>,
    selected: Option<usize>,
    send_at: Option<f64>,
    sync_at: Option<f64>,
    tool: Option<Tool>,
    train: usize,
    grid: grid::Memo,
    start_text: String,
    start_focus: bool,
    replace: Option<PendingReplace>,
    confirm_discard: bool,
    /// A household block just skipped or taken back: (resident, block, skipped, until when it is shown as asked).
    skips: Vec<(f64, f64, bool, f64)>,
    form: goals::Form,
    out: Vec<Cmd>,
}

/// "7:30", "07:30" or "0730" as a minute of the day on a quarter hour.
pub fn parse_clock(s: &str) -> Option<f64> {
    let s = s.trim();
    let (h, m) = match s.split_once(':') {
        Some(parts) => parts,
        None if s.len() > 2 => s.split_at(s.len() - 2),
        None => (s, "0"),
    };
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then(|| ((f64::from(h * 60 + m) / SNAP).round() * SNAP) % DAY)
}

impl Planner {
    /// Opens on a resident (None: the household's plan).
    pub fn show(&mut self, whose: Option<f64>) {
        self.open = true;
        self.for_ = whose;
        self.local = None;
        self.selected = None;
        self.replace = None;
        self.confirm_discard = false;
    }

    /// What the screen asked for since the last call.
    pub fn take(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.out)
    }

    /// Something is waiting for its time: the screen is to be built again at `now` or later.
    pub fn due(&self, now: f64) -> bool {
        self.open
            && (self.send_at.is_some_and(|t| now >= t)
                || self.sync_at.is_some_and(|t| now >= t)
                || self.skips.iter().any(|k| now >= k.3))
    }

    /// Whether a timer is running (the host keeps asking for frames, or calls `due`).
    pub fn pending(&self) -> bool {
        self.send_at.is_some() || self.sync_at.is_some() || !self.skips.is_empty()
    }

    fn change(&mut self, list: Vec<RoutineIn>, now: f64) {
        self.local = Some(list);
        self.send_at = Some(now + SEND_MS);
        self.sync_at = None;
    }

    /// Overlapping blocks are not sent until they are sorted out (they stay outlined).
    fn send(&mut self, now: f64) {
        self.send_at = None;
        let Some(local) = &self.local else { return };
        if conflicts(local).is_empty() {
            self.out.push(Cmd::SetRoutines(self.who, local.clone()));
        }
        self.sync_at = Some(now + SYNC_MS);
    }

    fn timers(&mut self, now: f64) {
        self.skips.retain(|k| now < k.3);
        if self.send_at.is_some_and(|t| now >= t) {
            self.send(now);
        }
        if self.sync_at.is_some_and(|t| now >= t) {
            self.sync_at = None;
            if self
                .local
                .as_deref()
                .is_none_or(|l| conflicts(l).is_empty())
            {
                self.local = None;
            }
        }
    }

    fn pick(&mut self, whom: Option<f64>, now: f64) {
        self.send(now);
        self.local = None;
        self.sync_at = None;
        self.selected = None;
        self.replace = None;
        self.confirm_discard = false;
        self.for_ = whom;
    }

    pub fn close(&mut self, now: f64) {
        self.send(now);
        self.confirm_discard = false;
        self.open = false;
        self.out.push(Cmd::Close);
    }

    /// The planner, as a dialog.
    pub fn view(&mut self, b: &mut Build, d: &Data) {
        if !self.open {
            return;
        }
        self.timers(b.now());
        let bad = self
            .local
            .as_deref()
            .is_some_and(|l| !conflicts(l).is_empty());
        if !bad {
            self.confirm_discard = false;
        }
        if b.modal("Planner", 1180.0, |b| self.body(b, d)) {
            if bad {
                self.confirm_discard = true;
            } else {
                self.close(b.now());
            }
        }
    }

    fn apply_preset(&mut self, p: usize, d: &Data, now: f64) {
        let content = d.content;
        let list: Vec<RoutineIn> = PRESETS[p]
            .1
            .iter()
            .filter(|(a, s, ..)| {
                content.activity(a).is_some() && s.is_none_or(|s| content.skill(s).is_some())
            })
            .map(|&(activity, skill, days, start, minutes)| RoutineIn {
                id: None,
                activity: activity.into(),
                skill: skill.map(String::from),
                days: f64::from(days),
                start: f64::from(start),
                minutes: f64::from(minutes),
            })
            .collect();
        self.selected = None;
        self.change(list, now);
    }

    fn body(&mut self, b: &mut Build, d: &Data) {
        let now = b.now();
        self.grid.refresh(b.ui);
        let content = d.content;
        // Opened on a baby, or on someone gone: the household's plan, shown and edited as such.
        let who = self.for_.filter(|id| d.sims.iter().any(|s| s.id == *id));
        self.who = who;
        let sim = who.and_then(|id| d.sims.iter().find(|s| s.id == id));
        let incoming: Vec<RoutineIn> = match sim {
            Some(s) => s
                .plan
                .as_ref()
                .map(|p| p.routines.iter().map(as_input).collect())
                .unwrap_or_default(),
            None => d.household.iter().map(as_input).collect(),
        };
        let routines = self.local.clone().unwrap_or(incoming);
        if self.selected.is_some_and(|i| i >= routines.len()) {
            self.selected = None;
        }
        let bad = !conflicts(&routines).is_empty();
        let mut set: Option<Vec<RoutineIn>> = None;
        let mut select: Option<Option<usize>> = None;
        let mut pick: Option<Option<f64>> = None;
        let mut out = Vec::new();

        b.with(El::column().key("planner").gap(12.0).w_full(), |b| {
            if self.confirm_discard && bad {
                let ask = El::row()
                    .key("discard")
                    .gap(8.0)
                    .pad_xy(12.0, 8.0)
                    .w_full()
                    .bg(crate::paint::faded(BAD, 0.12), RADIUS_SM)
                    .role("alertdialog")
                    .named("Discard overlapping changes?");
                b.with(ask, |b| {
                    b.add(
                        El::text(
                            "Overlapping blocks won't be saved. Discard your changes?",
                            BODY,
                            BAD,
                        )
                        .wrapped()
                        .grow(),
                    );
                    if b.button(Button::new("Keep editing")).clicked {
                        self.confirm_discard = false;
                    }
                    if b.button(Button::new("Discard & close").tone(Tone::DangerSolid))
                        .clicked
                    {
                        self.local = None;
                        self.send_at = None;
                        self.sync_at = None;
                        self.close(now);
                    }
                });
            }
            b.with(El::row().key("who").gap(6.0).wrap().role("group").named("Whose plan"), |b| {
                // (Pills with a face, `.who button`: the household's house, each resident's portrait.)
                let pill = |b: &mut Build, key: Option<f64>, name: &str, face: &dyn Fn(&mut Build)| {
                    let on = who == key;
                    let mut el = El::row()
                        .key(("who", key.map(|k| k as i64)))
                        .gap(8.0)
                        .h(36.0)
                        .pad_ltrb(5.0, 0.0, 12.0, 0.0)
                        .align(AlignItems::CENTER)
                        .fixed()
                        .bg(if on { SURFACE } else { HAIRLINE }, RADIUS_PILL)
                        .access(crate::a11y::Kind::Button, name)
                        .attr("aria-pressed", on.to_string())
                        .sense(crate::layout::sense::CLICK | crate::layout::sense::HOVER | crate::layout::sense::FOCUS);
                    if on {
                        el = el.shadow(SHADOW_SM);
                    }
                    b.with(el, |b| {
                        face(b);
                        b.add(El::text(name, crate::text::Style::new(13.0, 600), if on { ACCENT } else { TEXT }));
                    })
                    .clicked
                };
                let house = |b: &mut Build| {
                    b.with(El::new().size(26.0, 26.0).fixed().center().bg(SURFACE_MUTED, 13.0), |b| b.icon("icon.ui.home", 16.0, TEXT_MUTED));
                };
                if pill(b, None, "Everyone", &house) {
                    pick = Some(None);
                }
                for s in d.sims {
                    let face = |b: &mut Build| crate::screens::live::portrait(b, (d.portrait)(s.id), &s.name, None, 26.0);
                    if pill(b, Some(s.id), &s.name, &face) {
                        pick = Some(Some(s.id));
                    }
                }
            });
            b.with(El::row().key("main").gap(16.0).w_full().align(AlignItems::START), |b| {
                b.with(El::column().key("left").grow().gap(10.0), |b| {
                    self.palette(b, d, &routines, &mut set, &mut select, now);
                    let work = sim.and_then(|s| s.job.as_ref()).map(|j| Work {
                        days: j.days.clone(),
                        start: (j.start_hour * 60.0).round(),
                        minutes: (j.hours * 60.0).round(),
                        label: j.title.clone(),
                    });
                    let runs: Vec<_> = sim
                        .and_then(|s| s.plan.as_ref())
                        .map(|p| p.history.iter().chain(p.current.iter()).cloned().collect())
                        .unwrap_or_default();
                    let empty: Vec<f64> = Vec::new();
                    let week = grid::Week {
                        content,
                        routines: &routines,
                        template: if sim.is_some() { d.household } else { &[] },
                        skipped: sim.and_then(|s| s.plan.as_ref()).map_or(&empty, |p| &p.skip_household),
                        work: work.as_ref(),
                        runs: &runs,
                        today: d.day,
                        h24: d.clock24h,
                        name: sim.map_or("", |s| s.name.as_str()),
                    };
                    let edit = self.grid.week(b, &week, self.selected);
                    if let Some(list) = edit.list {
                        set = Some(list);
                    }
                    if let Some(s) = edit.select {
                        select = Some(s);
                    }
                    if let Some((day, minute)) = edit.slot {
                        match &self.tool {
                            Some(tool) => {
                                let t = tool.clone();
                                self.add(&routines, day, minute, &t, content, &mut set, &mut select);
                            }
                            None => select = Some(None),
                        }
                    }
                    let hint = if bad {
                        "Two blocks overlap (outlined red): move or shorten one. Nothing is saved until they don't.".to_string()
                    } else if sim.is_none() {
                        "Everyone in the household follows these blocks unless they have their own at that time, or skip one in their week.".to_string()
                    } else {
                        format!(
                            "Plans are a strong nudge: urgent needs come first, and how well {} sticks to them depends on their traits and mood. Tinted blocks are the household's; grey ones are work.",
                            sim.map_or("", |s| s.name.as_str())
                        )
                    };
                    b.add(
                        El::text(&hint, SMALL, if bad { BAD } else { TEXT_MUTED })
                            .wrapped()
                            .key("hint")
                            .access(crate::a11y::Kind::Box, &hint)
                            .role("status"),
                    );
                });
                b.with(El::column().key("side").w(320.0).fixed().gap(14.0), |b| {
                    let height = (b.canvas()[1] * 0.68).min(640.0);
                    b.scroll(El::column().key("sides").gap(14.0).max_h(height), |b| {
                        self.side(b, d, sim, &routines, &mut set, &mut select, &mut out, now);
                    });
                });
            });
        });
        self.out.extend(out);
        if let Some(list) = set {
            self.change(list, now);
        }
        if let Some(s) = select {
            self.selected = s;
        }
        if let Some(whom) = pick {
            self.pick(whom, now);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        routines: &[RoutineIn],
        day: usize,
        minute: f64,
        tool: &Tool,
        content: &Content,
        set: &mut Option<Vec<RoutineIn>>,
        select: &mut Option<Option<usize>>,
    ) {
        let sleeps = content.activity(&tool.activity).and_then(|a| a.sleep) == Some(true);
        let mut list = routines.to_vec();
        list.push(RoutineIn {
            id: None,
            activity: tool.activity.clone(),
            skill: tool.skill.clone(),
            days: f64::from(1u32 << day),
            start: minute,
            minutes: if sleeps { 480.0 } else { 60.0 },
        });
        *select = Some(Some(list.len() - 1));
        *set = Some(list);
    }

    /// The activities (click to pick, then click the calendar, or drag one there), the skill to train, the presets.
    fn palette(
        &mut self,
        b: &mut Build,
        d: &Data,
        routines: &[RoutineIn],
        set: &mut Option<Vec<RoutineIn>>,
        select: &mut Option<Option<usize>>,
        _now: f64,
    ) {
        let content = d.content;
        let skills: Vec<&str> = content.skills.iter().map(|s| s.label.as_str()).collect();
        self.train = self.train.min(skills.len().saturating_sub(1));
        let train = content.skills.get(self.train).map(|s| s.id.clone());
        let mut ghost: Option<(String, [f32; 2])> = None;
        let mut dropped: Option<Tool> = None;
        b.with(
            El::row()
                .key("palette")
                .gap(6.0)
                .wrap()
                .w_full()
                .role("toolbar")
                .named("Activities"),
            |b| {
                for a in &content.activities {
                    let active = self.tool.as_ref().is_some_and(|t| t.activity == a.id);
                    let tint = hex(activity_color(content, &a.id));
                    let ink = if active {
                        TEXT_INVERSE
                    } else {
                        mix(tint, [0.0, 0.0, 0.0, 1.0], 0.3)
                    };
                    let fill = if active {
                        tint
                    } else {
                        [tint[0], tint[1], tint[2], 0.16]
                    };
                    let skilled = a.skill == Some(true);
                    let chip = El::row()
                        .key(&a.id)
                        .gap(5.0)
                        .h(28.0)
                        .pad_xy(10.0, 0.0)
                        .fixed()
                        .bg(fill, RADIUS_PILL)
                        .access(crate::a11y::Kind::Button, &a.label)
                        .attr("aria-pressed", active.to_string())
                        .tip("Click to pick, then click the calendar (or drag it there)")
                        .sense(
                            crate::layout::sense::CLICK
                                | crate::layout::sense::DRAG
                                | crate::layout::sense::HOVER
                                | crate::layout::sense::FOCUS,
                        );
                    let r = b.with(chip, |b| {
                        b.icon(&a.icon, 13.0, ink);
                        b.add(El::text(&a.label, crate::text::Style::new(12.0, 650), ink));
                    });
                    let tool = Tool {
                        activity: a.id.clone(),
                        skill: if skilled { train.clone() } else { None },
                    };
                    if r.clicked {
                        self.tool = if active { None } else { Some(tool.clone()) };
                    }
                    if r.drag.is_some() {
                        ghost = Some((
                            activity_label(content, &a.id, tool.skill.as_deref()),
                            b.pointer(),
                        ));
                    }
                    if r.dropped.is_some() {
                        dropped = Some(tool);
                    }
                }
                if self.tool.as_ref().is_some_and(|t| {
                    content.activity(&t.activity).and_then(|a| a.skill) == Some(true)
                }) {
                    let before = self.train;
                    b.select("Skill to train", &skills, &mut self.train);
                    if before != self.train
                        && let Some(t) = &mut self.tool
                    {
                        t.skill = content.skills.get(self.train).map(|s| s.id.clone());
                    }
                }
                b.add(El::spacer());
                let mut sources: Vec<(String, Vec<RoutineIn>)> = Vec::new();
                if self.who.is_some() && !d.household.is_empty() {
                    sources.push((
                        "Everyone".to_string(),
                        d.household.iter().map(as_input).collect(),
                    ));
                }
                for s in d.sims {
                    if Some(s.id) == self.who {
                        continue;
                    }
                    let list: Vec<RoutineIn> = s
                        .plan
                        .as_ref()
                        .map(|p| p.routines.iter().map(as_input).collect())
                        .unwrap_or_default();
                    if !list.is_empty() {
                        sources.push((s.name.clone(), list));
                    }
                }
                if !sources.is_empty() {
                    let mut copy_names = vec!["Copy from…".to_string()];
                    copy_names.extend(sources.iter().map(|s| s.0.clone()));
                    let refs: Vec<&str> = copy_names.iter().map(String::as_str).collect();
                    let mut chosen = 0;
                    if b.select("Copy schedule from", &refs, &mut chosen) && chosen > 0 {
                        let (label, list) = sources[chosen - 1].clone();
                        let copied: Vec<RoutineIn> = list
                            .into_iter()
                            .map(|mut r| {
                                r.id = None;
                                r
                            })
                            .collect();
                        if routines.is_empty() {
                            self.selected = None;
                            self.change(copied, b.now());
                        } else {
                            self.replace = Some(PendingReplace::Copy {
                                label,
                                routines: copied,
                            });
                        }
                    }
                }
                let mut names = vec!["Presets…"];
                names.extend(PRESETS.iter().map(|p| p.0));
                let mut chosen = 0;
                if b.select("Presets", &names, &mut chosen) && chosen > 0 {
                    if routines.is_empty() {
                        self.apply_preset(chosen - 1, d, b.now());
                    } else {
                        self.replace = Some(PendingReplace::Preset(chosen - 1));
                    }
                }
            },
        );
        // Replacing a week asks first (in the planner: a glass dialog over this glass dialog would hide it).
        if let Some(pending) = self.replace.clone() {
            let words = match &pending {
                PendingReplace::Preset(p) => {
                    format!("Replace this week with \"{}\"?", PRESETS[*p].0)
                }
                PendingReplace::Copy { label, .. } => {
                    format!("Replace this week with {label}'s schedule?")
                }
            };
            let ask = El::row()
                .key("ask")
                .gap(8.0)
                .pad_xy(12.0, 8.0)
                .w_full()
                .bg(SURFACE_MUTED, RADIUS_SM)
                .role("alertdialog")
                .named("Replace this week?");
            b.with(ask, |b| {
                b.add(El::text(&words, BODY, TEXT).cut().grow());
                if b.button(Button::new("Cancel")).clicked {
                    self.replace = None;
                }
                if b.button(Button::new("Replace").tone(Tone::DangerSolid))
                    .clicked
                {
                    self.replace = None;
                    match pending {
                        PendingReplace::Preset(p) => self.apply_preset(p, d, b.now()),
                        PendingReplace::Copy { routines: list, .. } => {
                            self.selected = None;
                            self.change(list, b.now());
                        }
                    }
                }
            });
        }
        if let Some((words, at)) = ghost {
            let over = self
                .grid
                .body
                .zip(self.grid.view)
                .and_then(|(body, view)| slot_at(body, view, at));
            if over.is_none() {
                let tint = self
                    .tool
                    .as_ref()
                    .map_or(ACCENT, |t| hex(activity_color(content, &t.activity)));
                b.portal(
                    El::row()
                        .key("ghost")
                        .absolute(Some(at[0] - 40.0), Some(at[1] - 14.0), None, None)
                        .pad_xy(10.0, 4.0)
                        .bg(tint, RADIUS_PILL)
                        .shadow(SHADOW_MD)
                        .through(),
                    |b| {
                        b.add(El::text(
                            &words,
                            crate::text::Style::new(12.0, 650),
                            TEXT_INVERSE,
                        ));
                    },
                );
            }
        }
        if let Some(tool) = dropped
            && let Some((body, view)) = self.grid.body.zip(self.grid.view)
            && let Some((day, minute)) = slot_at(body, view, b.pointer())
        {
            self.add(routines, day, minute, &tool, content, set, select);
        }
    }

    /// The selected block's editor, or the household's blocks to skip; then the goals.
    #[allow(clippy::too_many_arguments)]
    fn side(
        &mut self,
        b: &mut Build,
        d: &Data,
        sim: Option<&SimView>,
        routines: &[RoutineIn],
        set: &mut Option<Vec<RoutineIn>>,
        select: &mut Option<Option<usize>>,
        out: &mut Vec<Cmd>,
        now: f64,
    ) {
        let content = d.content;
        if let Some(i) = self.selected.filter(|i| *i < routines.len()) {
            self.editor(b, d, routines, i, set, select);
        } else if let Some(s) = sim.filter(|_| !d.household.is_empty()) {
            let skipped = s
                .plan
                .as_ref()
                .map(|p| p.skip_household.clone())
                .unwrap_or_default();
            b.with(El::column().key("template").gap(4.0).w_full(), |b| {
                b.eyebrow("Household blocks");
                for r in d.household {
                    // (What was just asked shows at once; the sim's own answer takes over after a moment.)
                    let asked = self.skips.iter().rev().find(|k| k.0 == s.id && k.1 == r.id);
                    let off = asked.map_or_else(|| skipped.contains(&r.id), |k| k.2);
                    let mut on = !off;
                    let words = format!(
                        "{} · {}",
                        activity_label(content, &r.activity, r.skill.as_deref()),
                        hhmm(r.start, d.clock24h)
                    );
                    if b.checkbox(&words, &mut on) {
                        out.push(Cmd::SkipHousehold {
                            sim: s.id,
                            routine: r.id,
                            skip: !on,
                        });
                        self.skips.push((s.id, r.id, !on, now + SYNC_MS));
                    }
                }
            });
        }
        match sim {
            Some(s) => self.form.view(b, d, s, out),
            None => {
                b.with(El::column().key("about").gap(6.0).w_full(), |b| {
                    b.eyebrow("Everyone's week");
                    b.paragraph(
                        "Blocks here apply to every member of the household. Each resident can skip a household block from their own week.",
                        SMALL,
                        TEXT_MUTED,
                    );
                });
            }
        }
    }

    fn editor(
        &mut self,
        b: &mut Build,
        d: &Data,
        routines: &[RoutineIn],
        i: usize,
        set: &mut Option<Vec<RoutineIn>>,
        select: &mut Option<Option<usize>>,
    ) {
        let content = d.content;
        let block = &routines[i];
        let tint = hex(activity_color(content, &block.activity));
        let def = content.activity(&block.activity);
        let longest = if def.and_then(|a| a.sleep) == Some(true) {
            content.planner.max_sleep_minutes
        } else {
            content.planner.max_minutes
        };
        let train = content.skills.get(self.train).map(|s| s.id.clone());
        // The block as it will be after a change: other activity (its skill and longest follow), days, start, length.
        let mut next = block.clone();
        let mut changed = false;
        let mut remove = false;

        let card = El::column()
            .key("editor")
            .gap(8.0)
            .pad(12.0)
            .w_full()
            .bg(SURFACE, RADIUS_MD)
            .shadow(SHADOW_SM)
            .role("group")
            .named("Block");
        b.with(card, |b| {
            b.with(El::row().gap(8.0), |b| {
                b.add(El::new().size(12.0, 12.0).fixed().bg(tint, 4.0));
                b.add(
                    El::text(
                        &activity_label(content, &block.activity, block.skill.as_deref()),
                        STRONG,
                        TEXT,
                    )
                    .grow()
                    .cut(),
                );
                if b.button(Button::new("Remove").tone(Tone::Danger)).clicked {
                    remove = true;
                }
            });
            let names: Vec<&str> = content
                .activities
                .iter()
                .map(|a| a.label.as_str())
                .collect();
            let mut at = content
                .activities
                .iter()
                .position(|a| a.id == block.activity)
                .unwrap_or(0);
            if b.select("Activity", &names, &mut at) {
                next.activity = content.activities[at].id.clone();
                changed = true;
            }
            if def.and_then(|a| a.skill) == Some(true) {
                let skills: Vec<&str> = content.skills.iter().map(|s| s.label.as_str()).collect();
                let mut at = content
                    .skills
                    .iter()
                    .position(|s| Some(&s.id) == block.skill.as_ref())
                    .unwrap_or(0);
                if b.select("Skill", &skills, &mut at) {
                    next.skill = Some(content.skills[at].id.clone());
                    changed = true;
                }
            }
            b.with(
                El::row()
                    .key("days")
                    .gap(4.0)
                    .wrap()
                    .role("group")
                    .named("Days"),
                |b| {
                    for (k, day) in WEEKDAYS.iter().enumerate() {
                        let on = block.days as u32 & (1 << k) != 0;
                        if b.button(Button::new(day).pressed(on).tone(Tone::Ghost))
                            .clicked
                        {
                            // (A block keeps at least one day.)
                            let days = block.days as u32 ^ (1 << k);
                            if days != 0 {
                                next.days = f64::from(days);
                                changed = true;
                            }
                        }
                    }
                    if b.button(Button::new("Every day").tone(Tone::Ghost)).clicked {
                        next.days = 127.0;
                        changed = true;
                    }
                },
            );
            // The start, as "HH:MM" (the field shows the block's while it is not being typed in).
            let shown = hhmm(block.start, true);
            if !self.start_focus {
                self.start_text = shown;
            }
            b.with(El::row().gap(8.0), |b| {
                b.add(El::text("Starts", SMALL, TEXT_MUTED).w(60.0).fixed());
                let typed = b.field(
                    Field::new("Starts").placeholder("HH:MM").max(5),
                    &mut self.start_text,
                );
                if (typed.submitted || (self.start_focus && !typed.focused))
                    && let Some(start) = parse_clock(&self.start_text)
                    && start != block.start
                {
                    next.start = start;
                    changed = true;
                }
                if typed.submitted {
                    self.start_text = hhmm(next.start, true);
                }
                self.start_focus = typed.focused;
            });
            let mut minutes = block.minutes;
            b.with(El::row().gap(8.0), |b| {
                b.add(
                    El::text(
                        &format!("For {}", duration(block.minutes)),
                        SMALL,
                        TEXT_MUTED,
                    )
                    .w(90.0)
                    .fixed(),
                );
                if b.slider("Duration", &mut minutes, SNAP, longest, SNAP) {
                    next.minutes = minutes;
                    changed = true;
                }
            });
            b.label(
                &format!(
                    "{}-{}",
                    hhmm(block.start, d.clock24h),
                    hhmm(block.start + block.minutes, d.clock24h)
                ),
                SMALL,
                TEXT_MUTED,
            );
        });
        if remove {
            let mut list = routines.to_vec();
            list.remove(i);
            *set = Some(list);
            *select = Some(None);
        } else if changed {
            let skilled = content.activity(&next.activity).and_then(|a| a.skill) == Some(true);
            if !skilled {
                next.skill = None;
            } else if next.skill.is_none() {
                next.skill = train;
            }
            // (An 8 h sleep made another activity is cut to that one's longest, as the grid's drag is.)
            let cap = if content.activity(&next.activity).and_then(|a| a.sleep) == Some(true) {
                content.planner.max_sleep_minutes
            } else {
                content.planner.max_minutes
            };
            next.minutes = next.minutes.min(cap);
            let mut list = routines.to_vec();
            list[i] = next;
            *set = Some(list);
        }
    }
}

fn as_input(r: &Routine) -> RoutineIn {
    RoutineIn {
        id: Some(r.id),
        activity: r.activity.clone(),
        skill: r.skill.clone(),
        days: r.days,
        start: r.start,
        minutes: r.minutes,
    }
}

#[cfg(test)]
mod tests;
