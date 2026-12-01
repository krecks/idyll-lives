//! The weekly calendar (`web/src/ui/planner/WeekGrid.svelte`): 7 day columns by 24 hours. Blocks are dragged to
//! move (also to other days), resized from their bottom edge, clicked to select, and moved by the keys; a click on
//! an empty slot is the planner's (it adds the chosen activity there). Read-only layers: the household's template
//! (tinted, dimmed where skipped), work shifts, and how this week's blocks went.
//!
//! A drag is shown from the pointer's distance and committed when it ends, so nothing is sent while the block is
//! held: the list only changes when it is dropped.

use super::{hex, mix_white};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El, Id};
use crate::layout::sense;
use crate::layout::taffy::prelude::{LengthPercentageAuto, Position, Rect};
use crate::paint::Color;
use crate::text::Style;
use client_base::content_index::Content;
use client_base::protocol_ui::{BlockStatus, BlockView, Routine, RoutineIn};
use client_logic::format::WEEKDAYS;
use client_logic::planner::{
    DAY, SNAP, activity_color, activity_label, conflicts, duration, hhmm, segments, status_text,
    weekday,
};
use std::collections::HashMap;

pub const HOUR: f32 = 26.0;
const PX: f32 = HOUR / 60.0;
const LABELS: f32 = 48.0;

/// A work shift as a grey layer.
pub struct Work {
    pub days: Vec<f64>,
    pub start: f64,
    pub minutes: f64,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Move,
    Resize,
}

/// What the grid keeps between builds: who is who (to see a held block before it is built), and where it is.
#[derive(Default)]
pub struct Memo {
    held: HashMap<Id, (usize, Mode)>,
    /// The body of the days and the window it scrolls in (interface pixels), as of the last `refresh`.
    pub body: Option<[f32; 4]>,
    pub view: Option<[f32; 4]>,
    ids: Option<(Id, Id)>,
    scrolled: bool,
}

pub struct Week<'a> {
    pub content: &'a Content,
    pub routines: &'a [RoutineIn],
    pub template: &'a [Routine],
    pub skipped: &'a [f64],
    pub work: Option<&'a Work>,
    /// This and last week's blocks, for how they went.
    pub runs: &'a [BlockView],
    pub today: f64,
    pub h24: bool,
    /// Whose week (the name in a block's reason).
    pub name: &'a str,
}

/// What happened on the grid.
#[derive(Default)]
pub struct Edit {
    pub list: Option<Vec<RoutineIn>>,
    pub select: Option<Option<usize>>,
    /// A click on an empty slot: the day and the minute.
    pub slot: Option<(usize, f64)>,
}

/// A block this short cuts its words at its edge; a taller one has room for them (and one clip less is one draw
/// less in pass 14: every clip is a run of its own).
const SHORT: f32 = 20.0;

trait Clipped {
    fn clipped(self, clip: bool) -> Self;
}

impl Clipped for El {
    fn clipped(self, clip: bool) -> El {
        if clip { self.clip() } else { self }
    }
}

/// `el` over day column `day` of the body, `top` pixels down and `height` high, a little in from the column's sides.
fn at_day(el: El, day: usize, top: f32, height: f32) -> El {
    el.style(move |s| {
        s.position = Position::Absolute;
        s.inset = Rect {
            left: LengthPercentageAuto::percent(day as f32 / 7.0),
            right: LengthPercentageAuto::percent((6 - day) as f32 / 7.0),
            top: LengthPercentageAuto::length(top),
            bottom: LengthPercentageAuto::auto(),
        };
        s.margin = Rect {
            left: LengthPercentageAuto::length(2.0),
            right: LengthPercentageAuto::length(2.0),
            top: LengthPercentageAuto::length(0.0),
            bottom: LengthPercentageAuto::length(0.0),
        };
    })
    .h(height)
}

fn longest(content: &Content, activity: &str) -> f64 {
    if content.activity(activity).and_then(|a| a.sleep) == Some(true) {
        content.planner.max_sleep_minutes
    } else {
        content.planner.max_minutes
    }
}

/// The days of a block moved `by` days over (a week is a ring).
pub fn rotate(days: f64, by: i32) -> f64 {
    let d = days as i32;
    let k = by.rem_euclid(7);
    f64::from(((d << k) | (d >> (7 - k))) & 0x7f)
}

