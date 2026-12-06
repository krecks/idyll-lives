//! Planner blocks: a port of web/src/ui/planner/planner.ts (W0-117).

use client_base::content_index::Content;
use client_base::js::{number_to_string, round, to_int32};
use client_base::protocol_ui::{
    BlockStatus, BlockView, JobView, PlanView, ReasonCode, ReasonView, Routine, RoutineIn, SimView,
};

pub const DAY: f64 = 1440.0;
pub const WEEK: f64 = 7.0 * DAY;
/// Calendar steps: blocks start and end on quarter hours.
pub const SNAP: f64 = 15.0;

/// One colour per activity (by content order), soft enough for text on top.
const COLORS: [&str; 14] = [
    "#7b8cde", "#e8a35a", "#e07a5f", "#5fb3c9", "#5b7cfa", "#d9534f", "#9b7ede", "#e05fa4",
    "#f2c14e", "#6bbf8e", "#4caf50", "#a0826d", "#ef8fb1", "#59a5d8",
];

pub fn activity_color(content: &Content, id: &str) -> &'static str {
    let i = content
        .activities
        .iter()
        .position(|a| a.id == id)
        .unwrap_or(0);
    COLORS[i % COLORS.len()]
}

pub fn activity_label(content: &Content, id: &str, skill: Option<&str>) -> String {
    let a = content.activity(id);
    let s = skill
        .filter(|s| !s.is_empty())
        .and_then(|s| content.skill(s))
        .map(|k| k.label.as_str())
        .filter(|l| !l.is_empty());
    let base = a.map(|a| a.label.as_str()).unwrap_or(id);
    match s {
        Some(s) => format!("{base}: {s}"),
        None => base.to_string(),
    }
}

/// "18:00" (or 12-hour) from a minute of the day.
pub fn hhmm(minute: f64, h24: bool) -> String {
    let m = ((minute % DAY) + DAY) % DAY;
    let h = (m / 60.0).floor();
    let mm = format!("{:0>2}", number_to_string(round(m % 60.0)));
    if h24 {
        return format!("{:0>2}:{mm}", number_to_string(h));
    }
    format!(
        "{}:{mm} {}",
        number_to_string(((h + 11.0) % 12.0) + 1.0),
        if h < 12.0 { "am" } else { "pm" }
    )
}

pub fn duration(minutes: f64) -> String {
    let h = (minutes / 60.0).floor();
    let m = minutes % 60.0;
    let (hs, ms) = (number_to_string(h), number_to_string(m));
    if h != 0.0 && m != 0.0 {
        format!("{hs} h {ms} min")
    } else if h != 0.0 {
        format!("{hs} h")
    } else {
        format!("{ms} min")
    }
}

/// Pieces of a routine on the week grid (a block past midnight continues on the next day).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub day: f64,
    pub from: f64,
    pub to: f64,
    /// The block's first piece (its handle and label go here).
    pub head: bool,
    /// Weekday the block starts on.
    pub start_day: f64,
}

pub fn segments(r: &RoutineIn) -> Vec<Segment> {
    let mut out = Vec::new();
    for d in 0..7 {
        if to_int32(r.days) & (1 << d) == 0 {
            continue;
        }
        let df = d as f64;
        let end = r.start + r.minutes;
        out.push(Segment {
            day: df,
            from: r.start,
            to: end.min(DAY),
            head: true,
            start_day: df,
        });
        if end > DAY {
            out.push(Segment {
                day: ((d + 1) % 7) as f64,
                from: 0.0,
                to: end - DAY,
                head: false,
                start_day: df,
            });
        }
    }
    out
}

/// Whether two blocks would run at the same time (also across the week's end).
pub fn overlaps(a: &RoutineIn, b: &RoutineIn) -> bool {
    let spans = |r: &RoutineIn| -> Vec<(f64, f64)> {
        (0..7)
            .filter(|d| to_int32(r.days) & (1 << d) != 0)
            .map(|d| {
                let s = d as f64 * DAY + r.start;
                (s, s + r.minutes)
            })
            .collect()
    };
    let sb = spans(b);
    spans(a).iter().any(|&(a0, a1)| {
        sb.iter().any(|&(b0, b1)| {
            [-WEEK, 0.0, WEEK]
                .iter()
                .any(|&s| a0 < b1 + s && b0 + s < a1)
        })
    })
}

