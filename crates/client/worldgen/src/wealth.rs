//! Jobs, pay and savings: a port of web/src/game/wealth.ts (W0-043).

use client_base::content_index::Content;
use client_base::content_types_b::{CareerCategory, CareerTrack};
use client_base::household_types::Job;
use client_base::{js, pmath};

/// Hours a week someone between jobs is counted as having worked (at the first grade's pay).
const IDLE_HOURS: f64 = 40.0;
/// Years of odd jobs someone between jobs has saved from (see `saved_by`).
const IDLE_YEARS: f64 = 5.0;

/// What `savings_of` reads of a household member (`Pick<SimDraft, 'age' | 'job'>`).
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub age: f64,
    pub job: Option<&'a Job>,
}

/// The career track `career` (an id) and the field it belongs to.
pub fn career_track<'a>(
    content: &'a Content,
    career: &str,
) -> Option<(&'a CareerCategory, &'a CareerTrack)> {
    for category in &content.career_categories {
        if let Some(track) = category.tracks.iter().find(|t| t.id == career) {
            return Some((category, track));
        }
    }
    None
}

/// A job's title ("Junior Developer"); empty for an unknown track.
pub fn job_title(content: &Content, job: &Job) -> String {
    let titles: &[String] = career_track(content, &job.career)
        .map(|(_, t)| t.titles.as_slice())
        .unwrap_or(&[]);
    let i = 0f64.max((titles.len() as f64 - 1.0).min(job.level));
    if i.fract() != 0.0 {
        return String::new();
    }
    titles.get(i as usize).cloned().unwrap_or_default()
}

/// What a job pays a week ($): the grade's pay an hour, the career's and track's pay factors, the shift's hours and days (as sim-core `content.rs` `careers`).
pub fn weekly_pay(content: &Content, career: &str, level: f64) -> f64 {
    let Some((category, track)) = career_track(content, career) else {
        return 0.0;
    };
    let top = track.titles.len().min(content.career_grades.len()) as i64 - 1;
    if top < 0 {
        return 0.0;
    }
    let gi = 0f64.max((top as f64).min(level.floor())) as usize;
    let grade = &content.career_grades[gi];
    // Pay climbs in a straight line from the field's rate at the entry grade to the track's factor at the top one.
    let step = (track.pay_factor.unwrap_or(1.0) - 1.0)
        * (gi as f64 / 1f64.max(track.titles.len() as f64 - 1.0));
    let Some(shift) = track.shift.as_ref().or(category.shift.as_ref()) else {
        return 0.0;
    };
    let per_shift = js::round(
        grade.pay_per_hour * category.pay_factor.unwrap_or(1.0) * (1.0 + step) * shift.hours,
    );
    per_shift * shift.days.len() as f64
}

/// The age grown-ups start work at.
fn work_from(content: &Content) -> f64 {
    content.adult_stages().first().map_or(18.0, |s| s.from)
}

/// Years someone `age` years old has worked (none before they grew up, none after retiring).
fn years_worked(content: &Content, age: f64) -> f64 {
    if content.is_adult(age) {
        0f64.max(age.min(content.retire_at) - work_from(content))
    } else {
        0.0
    }
}

/// The highest grade (0 the first) someone `age` years old may have reached; -1 if they're too young to work.
pub fn top_level_at(content: &Content, age: f64) -> f64 {
    if !content.is_adult(age) {
        return -1.0;
    }
    let per = content
        .economy
        .savings
        .as_ref()
        .map_or(3.5, |s| s.years_per_grade);
    let grades = 1f64.max(content.career_grades.len() as f64);
    0f64.max((grades - 1.0).min((years_worked(content, age) / per).floor()))
}

/// A job for a settled grown-up of `age`: a career track and a grade at most `top_level_at(age)`, mostly lower; none for a child.
pub fn job_for(content: &Content, age: f64, rand: &mut dyn FnMut() -> f64) -> Option<Job> {
    let top = top_level_at(content, age);
    let tracks: Vec<&CareerTrack> = content
        .career_categories
        .iter()
        .flat_map(|c| c.tracks.iter())
        .collect();
    if top < 0.0 || tracks.is_empty() {
        return None;
    }
    let track = tracks[(tracks.len() - 1).min((rand() * tracks.len() as f64).floor() as usize)];
    // Most climb part of the way: a few reach the top their years allow, some stay near the bottom.
    let level = 0f64.max(top - (pmath::pow(rand(), 1.5) * (top + 1.0)).floor());
    Some(Job {
        career: track.id.clone(),
        level: level.min(track.titles.len() as f64 - 1.0),
    })
}

/// What one grown-up has put by ($): a share of what they earned each year they worked, climbing a
/// grade every `yearsPerGrade` years up to their job's. Someone between jobs has a few years of odd
/// jobs at the first grade behind them (`IDLE_YEARS`), however old: no position, no villa.
fn saved_by(content: &Content, member: &Member) -> f64 {
    let Some(s) = content.economy.savings.as_ref() else {
        return 0.0;
    };
    let job = member.job;
    let worked = years_worked(content, member.age);
    let years = if job.is_some() {
        worked
    } else {
        IDLE_YEARS.min(worked)
    };
    let idle = content
        .career_grades
        .first()
        .map_or(0.0, |g| g.pay_per_hour)
        * IDLE_HOURS;
    let mut earned = 0.0;
    let mut y = 0.0;
    while y < years {
        earned += match job {
            Some(j) => weekly_pay(
                content,
                &j.career,
                j.level.min((y / s.years_per_grade).floor()),
            ),
            None => idle,
        };
        y += 1.0;
    }
    s.rate * 52.0 * earned
}