/// The day column and the snapped minute under a point; None outside the window.
pub fn slot_at(body: [f32; 4], view: [f32; 4], at: [f32; 2]) -> Option<(usize, f64)> {
    if at[0] < body[0] || at[0] > body[0] + body[2] || at[1] < view[1] || at[1] > view[1] + view[3]
    {
        return None;
    }
    let day = (((at[0] - body[0]) / body[2] * 7.0).floor() as usize).min(6);
    let minute = (f64::from((at[1] - body[1]) / PX) / SNAP).floor() * SNAP;
    Some((day, minute.clamp(0.0, DAY - SNAP)))
}

/// A block as it is after a drag of `by` pixels (`col`: a day column's width).
pub fn dragged(content: &Content, r: &RoutineIn, mode: Mode, by: [f32; 2], col: f32) -> RoutineIn {
    let dm = (f64::from(by[1] / PX) / SNAP).round() * SNAP;
    let mut r = r.clone();
    match mode {
        Mode::Resize => r.minutes = (r.minutes + dm).clamp(SNAP, longest(content, &r.activity)),
        Mode::Move => {
            r.start = (r.start + dm).clamp(0.0, DAY - SNAP);
            if col > 0.0 {
                r.days = rotate(r.days, (by[0] / col).round() as i32);
            }
        }
    }
    r
}

const MARKS: [(BlockStatus, &str, Color); 5] = [
    (BlockStatus::Kept, "ok", GOOD),
    (BlockStatus::Cut, "1/2", WARN),
    (BlockStatus::Skipped, "x", BAD),
    (BlockStatus::NoPlace, "!", BAD),
    (BlockStatus::Active, "now", ACCENT),
];

impl Memo {
    /// Where the body and its window are now (a scroll moves them without a build).
    pub fn refresh(&mut self, ui: &crate::kit::Ui) {
        if let Some((body, view)) = self.ids {
            self.body = ui.rect(body);
            self.view = ui.rect(view);
        }
    }

    /// The week.
    pub fn week(&mut self, b: &mut Build, w: &Week, selected: Option<usize>) -> Edit {
        let mut edit = Edit::default();
        let content = w.content;
        // The block that is held (it went down on one of last build's) and how far it was taken.
        let held = b.ui.press.filter(|p| p.moved).and_then(|p| {
            let (i, mode) = *self.held.get(&p.id)?;
            let at = b.pointer();
            Some((i, mode, [at[0] - p.at[0], at[1] - p.at[1]]))
        });
        let col_width = self.body.map_or(0.0, |r| r[2] / 7.0);
        let mut shown: Vec<RoutineIn> = w.routines.to_vec();
        if let Some((i, mode, by)) = held
            && i < shown.len()
        {
            shown[i] = dragged(content, &shown[i], mode, by, col_width);
        }
        let bad = conflicts(&shown);
        let mut ids = HashMap::new();

        let frame = El::column()
            .key("week")
            .w_full()
            .bg(SURFACE, RADIUS_MD)
            .shadow(SHADOW_SM)
            .clip()
            .role("group")
            .named("Week");
        b.with(frame, |b| {
            // The day names.
            b.with(El::row().key("days").w_full().pad_xy(0.0, 7.0), |b| {
                b.add(El::new().key("gap").w(LABELS).fixed());
                for (i, d) in WEEKDAYS.iter().enumerate() {
                    let today = i == weekday(w.today) as usize;
                    b.add(
                        El::text(
                            &d.to_uppercase(),
                            EYEBROW,
                            if today { ACCENT } else { TEXT_MUTED },
                        )
                        .key(i)
                        .grow()
                        .centered(),
                    );
                }
            });
            b.add(
                El::new()
                    .key("rule")
                    .w_full()
                    .h(1.0)
                    .fixed()
                    .bg(HAIRLINE, 0.0),
            );
            let height = (b.canvas()[1] * 0.58).min(540.0);
            let scroller = b.scroll(El::column().key("scroller").max_h(height).w_full(), |b| {
                let grid = El::row().key("grid").w_full().h(24.0 * HOUR).fixed();
                b.with(grid, |b| {
                    // The hours.
                    b.with(El::new().key("hours").w(LABELS).h_full().fixed(), |b| {
                        for h in 0..24 {
                            let top = if h == 0 { 0.0 } else { h as f32 * HOUR - 6.0 };
                            b.add(
                                El::text(
                                    &hhmm(f64::from(h) * 60.0, w.h24),
                                    Style::new(10.0, 500).tabular(),
                                    TEXT_MUTED,
                                )
                                .key(h)
                                .absolute(
                                    None,
                                    Some(top),
                                    Some(8.0),
                                    None,
                                ),
                            );
                        }
                    });
                    let body = El::new()
                        .key("body")
                        .grow()
                        .h_full()
                        .clickable()
                        .access(Kind::Box, "")
                        .role("group")
                        .named("Calendar");
                    let r = b.open(body);
                    if r.clicked
                        && let (Some(body), Some(view)) = (r.rect, self.view)
                    {
                        edit.slot = slot_at(body, view, b.pointer());
                        if edit.slot.is_none() {
                            edit.select = Some(None);
                        }
                    }
                    self.body = r.rect;
                    for h in 0..24 {
                        b.add(
                            El::new()
                                .key(("line", h))
                                .absolute(Some(0.0), Some(h as f32 * HOUR), Some(0.0), None)
                                .h(1.0)
                                .bg(HAIRLINE, 0.0)
                                .through(),
                        );
                    }
                    for c in 0..7usize {
                        let col = at_day(El::new().key(("col", c)), c, 0.0, 24.0 * HOUR)
                            .style(|s| s.margin = Rect::zero())
                            .through();
                        let col = if c == weekday(w.today) as usize {
                            col.bg(ACCENT_SOFT, 0.0)
                        } else {
                            col
                        };
                        b.with(col, |b| {
                            b.add(
                                El::new()
                                    .key("edge")
                                    .absolute(Some(0.0), Some(0.0), None, Some(0.0))
                                    .w(1.0)
                                    .bg(HAIRLINE, 0.0)
                                    .through(),
                            );
                        });
                    }
                    self.blocks(b, w, selected, &shown, &bad, &mut ids, &mut edit);
                    b.close();
                });
            });
            self.view = scroller.rect;
            if let Some(ids) = &mut self.ids {
                ids.1 = scroller.id;
            }
            // The view starts at 06:00 (once the first layout has said how far it can scroll).
            if !self.scrolled {
                match b.ui.kept.get(&scroller.id).map(|k| k.node) {
                    Some(node) if scroller.rect.is_some() => {
                        self.scrolled = true;
                        b.ui.scroll_to(node, 6.0 * HOUR - 4.0);
                    }
                    _ => b.ui.animating = true,
                }
            }
        });
        self.held = ids;
        edit
    }