/// Ids of blocks that overlap another in the list (indexes, in the order the TS `Set` gets them).
pub fn conflicts(list: &[RoutineIn]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for i in 0..list.len() {
        for j in (i + 1)..list.len() {
            if overlaps(&list[i], &list[j]) {
                if !out.contains(&i) {
                    out.push(i);
                }
                if !out.contains(&j) {
                    out.push(j);
                }
            }
        }
    }
    out
}

/// Weekday (0 = Monday) of game day `day` (from 1).
pub fn weekday(day: f64) -> f64 {
    (day - 1.0) % 7.0
}

/// Why a block wasn't kept, in words.
pub fn reason_text(content: &Content, r: Option<&ReasonView>, name: &str) -> String {
    let Some(r) = r else { return String::new() };
    match r.code {
        ReasonCode::Trait => format!(
            "{}: not their thing",
            content
                .trait_(r.r#trait.as_deref().unwrap_or(""))
                .map(|t| t.label.as_str())
                .unwrap_or("Their nature")
        ),
        ReasonCode::Need => format!(
            "{} came first",
            content
                .needs
                .iter()
                .find(|n| Some(n.id.as_str()) == r.need.as_deref())
                .map(|n| n.label.as_str())
                .unwrap_or("A need")
        ),
        ReasonCode::Away => format!("{name} was out"),
        ReasonCode::NoPlace => "Nowhere to do it at home".to_string(),
        ReasonCode::Mood => "Not in the mood".to_string(),
    }
}

/// `STATUS_TEXT[status]`.
pub fn status_text(status: BlockStatus) -> &'static str {
    match status {
        BlockStatus::Active => "Now",
        BlockStatus::Kept => "Kept",
        BlockStatus::Cut => "Cut short",
        BlockStatus::Skipped => "Skipped",
        BlockStatus::NoPlace => "Nowhere to do it",
    }
}

/// `BlockView['status'] | 'upcoming' | 'work'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayStatus {
    Block(BlockStatus),
    Upcoming,
    Work,
}

/// A resident's day on one bar: their blocks (own first, then the household's) and work.
#[derive(Clone, Debug, PartialEq)]
pub struct DayBlock {
    pub from: f64,
    pub to: f64,
    pub activity: Option<String>,
    pub skill: Option<String>,
    pub label: String,
    pub color: String,
    pub status: DayStatus,
    pub reason: Option<ReasonView>,
}

