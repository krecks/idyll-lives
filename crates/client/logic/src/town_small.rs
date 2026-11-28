//! Day bar, tag fade, today in town, workplaces: a port of web/src/ui/town/dayBar.ts, web/src/ui/town/fade.ts, web/src/ui/town/kinds.ts, web/src/ui/town/today.ts, web/src/ui/town/workplace.ts (W0-118).

use client_base::js;
use client_base::protocol_town::PlaceKind;
use client_base::protocol_ui::Routine;
use client_scene::environment::{SUNRISE, SUNSET};
use std::collections::HashSet;

// --- ui/town/dayBar.ts ---

/// The top bar's day bar: how far the day is from sunrise to sunset.
#[derive(Clone, Debug, PartialEq)]
pub struct DayBar {
    /// 0 at sunrise, 1 at sunset; held at 0 before sunrise and 1 after sunset.
    pub share: f64,
    /// The sun is up.
    pub day: bool,
    pub sunrise: f64,
    pub sunset: f64,
}

/// The day bar at `minute` of the day.
pub fn day_bar(minute: f64) -> DayBar {
    let sunrise = SUNRISE * 60.0;
    let sunset = SUNSET * 60.0;
    let m = ((minute % 1440.0) + 1440.0) % 1440.0;
    DayBar {
        share: ((m - sunrise) / (sunset - sunrise)).clamp(0.0, 1.0),
        day: m >= sunrise && m < sunset,
        sunrise,
        sunset,
    }
}

// --- ui/town/fade.ts ---

/// The town tags fade in with `townBlend`: from 0.2, fully at 0.5.
pub const TAGS_FROM: f64 = 0.2;
pub const TAGS_FULL: f64 = 0.5;