    /// The pieces of the week, over the day columns: work, the household's blocks, then the resident's own.
    #[allow(clippy::too_many_arguments)]
    fn blocks(
        &mut self,
        b: &mut Build,
        w: &Week,
        selected: Option<usize>,
        shown: &[RoutineIn],
        bad: &[usize],
        ids: &mut HashMap<Id, (usize, Mode)>,
        edit: &mut Edit,
    ) {
        let content = w.content;
        let week_start = w.today - weekday(w.today);
        let run_of = |id: Option<f64>, household: bool, col: usize| {
            let id = id?;
            w.runs.iter().rev().find(|r| {
                r.routine == id && r.household == household && r.day == week_start + col as f64
            })
        };
        let place = |from: f64, to: f64| -> (f32, f32) {
            (from as f32 * PX, ((to - from) as f32 * PX).max(1.0))
        };

        if let Some(work) = w.work {
            for (k, s) in work
                .days
                .iter()
                .flat_map(|d| {
                    segments(&RoutineIn {
                        id: None,
                        activity: String::new(),
                        skill: None,
                        days: f64::from(1 << (*d as i32)),
                        start: work.start,
                        minutes: work.minutes,
                    })
                })
                .enumerate()
            {
                let (top, height) = place(s.from, s.to);
                let ink = [0.47, 0.5, 0.58, 1.0];
                b.with(
                    at_day(El::column().key(("work", k)), s.day as usize, top, height)
                        .pad_xy(6.0, 3.0)
                        .clipped(s.head && height < SHORT)
                        .bg([0.47, 0.5, 0.58, 0.16], 7.0)
                        .border(1.0, [0.47, 0.5, 0.58, 0.3])
                        .through(),
                    |b| {
                        if s.head {
                            b.add(
                                El::text(&work.label, Style::new(11.0, 650), ink)
                                    .cut()
                                    .leading(1.2),
                            );
                        }
                    },
                );
            }
        }

        for r in w.template {
            let off = w.skipped.contains(&r.id);
            let tint = hex(activity_color(content, &r.activity));
            let as_in = RoutineIn {
                id: Some(r.id),
                activity: r.activity.clone(),
                skill: r.skill.clone(),
                days: r.days,
                start: r.start,
                minutes: r.minutes,
            };
            for (k, s) in segments(&as_in).iter().enumerate() {
                let (top, height) = place(s.from, s.to);
                let alpha = if off { 0.35 } else { 1.0 };
                let tip = format!(
                    "Household: {} {}, {}{}",
                    activity_label(content, &r.activity, r.skill.as_deref()),
                    hhmm(r.start, w.h24),
                    duration(r.minutes),
                    if off { " (skipped)" } else { "" }
                );
                let el = at_day(
                    El::column().key(("shared", r.id as i64, k)),
                    s.day as usize,
                    top,
                    height,
                )
                .pad_xy(6.0, 3.0)
                .clipped(s.head && height < SHORT)
                .bg([tint[0], tint[1], tint[2], 0.22 * alpha], 7.0)
                .border(1.0, [tint[0], tint[1], tint[2], 0.7 * alpha])
                .through()
                .tip(&tip);
                b.with(el, |b| {
                    if s.head {
                        b.add(
                            El::text(
                                &activity_label(content, &r.activity, r.skill.as_deref()),
                                Style::new(11.0, 650),
                                [TEXT[0], TEXT[1], TEXT[2], alpha],
                            )
                            .cut()
                            .leading(1.2),
                        );
                        if let Some(run) = run_of(Some(r.id), true, s.day as usize) {
                            mark(b, run, content, w.name);
                        }
                    }
                });
            }
        }

        for (i, r) in shown.iter().enumerate() {
            let tint = hex(activity_color(content, &r.activity));
            let label = activity_label(content, &r.activity, r.skill.as_deref());
            for (k, s) in segments(r).iter().enumerate() {
                let (top, height) = place(s.from, s.to);
                let name = format!(
                    "{label}, {} {}, {}{}",
                    WEEKDAYS[s.start_day as usize],
                    hhmm(r.start, w.h24),
                    duration(r.minutes),
                    if s.head { "" } else { " (next day)" }
                );
                let own = (i, k);
                let id = b.id_of(own);
                ids.insert(id, (i, Mode::Move));
                let is_selected = selected == Some(i);
                let is_bad = bad.contains(&i);
                let mut el = at_day(El::column().key(own), s.day as usize, top, height)
                    .pad_xy(6.0, 3.0)
                    .clipped(s.head && height < SHORT)
                    .bg(mix_white(tint, 0.18), 7.0)
                    .access(Kind::Button, &name)
                    .attr("aria-pressed", is_selected.to_string())
                    .sense(sense::CLICK | sense::DRAG | sense::HOVER | sense::FOCUS | sense::KEYS);
                if is_selected {
                    el = el.border(2.0, tint).shadow(SHADOW_MD);
                }
                if is_bad {
                    el = el.border(2.0, BAD);
                }
                let mut response = None;
                let r_in = r.clone();
                let resp = b.with(el, |b| {
                    if s.head {
                        b.add(
                            El::text(&label, Style::new(11.0, 650), TEXT_INVERSE)
                                .cut()
                                .leading(1.2),
                        );
                        if r_in.minutes >= 90.0 {
                            let t = format!(
                                "{}-{}",
                                hhmm(r_in.start, w.h24),
                                hhmm(r_in.start + r_in.minutes, w.h24)
                            );
                            b.add(
                                El::text(&t, Style::new(11.0, 500).tabular(), TEXT_INVERSE)
                                    .cut()
                                    .leading(1.2),
                            );
                        }
                        if let Some(run) = run_of(r_in.id, false, s.day as usize) {
                            mark(b, run, content, w.name);
                        }
                    }
                    if (s.head && r_in.start + r_in.minutes <= DAY) || (!s.head) {
                        let hid = b.id_of("handle");
                        ids.insert(hid, (i, Mode::Resize));
                        let handle = b.add(
                            El::new()
                                .key("handle")
                                .absolute(Some(0.0), None, Some(0.0), Some(0.0))
                                .h(7.0)
                                .sense(sense::DRAG | sense::HOVER),
                        );
                        response = Some(handle);
                    }
                });
                let mut touched = resp.pressed || resp.clicked;
                if let Some(handle) = &response {
                    touched |= handle.pressed;
                    if let Some(by) = handle.dropped {
                        let mut list = w.routines.to_vec();
                        list[i] = dragged(content, &list[i], Mode::Resize, by, 0.0);
                        edit.list = Some(list);
                    }
                }
                if touched {
                    edit.select = Some(Some(i));
                }
                if let Some(by) = resp.dropped {
                    let mut list = w.routines.to_vec();
                    let col = self.body.map_or(0.0, |r| r[2] / 7.0);
                    list[i] = dragged(content, &list[i], Mode::Move, by, col);
                    edit.list = Some(list);
                }
                if !resp.keys.is_empty() {
                    // (Keys that came within one frame all count, in order; a removed block takes no more.)
                    let mut list = w.routines.to_vec();
                    let mut changed = false;
                    for key in &resp.keys {
                        changed |= key_edit(content, &mut list, i, key);
                        if list.len() < w.routines.len() {
                            edit.select = Some(None);
                            break;
                        }
                    }
                    if changed {
                        edit.list = Some(list);
                    }
                }
            }
        }
    }
}