/// What a household has saved ($), from its grown-ups' ages and jobs.
pub fn savings_of(content: &Content, members: &[Member]) -> f64 {
    let Some(s) = content.economy.savings.as_ref() else {
        return content.economy.starting_funds;
    };
    let total = s.base
        + members
            .iter()
            .fold(0.0, |sum, m| sum + saved_by(content, m));
    js::round(total / 100.0) * 100.0
}

/// The money a household that saved `savings` starts with once it has paid `price` for its home
/// (`empty_lot`: a new household starting on an empty lot, which has money to build with besides).
pub fn household_funds(content: &Content, savings: f64, price: f64, empty_lot: bool) -> f64 {
    funds_after(content, savings, price)
        + if empty_lot {
            content.economy.empty_lot_funds.unwrap_or(0.0)
        } else {
            0.0
        }
}

/// The money a household that saved `savings` has to spend once it has paid `price` for its home (the rest stays put by).
pub fn funds_after(content: &Content, savings: f64, price: f64) -> f64 {
    let keep = content.economy.savings.as_ref().map_or(0.0, |s| s.keep);
    content.economy.starting_funds + 0f64.max(keep.min(savings - price))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Content {
        Content::new(client_base::testing::merged_content()).unwrap()
    }

    fn tracks(c: &Content) -> Vec<&CareerTrack> {
        c.career_categories
            .iter()
            .flat_map(|c| c.tracks.iter())
            .collect()
    }

    fn job(career: &str, level: f64) -> Job {
        Job {
            career: career.to_string(),
            level,
        }
    }

    fn savings(c: &Content, age: f64, j: Option<&Job>) -> f64 {
        savings_of(c, &[Member { age, job: j }])
    }

    #[test]
    fn the_highest_grade_rises_with_age_and_is_none_for_a_child() {
        let c = content();
        assert_eq!(top_level_at(&c, 10.0), -1.0);
        assert_eq!(top_level_at(&c, 18.0), 0.0);
        let mut last = 0.0;
        for age in 18..=90 {
            let top = top_level_at(&c, age as f64);
            assert!(top >= last);
            assert!(top < c.career_grades.len() as f64);
            last = top;
        }
        assert!(top_level_at(&c, 50.0) > top_level_at(&c, 25.0));
        // Retired: the grade they had reached when they stopped.
        assert_eq!(top_level_at(&c, 80.0), top_level_at(&c, c.retire_at));
    }

    #[test]
    fn a_job_is_never_above_what_the_age_allows_and_a_child_has_none() {
        let c = content();
        let ts = tracks(&c);
        let mut seed = 7.0f64;
        let mut rand = || {
            seed = (seed * 16807.0) % 2147483647.0;
            (seed - 1.0) / 2147483646.0
        };
        assert!(job_for(&c, 12.0, &mut rand).is_none());
        for _ in 0..2000 {
            let age = 18.0 + (rand() * 60.0).floor();
            let j = job_for(&c, age, &mut rand).unwrap();
            assert!(ts.iter().any(|t| t.id == j.career));
            assert!(j.level >= 0.0);
            assert!(j.level <= top_level_at(&c, age));
        }
    }

    #[test]
    fn pay_is_worked_out_as_sim_core_does() {
        let c = content();
        let category = c.career_categories.iter().find(|c| c.id == "it").unwrap();
        let track = category
            .tracks
            .iter()
            .find(|t| t.id == "it.software")
            .unwrap();
        let shift = track.shift.as_ref().or(category.shift.as_ref()).unwrap();
        for level in [0usize, 3, 9] {
            let grade = &c.career_grades[level];
            let step = (track.pay_factor.unwrap_or(1.0) - 1.0)
                * (level as f64 / (track.titles.len() as f64 - 1.0));
            let per_shift = js::round(
                grade.pay_per_hour
                    * category.pay_factor.unwrap_or(1.0)
                    * (1.0 + step)
                    * shift.hours,
            );
            assert_eq!(
                weekly_pay(&c, "it.software", level as f64),
                per_shift * shift.days.len() as f64
            );
        }
        // Grade D: $20 an hour x 1.25 x (1 + 0.18 x 3/9) x 8 hours = $212 a day, five days.
        assert_eq!(weekly_pay(&c, "it.software", 3.0), 1060.0);
    }

    #[test]
    fn a_young_starter_cannot_buy_a_villa_a_manager_of_fifty_can() {
        let c = content();
        let young = savings(&c, 22.0, Some(&job("law.corporate", 0.0)));
        let manager = savings(&c, 50.0, Some(&job("law.corporate", 7.0)));
        assert!(young < 200_000.0);
        assert!(manager >= 200_000.0);
        // Nobody on an entry job at 22 has saved $200k, whatever the field.
        for t in tracks(&c) {
            assert!(savings(&c, 22.0, Some(&job(&t.id, 0.0))) < 200_000.0);
        }
        // Children add nothing; someone between jobs saved a little.
        let base = c.economy.savings.as_ref().unwrap().base;
        assert_eq!(savings(&c, 9.0, None), base);
        assert!(savings(&c, 30.0, None) > base);
    }
}
