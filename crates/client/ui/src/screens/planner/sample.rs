//! A household to show the planner (the dev page `?probe=planner` and the tests): two grown-ups with blocks, goals,
//! suggestions, a purchase and wishes, one of them with a job; and the household's own template.

use client_base::protocol_ui::{Routine, SimView};
use serde_json::{Value, json};

/// A block of the week: activity, skill, days (bit 0 Monday), start and minutes.
fn block(
    id: u32,
    activity: &str,
    skill: Option<&str>,
    days: u32,
    start: u32,
    minutes: u32,
) -> Value {
    json!({ "id": id, "activity": activity, "skill": skill, "days": days, "start": start, "minutes": minutes })
}

#[allow(clippy::too_many_arguments)]
fn run(
    routine: u32,
    household: bool,
    activity: &str,
    day: u32,
    start: u32,
    minutes: u32,
    status: &str,
    reason: Value,
) -> Value {
    json!({ "routine": routine, "household": household, "activity": activity, "skill": null, "day": day,
        "start": start, "minutes": minutes, "status": status, "reason": reason, "done": minutes })
}

fn sim(id: u32, name: &str, job: Value, plan: Value) -> Value {
    json!({ "id": id, "detail": true, "name": name, "household": 1, "traits": [], "perks": [], "age": 31,
        "plot": 1, "awayUntil": null, "visiting": null, "job": job, "needs": [], "mood": 0.7, "emotion": null,
        "feelings": [], "actions": [], "skills": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.4, 0.0, 0.0, 0.0, 0.0], "plan": plan })
}

/// The household's template: breakfast on weekdays and a Sunday read.
pub fn household() -> Vec<Routine> {
    serde_json::from_value(json!([
        block(1, "eat", None, 0x1f, 7 * 60 + 30, 45),
        block(2, "read", None, 0x40, 16 * 60, 90),
    ]))
    .expect("the sample household")
}

/// Two residents; `day` is the game day (a Wednesday is day 3).
pub fn sims(day: u32) -> Vec<SimView> {
    let monday = day - (day - 1) % 7;
    let job = json!({ "index": 0, "career": "office", "careerLabel": "Office", "category": null, "title": "Analyst",
        "level": 2, "levels": 6, "grade": null, "gradeLabel": null, "performance": 40, "shiftPerformance": 5,
        "shiftsToFullBar": null, "shiftMood": 0.6, "pay": 120, "payPerHour": 15, "weeklyPay": 600, "startHour": 9,
        "hours": 8, "days": [0, 1, 2, 3, 4], "standardDays": [0, 1, 2, 3, 4], "workweek": null, "fit": 1,
        "requires": [], "next": null, "nextTitle": null });
    let first = json!({
        "routines": [
            block(10, "sleep", None, 0x7f, 22 * 60 + 30, 8 * 60),
            block(11, "workout", None, 0x15, 6 * 60 + 30, 45),
            block(12, "train", Some("cooking"), 0x2a, 18 * 60, 60),
        ],
        "skipHousehold": [2],
        "current": run(11, false, "workout", day, 6 * 60 + 30, 45, "active", Value::Null),
        "history": [
            run(10, false, "sleep", monday, 22 * 60 + 30, 480, "kept", Value::Null),
            run(11, false, "workout", monday, 6 * 60 + 30, 45, "cut", json!({ "code": "need", "need": "hunger" })),
            run(12, false, "train", monday + 1, 18 * 60, 60, "skipped", json!({ "code": "mood" })),
            run(1, true, "eat", monday, 7 * 60 + 30, 45, "kept", Value::Null),
        ],
        "goals": [
            { "def": "skill", "kind": "skill", "icon": "icon.ui.calendar", "progress": 0.4, "trend": 0.05,
              "skill": "cooking", "category": null, "object": null, "target": 4, "sinceDay": 1,
              "steps": [{ "kind": "skill", "skill": "cooking", "have": 2.4, "need": 4 }] },
            { "def": "savings", "kind": "funds", "icon": "icon.ui.funds", "progress": 0.1, "trend": -0.05,
              "skill": null, "category": null, "object": null, "target": 5000, "sinceDay": 1, "steps": [] },
        ],
        "suggestions": [
            { "def": "friends", "kind": "friends", "icon": "icon.ui.friends", "progress": 0, "trend": 0,
              "skill": null, "category": null, "object": null, "target": 3, "sinceDay": 1, "steps": [] },
        ],
        "wishes": [["cook", null]],
        "homeWishes": [{ "room": "kitchen", "factor": "light" }, { "room": "garden", "factor": "decor" }],
        "adherence": 1.0,
        "purchase": { "object": "sofa", "price": 450, "declines": 1 },
    });
    let second = json!({
        "routines": [block(20, "relax", None, 0x7f, 20 * 60, 120)],
        "skipHousehold": [], "current": null, "history": [], "goals": [], "suggestions": [],
        "wishes": [], "homeWishes": [], "adherence": 1.0, "purchase": null,
    });
    serde_json::from_value(json!([
        sim(1, "Ada", job, first),
        sim(2, "Ben", Value::Null, second)
    ]))
    .expect("the sample residents")
}