/// How far the tags have faded in at `blend` (0 up to `TAGS_FROM`, 1 from `TAGS_FULL`, smoothstep between).
pub fn tag_fade(blend: f64) -> f64 {
    let t = ((blend - TAGS_FROM) / (TAGS_FULL - TAGS_FROM)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The household's own tags come in with the town view itself, as its buildings do: from its start, fully by a blend
/// of 0.03 (about 150 m out), so the family and its home are marked wherever the town view is in.
pub const MINE_FULL: f64 = 0.03;
/// The household's tags are on screen (and take clicks) from this much of their fade.
pub const MINE_SEEN: f64 = 0.25;

/// How far the household's tags have faded in at `blend` (0 at 0, 1 from `MINE_FULL`).
pub fn mine_fade(blend: f64) -> f64 {
    (blend / MINE_FULL).clamp(0.0, 1.0)
}

// --- ui/town/kinds.ts ---

/// What a tag is for, also its filter (the tag menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    Household,
    People,
    Places,
    Sale,
    Names,
}

/// Most important first (the tag menu's order).
pub const TAG_ORDER: [TagKind; 5] = [
    TagKind::Household,
    TagKind::People,
    TagKind::Places,
    TagKind::Sale,
    TagKind::Names,
];

// --- ui/town/today.ts ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TodayKind {
    Shift,
    School,
    Visit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TodayEvent {
    pub sim: f64,
    pub name: String,
    pub kind: TodayKind,
    /// Days from today (0: today) and the minute of that day it starts.
    pub in_days: f64,
    pub minute: f64,
    /// Minutes from now.
    pub wait: f64,
}

/// A job as `nextEvents` needs it (`JobView`'s `days` and `startHour`).
#[derive(Clone, Debug, PartialEq)]
pub struct TodayJob {
    pub days: Vec<f64>,
    pub start_hour: f64,
}

/// A plan as `nextEvents` needs it (`PlanView`'s `routines` and `skipHousehold`).
#[derive(Clone, Debug, PartialEq)]
pub struct TodayPlan {
    pub routines: Vec<Routine>,
    pub skip_household: Vec<f64>,
}

/// A member of the household as `nextEvents` needs them.
#[derive(Clone, Debug, PartialEq)]
pub struct TodayMember {
    pub id: f64,
    pub name: String,
    pub job: Option<TodayJob>,
    /// Goes to school (their life stage's `school`).
    pub pupil: bool,
    pub plan: Option<TodayPlan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TodaySchool {
    pub start: f64,
    pub days: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TodayRules {
    pub school: Option<TodaySchool>,
    /// Activities that are visits (content `activities`' `visit`).
    pub visits: HashSet<String>,
    /// The household's routine template (members keep it unless they skip a block).
    pub household_routines: Vec<Routine>,
}

const DAY: f64 = 24.0 * 60.0;

/// `{ inDays, minute }` of the TS.
type At = (f64, f64);

/// The household's events from now on, soonest first, up to a week ahead (one of each kind per member).
pub fn next_events(
    members: &[TodayMember],
    rules: &TodayRules,
    minute: f64,
    weekday: f64,
) -> Vec<TodayEvent> {
    let mut out: Vec<TodayEvent> = Vec::new();
    // The first day from today (0) a weekday of `on` comes round at `start`, still to come.
    let next = |on: &dyn Fn(f64) -> bool, start: f64| -> Option<At> {
        for k in 0..=7 {
            let k = k as f64;
            if !on((weekday + k) % 7.0) {
                continue;
            }
            if k == 0.0 && start <= minute {
                continue;
            }
            return Some((k, start));
        }
        None
    };
    let mut push = |m: &TodayMember, kind: TodayKind, at: Option<At>| {
        if let Some((in_days, at_minute)) = at {
            out.push(TodayEvent {
                sim: m.id,
                name: m.name.clone(),
                kind,
                in_days,
                minute: at_minute,
                wait: in_days * DAY + at_minute - minute,
            });
        }
    };
    for m in members {
        if let Some(job) = &m.job {
            push(
                m,
                TodayKind::Shift,
                next(&|d| job.days.contains(&d), js::round(job.start_hour * 60.0)),
            );
        } else if let (true, Some(school)) = (m.pupil, &rules.school) {
            push(
                m,
                TodayKind::School,
                next(
                    &|d| school.days.contains(&d),
                    js::round(school.start * 60.0),
                ),
            );
        }
        if let Some(plan) = &m.plan {
            let blocks = plan
                .routines
                .iter()
                .chain(
                    rules
                        .household_routines
                        .iter()
                        .filter(|r| !plan.skip_household.contains(&r.id)),
                )
                .filter(|r| rules.visits.contains(&r.activity));
            let mut best: Option<At> = None;
            for r in blocks {
                let at = next(&|d| (js::to_int32(r.days) >> (d as i32)) & 1 == 1, r.start);
                if let Some((i, mi)) = at
                    && best.is_none_or(|(bi, bm)| i * DAY + mi < bi * DAY + bm)
                {
                    best = at;
                }
            }
            push(m, TodayKind::Visit, best);
        }
    }
    out.sort_by(|a, b| {
        let w = (a.wait - b.wait)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal);
        w.then(
            a.sim
                .partial_cmp(&b.sim)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    out
}

/// "in 40 min", "in 2 h 10", "tomorrow", "on Thu".
pub fn wait_text(wait: f64, in_days: f64, weekday: f64, days: &[&str]) -> String {
    if in_days == 1.0 && wait >= 6.0 * 60.0 {
        return "tomorrow".to_string();
    }
    if in_days > 1.0 {
        return format!("on {}", days[((weekday + in_days) % 7.0) as usize]);
    }
    if wait < 60.0 {
        return format!("in {} min", js::number_to_string(js::round(wait).max(1.0)));
    }
    let h = (wait / 60.0).floor();
    let m = js::round(wait % 60.0);
    if m != 0.0 {
        format!(
            "in {} h {:0>2}",
            js::number_to_string(h),
            js::number_to_string(m)
        )
    } else {
        format!("in {} h", js::number_to_string(h))
    }
}

/// What it is, in a word or two.
pub fn event_text(kind: TodayKind) -> &'static str {
    match kind {
        TodayKind::Shift => "work",
        TodayKind::School => "school",
        TodayKind::Visit => "a visit",
    }
}

// --- ui/town/workplace.ts ---

/// A small integer hash (so neighbours' ids don't all land on the same place).
fn spread(id: f64) -> u32 {
    let mut h = js::imul(js::to_int32(id + 1.0), 0x9e3779b1_u32 as i32) as u32;
    h ^= h >> 15;
    js::imul(h as i32, 0x85ebca6b_u32 as i32) as u32
}

/// The index (into `places`) of where a worker of `category` shows, picked stably by `sim_id`; None: none takes them.
/// `places` are the places' `work` lists (`TownPlace.work`), in place order.
pub fn workplace_of(
    sim_id: f64,
    category: Option<&str>,
    places: &[Option<Vec<String>>],
) -> Option<usize> {
    let category = category.filter(|c| !c.is_empty())?;
    let takers: Vec<usize> = places
        .iter()
        .enumerate()
        .filter(|(_, w)| w.as_ref().is_some_and(|w| w.iter().any(|c| c == category)))
        .map(|(i, _)| i)
        .collect();
    if takers.is_empty() {
        return None;
    }
    Some(takers[spread(sim_id) as usize % takers.len()])
}

/// A pupil's school: one of the places of kind `school`, picked stably by `sim_id`; None: the town has none.
/// `places` are the places' kinds (`TownPlace.kind`), in place order.
pub fn school_of(sim_id: f64, places: &[PlaceKind]) -> Option<usize> {
    let schools: Vec<usize> = places
        .iter()
        .enumerate()
        .filter(|(_, k)| **k == PlaceKind::School)
        .map(|(i, _)| i)
        .collect();
    if schools.is_empty() {
        None
    } else {
        Some(schools[spread(sim_id) as usize % schools.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(list: &[&str]) -> Option<Vec<String>> {
        Some(list.iter().map(|s| s.to_string()).collect())
    }
    fn works() -> Vec<Option<Vec<String>>> {
        vec![
            w(&["retail"]),
            w(&["culinary", "hospitality"]),
            w(&["culinary"]),
            None,
            w(&["it", "finance"]),
            w(&["education"]),
        ]
    }
    fn kinds() -> Vec<PlaceKind> {
        use PlaceKind::*;
        vec![Shop, Cafe, Restaurant, Park, Office, School]
    }

    #[test]
    fn a_worker_shows_at_a_place_that_lists_their_category() {
        let p = works();
        assert_eq!(workplace_of(3.0, Some("retail"), &p), Some(0));
        assert_eq!(workplace_of(3.0, Some("finance"), &p), Some(4));
        for id in 0..50 {
            assert!([1, 2].contains(&workplace_of(id as f64, Some("culinary"), &p).unwrap()));
        }
    }

    #[test]
    fn no_place_for_the_category_or_no_category() {
        let p = works();
        assert_eq!(workplace_of(3.0, Some("military"), &p), None);
        assert_eq!(workplace_of(3.0, None, &p), None);
        assert_eq!(workplace_of(3.0, Some("retail"), &[]), None);
    }

    #[test]
    fn stable_by_resident_id() {
        let p = works();
        for id in 0..50 {
            let first = workplace_of(id as f64, Some("culinary"), &p);
            assert_eq!(workplace_of(id as f64, Some("culinary"), &p), first);
            assert_eq!(workplace_of(id as f64, Some("culinary"), &p.clone()), first);
        }
    }

    #[test]
    fn several_places_residents_spread_over_them() {
        let offices = vec![w(&["it"]); 4];
        let mut counts = [0; 4];
        for id in 0..200 {
            counts[workplace_of(id as f64, Some("it"), &offices).unwrap()] += 1;
        }
        for n in counts {
            assert!(n > 25);
        }
    }

    #[test]
    fn pupils_at_a_school_of_the_town() {
        let k = kinds();
        assert_eq!(school_of(9.0, &k), Some(5));
        assert_eq!(school_of(9.0, &k[..5]), None);
    }

    fn rules() -> TodayRules {
        TodayRules {
            school: Some(TodaySchool {
                start: 8.0,
                days: vec![0.0, 1.0, 2.0, 3.0, 4.0],
            }),
            visits: ["visit".to_string()].into_iter().collect(),
            household_routines: vec![],
        }
    }
    fn routine(id: f64, days: f64, start: f64) -> Routine {
        Routine {
            id,
            activity: "visit".into(),
            skill: None,
            days,
            start,
            minutes: 60.0,
        }
    }

    #[test]
    fn the_next_shift_school_and_planned_visit_soonest_first() {
        let members = vec![
            TodayMember {
                id: 1.0,
                name: "Mara".into(),
                job: Some(TodayJob {
                    days: vec![0.0, 1.0, 2.0],
                    start_hour: 9.0,
                }),
                pupil: false,
                plan: Some(TodayPlan {
                    routines: vec![routine(1.0, 1.0, 18.0 * 60.0)],
                    skip_household: vec![],
                }),
            },
            TodayMember {
                id: 2.0,
                name: "Tom".into(),
                job: None,
                pupil: true,
                plan: None,
            },
        ];
        let events = next_events(&members, &rules(), 7.0 * 60.0, 0.0);
        let got: Vec<(&str, TodayKind, f64, f64)> = events
            .iter()
            .map(|e| (e.name.as_str(), e.kind, e.in_days, e.minute))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Tom", TodayKind::School, 0.0, 480.0),
                ("Mara", TodayKind::Shift, 0.0, 540.0),
                ("Mara", TodayKind::Visit, 0.0, 1080.0)
            ]
        );
        let later = next_events(&members, &rules(), 10.0 * 60.0, 2.0);
        let shift = later.iter().find(|e| e.kind == TodayKind::Shift).unwrap();
        assert_eq!((shift.in_days, shift.minute), (5.0, 540.0));
    }

    #[test]
    fn household_routine_blocks_count_unless_skipped() {
        let mut r = rules();
        r.household_routines = vec![routine(7.0, 127.0, 20.0 * 60.0)];
        let keep = TodayMember {
            id: 1.0,
            name: "A".into(),
            job: None,
            pupil: false,
            plan: Some(TodayPlan {
                routines: vec![],
                skip_household: vec![],
            }),
        };
        let skip = TodayMember {
            id: 2.0,
            plan: Some(TodayPlan {
                routines: vec![],
                skip_household: vec![7.0],
            }),
            ..keep.clone()
        };
        let ids: Vec<f64> = next_events(&[keep, skip], &r, 600.0, 3.0)
            .iter()
            .map(|e| e.sim)
            .collect();
        assert_eq!(ids, vec![1.0]);
    }

    #[test]
    fn how_long_till() {
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        assert_eq!(wait_text(40.0, 0.0, 0.0, &days), "in 40 min");
        assert_eq!(wait_text(130.0, 0.0, 0.0, &days), "in 2 h 10");
        assert_eq!(wait_text(600.0, 1.0, 0.0, &days), "tomorrow");
        assert_eq!(wait_text(3000.0, 2.0, 5.0, &days), "on Mon");
    }

    #[test]
    fn sunrise_to_sunset() {
        let a = day_bar(5.0 * 60.0);
        assert!(a.share == 0.0 && !a.day);
        let b = day_bar(13.0 * 60.0);
        assert!(b.share == 0.5 && b.day);
        let c = day_bar(21.0 * 60.0);
        assert!(c.share == 1.0 && !c.day);
    }

    #[test]
    fn the_tags_fade_in_from_a_town_blend_of_0_2() {
        assert_eq!(tag_fade(0.0), 0.0);
        assert_eq!(tag_fade(0.2), 0.0);
        assert!((tag_fade(0.35) - 0.5).abs() < 0.005);
        assert_eq!(tag_fade(0.5), 1.0);
        assert_eq!(tag_fade(1.0), 1.0);
        assert_eq!(mine_fade(0.0), 0.0);
        assert!((mine_fade(0.015) - 0.5).abs() < 0.005);
        assert_eq!(mine_fade(0.03), 1.0);
        assert_eq!(mine_fade(1.0), 1.0);
        assert_eq!(tag_fade(0.03), 0.0);
    }

    #[test]
    fn tag_order_is_most_important_first() {
        assert_eq!(TAG_ORDER[0], TagKind::Household);
        assert_eq!(TAG_ORDER.len(), 5);
        assert_eq!(event_text(TodayKind::Visit), "a visit");
        let _ = MINE_SEEN;
    }
}