/// `sim` is read for its `plan` and `job` only.
pub fn day_blocks(
    content: &Content,
    sim: &SimView,
    household: &[Routine],
    day: f64,
) -> Vec<DayBlock> {
    let plan: Option<&PlanView> = sim.plan.as_ref();
    let wd = weekday(day);
    let mut out: Vec<DayBlock> = Vec::new();
    let own: &[Routine] = plan.map(|p| p.routines.as_slice()).unwrap_or(&[]);
    let shared: Vec<&Routine> = household
        .iter()
        .filter(|r| !plan.is_some_and(|p| p.skip_household.contains(&r.id)))
        .collect();
    let mut runs: Vec<&BlockView> = Vec::new();
    if let Some(p) = plan {
        runs.extend(p.history.iter());
        runs.extend(p.current.iter());
    }
    let add = |out: &mut Vec<DayBlock>, r: &Routine, household_block: bool| {
        let rin = RoutineIn {
            id: Some(r.id),
            activity: r.activity.clone(),
            skill: r.skill.clone(),
            days: r.days,
            start: r.start,
            minutes: r.minutes,
        };
        for s in segments(&rin) {
            let started_today = s.start_day == wd && s.head;
            let from_yesterday = !s.head && s.day == wd;
            if !started_today && !from_yesterday {
                continue;
            }
            let block_day = if started_today { day } else { day - 1.0 };
            let run = runs.iter().rev().find(|b| {
                b.routine == r.id && b.household == household_block && b.day == block_day
            });
            out.push(DayBlock {
                from: s.from,
                to: s.to,
                activity: Some(r.activity.clone()),
                skill: r.skill.clone(),
                label: activity_label(content, &r.activity, r.skill.as_deref()),
                color: activity_color(content, &r.activity).to_string(),
                status: run
                    .map(|b| DayStatus::Block(b.status))
                    .unwrap_or(DayStatus::Upcoming),
                reason: run.and_then(|b| b.reason.clone()),
            });
        }
    };
    for r in own {
        add(&mut out, r, false);
    }
    for r in shared {
        if !out
            .iter()
            .any(|b| b.from < r.start + r.minutes && r.start < b.to)
        {
            add(&mut out, r, true);
        }
    }
    let job: Option<&JobView> = sim.job.as_ref();
    if let Some(job) = job.filter(|j| j.days.contains(&wd)) {
        let from = round(job.start_hour * 60.0);
        out.push(DayBlock {
            from,
            to: DAY.min(from + job.hours * 60.0),
            activity: None,
            skill: None,
            label: job.title.clone(),
            color: "#8b93a7".to_string(),
            status: DayStatus::Work,
            reason: None,
        });
    }
    out.sort_by(|a, b| {
        a.from
            .partial_cmp(&b.from)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rin(days: f64, start: f64, minutes: f64) -> RoutineIn {
        RoutineIn {
            id: None,
            activity: "x".into(),
            skill: None,
            days,
            start,
            minutes,
        }
    }

    #[test]
    fn hhmm_and_duration() {
        assert_eq!(hhmm(1080.0, true), "18:00");
        assert_eq!(hhmm(-60.0, true), "23:00");
        assert_eq!(hhmm(0.0, false), "12:00 am");
        assert_eq!(hhmm(13.0 * 60.0 + 5.0, false), "1:05 pm");
        assert_eq!(duration(90.0), "1 h 30 min");
        assert_eq!(duration(120.0), "2 h");
        assert_eq!(duration(45.0), "45 min");
    }

    #[test]
    fn segments_continue_past_midnight() {
        let s = segments(&rin(1.0 + 64.0, 1380.0, 120.0));
        assert_eq!(s.len(), 4);
        assert_eq!(
            s[0],
            Segment {
                day: 0.0,
                from: 1380.0,
                to: 1440.0,
                head: true,
                start_day: 0.0
            }
        );
        assert_eq!(
            s[1],
            Segment {
                day: 1.0,
                from: 0.0,
                to: 60.0,
                head: false,
                start_day: 0.0
            }
        );
        assert_eq!(s[3].day, 0.0); // Sunday's tail wraps to Monday
    }

    #[test]
    fn overlaps_and_conflicts() {
        let a = rin(1.0, 600.0, 60.0);
        let b = rin(1.0, 630.0, 60.0);
        let c = rin(2.0, 630.0, 60.0);
        assert!(overlaps(&a, &b));
        assert!(!overlaps(&a, &c));
        // Sunday 23:00 + 120 min runs into Monday 01:00.
        assert!(overlaps(&rin(64.0, 1380.0, 120.0), &rin(1.0, 30.0, 30.0)));
        assert_eq!(conflicts(&[a, c, b]), vec![0, 2]);
    }

    #[test]
    fn weekday_of_day() {
        assert_eq!(weekday(1.0), 0.0);
        assert_eq!(weekday(8.0), 0.0);
        assert_eq!(weekday(7.0), 6.0);
    }

    /// Goldens from Bun over web/src/ui/planner/planner.ts with the shipped content (`planner_golden.json`).
    #[test]
    fn bun_goldens() {
        use serde_json::{Value, json};
        let g: Value = serde_json::from_str(include_str!("planner_golden.json")).unwrap();
        let content = Content::new(client_base::testing::merged_content()).unwrap();
        // (Numbers compared as f64: Bun writes 510 where serde writes 510.0.)
        fn norm(v: &Value) -> Value {
            match v {
                Value::Number(n) => json!(n.as_f64().unwrap()),
                Value::Array(a) => a.iter().map(norm).collect(),
                Value::Object(o) => {
                    Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
                }
                _ => v.clone(),
            }
        }
        let f = |v: &Value| v.as_f64().unwrap();
        for c in g["color"].as_array().unwrap() {
            assert_eq!(
                activity_color(&content, c[0].as_str().unwrap()),
                c[1],
                "{c}"
            );
        }
        for c in g["label"].as_array().unwrap() {
            assert_eq!(
                activity_label(&content, c[0].as_str().unwrap(), c[1].as_str()),
                c[2],
                "{c}"
            );
        }
        for c in g["hhmm"].as_array().unwrap() {
            assert_eq!(hhmm(f(&c[0]), c[1].as_bool().unwrap()), c[2], "{c}");
        }
        for c in g["duration"].as_array().unwrap() {
            assert_eq!(duration(f(&c[0])), c[1], "{c}");
        }
        let rs: Vec<RoutineIn> = serde_json::from_value(g["routines"].clone()).unwrap();
        for (r, want) in rs.iter().zip(g["segments"].as_array().unwrap()) {
            let got: Vec<Value> = segments(r)
                .iter()
                .map(|s| json!({ "day": s.day, "from": s.from, "to": s.to, "head": s.head, "startDay": s.start_day }))
                .collect();
            assert_eq!(norm(&Value::from(got)), norm(want));
        }
        for c in g["overlaps"].as_array().unwrap() {
            let (i, j) = (
                c[0].as_u64().unwrap() as usize,
                c[1].as_u64().unwrap() as usize,
            );
            assert_eq!(overlaps(&rs[i], &rs[j]), c[2].as_bool().unwrap(), "{c}");
        }
        for c in g["conflicts"].as_array().unwrap() {
            let list: Vec<RoutineIn> = c[0]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| rs[i.as_u64().unwrap() as usize].clone())
                .collect();
            let want: Vec<usize> = serde_json::from_value(c[1].clone()).unwrap();
            assert_eq!(conflicts(&list), want, "{c}");
        }
        for c in g["weekday"].as_array().unwrap() {
            assert_eq!(weekday(f(&c[0])), f(&c[1]), "{c}");
        }
        for c in g["reason"].as_array().unwrap() {
            let r: Option<ReasonView> = serde_json::from_value(c[0].clone()).unwrap();
            assert_eq!(reason_text(&content, r.as_ref(), "Ada"), c[1], "{c}");
        }
        let mut sim: SimView = serde_json::from_value(json!({
            "id": 1, "detail": true, "name": "Ada", "household": 1, "traits": [], "perks": [], "plot": null,
            "awayUntil": null, "visiting": null, "job": null, "needs": [], "mood": 0, "emotion": null,
            "feelings": [], "actions": [], "skills": [],
        }))
        .unwrap();
        let household: Vec<Routine> = serde_json::from_value(g["household"].clone()).unwrap();
        let blocks_json = |blocks: Vec<DayBlock>| -> Value {
            blocks
                .iter()
                .map(|b| {
                    let status = match b.status {
                        DayStatus::Block(st) => serde_json::to_value(st).unwrap(),
                        DayStatus::Upcoming => json!("upcoming"),
                        DayStatus::Work => json!("work"),
                    };
                    let mut o = json!({ "from": b.from, "to": b.to, "activity": b.activity, "label": b.label,
                        "color": b.color, "status": status, "reason": b.reason });
                    // (A skill the routine left out is `undefined` in the TS, and gone from its JSON.)
                    if b.skill.is_some() {
                        o["skill"] = json!(b.skill);
                    }
                    o
                })
                .collect()
        };
        assert_eq!(
            norm(&blocks_json(day_blocks(&content, &sim, &household, 9.0))),
            norm(&g["dayBlocksNone"])
        );
        sim.plan = Some(serde_json::from_value(g["sim"]["plan"].clone()).unwrap());
        sim.job = Some(serde_json::from_value(g["sim"]["job"].clone()).unwrap());
        for c in g["dayBlocks"].as_array().unwrap() {
            let got = blocks_json(day_blocks(&content, &sim, &household, f(&c[0])));
            assert_eq!(norm(&got), norm(&c[1]), "day {}", c[0]);
        }
    }
}