/// A key on a focused block: ↑ ↓ move it by a step, Shift ↑ ↓ lengthen or shorten it, ← → another day, Delete
/// removes it. Whether the list changed.
pub fn key_edit(content: &Content, list: &mut Vec<RoutineIn>, i: usize, key: &str) -> bool {
    let (shift, plain) = match key.strip_prefix("Shift+") {
        Some(plain) => (true, plain),
        None => (false, key),
    };
    let r = &mut list[i];
    match plain {
        "Delete" | "Backspace" => {
            list.remove(i);
        }
        "ArrowUp" | "ArrowDown" => {
            let d = if plain == "ArrowUp" { -SNAP } else { SNAP };
            if shift {
                r.minutes = (r.minutes + d).clamp(SNAP, longest(content, &r.activity));
            } else {
                r.start = (r.start + d).clamp(0.0, DAY - SNAP);
            }
        }
        "ArrowLeft" | "ArrowRight" => {
            r.days = rotate(r.days, if plain == "ArrowLeft" { -1 } else { 1 });
        }
        _ => return false,
    }
    true
}

/// How a block went, in a small badge in its corner.
fn mark(b: &mut Build, run: &BlockView, content: &Content, name: &str) {
    let Some((_, word, tone)) = MARKS.iter().find(|m| m.0 == run.status) else {
        return;
    };
    let reason = client_logic::planner::reason_text(content, run.reason.as_ref(), name);
    let tip = if reason.is_empty() {
        status_text(run.status).to_string()
    } else {
        format!("{}: {reason}", status_text(run.status))
    };
    let badge = El::row()
        .key("mark")
        .absolute(None, Some(3.0), Some(4.0), None)
        .center()
        .h(15.0)
        .pad_xy(5.0, 0.0)
        .bg([1.0, 1.0, 1.0, 0.92], RADIUS_PILL)
        .tip(&tip)
        .through();
    b.with(badge, |b| {
        b.add(El::text(word, Style::new(9.5, 800), *tone).leading(1.2));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_rotate_round_the_week() {
        // Monday one day on is Tuesday; Sunday one on is Monday; Monday one back is Sunday; Mon-Fri two on is Wed-Sun.
        assert_eq!(rotate(1.0, 1), 2.0);
        assert_eq!(rotate(64.0, 1), 1.0);
        assert_eq!(rotate(1.0, -1), 64.0);
        assert_eq!(rotate(31.0, 2), 124.0);
        assert_eq!(rotate(127.0, 3), 127.0);
        assert_eq!(rotate(5.0, 7), 5.0);
    }

    #[test]
    fn a_point_is_a_day_and_a_snapped_minute() {
        let body = [100.0, 50.0, 700.0, 624.0];
        let view = [100.0, 50.0, 700.0, 300.0];
        // Day 3 (x 300..400 is day 2; 400..500 is day 3), 08:07 is 487 minutes -> 480.
        let y = 50.0 + 487.0 * PX;
        assert_eq!(slot_at(body, view, [450.0, y]), Some((3, 480.0)));
        assert_eq!(slot_at(body, view, [99.0, y]), None);
        assert_eq!(slot_at(body, view, [450.0, 400.0]), None);
        assert_eq!(slot_at(body, view, [800.0, y]), Some((6, 480.0)));
    }
}
