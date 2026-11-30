//! The story: how an event reads (`story.ts`: `storyText`, `storyIcon`, `storyTone`), the feed of the newest ones
//! (`EventFeed.svelte`) and the journal (`Journal.svelte`).

use super::{Hud, View, tool};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El};
use crate::layout::sense;
use crate::layout::taffy::AlignItems;
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_build::FORMER;
use client_base::protocol_ui::SocialEvent;
use client_base::snapshot_layout::tick_clock;
use client_logic::format::{WEEKDAYS, grade_letter, money};
use client_logic::game_state::Game;

const ICONS: [(&str, &str); 54] = [
    ("met", "icon.social.introduce"),
    ("becameFriends", "icon.social.chat"),
    ("becameGoodFriends", "icon.social.hug"),
    ("becameBestFriends", "icon.social.hug"),
    ("becameEnemies", "icon.social.insult"),
    ("crush", "icon.bubble.love"),
    ("firstKiss", "icon.social.kiss"),
    ("startedDating", "icon.social.askPartner"),
    ("brokeUp", "icon.social.breakUp"),
    ("proposalRejected", "icon.bubble.bad"),
    ("fight", "icon.social.fight"),
    ("jealous", "icon.emotion.angry"),
    ("promoted", "icon.ui.career"),
    ("missedWork", "icon.ui.career"),
    ("visited", "icon.ui.home"),
    ("paidRent", "icon.ui.funds"),
    ("rentDebt", "icon.ui.funds"),
    ("upgraded", "icon.ui.upgrade"),
    ("jobFound", "icon.ui.career"),
    ("quitJob", "icon.ui.career"),
    ("fired", "icon.ui.career"),
    ("goalSuggested", "icon.ui.calendar"),
    ("movedIn", "icon.ui.home"),
    ("broke", "icon.skill.handiness"),
    ("accident", "icon.bubble.bad"),
    ("repaired", "icon.skill.handiness"),
    ("grewOlder", "icon.ui.calendar"),
    ("retired", "icon.ui.career"),
    ("died", "icon.emotion.sad"),
    ("movedInWith", "icon.bubble.love"),
    ("movedOut", "icon.ui.home"),
    ("movedAway", "icon.ui.home"),
    ("expecting", "icon.bubble.love"),
    ("born", "icon.bubble.love"),
    ("adopted", "icon.ui.home"),
    ("graduated", "icon.skill.intelligence"),
    ("turnedAway", "icon.ui.door"),
    ("nobodyHome", "icon.ui.door"),
    ("wantsToBuy", "icon.ui.funds"),
    ("bought", "icon.ui.funds"),
    ("deniedAgain", "icon.bubble.angry"),
    ("babysitter", "icon.ui.funds"),
    ("stayedHome", "icon.ui.home"),
    ("noBed", "icon.need.energy"),
    ("notClosed", "icon.ui.home"),
    ("playedAlone", "icon.need.fun"),
    ("noPartner", "icon.need.social"),
    ("setUp", "icon.skill.handiness"),
    ("setUpForThem", "icon.ui.home"),
    ("sentBack", "icon.ui.funds"),
    ("served", "icon.social.offer"),
    ("boughtCar", "icon.ui.funds"),
    ("gotLetter", "icon.need.social"),
    ("", ""),
];

/// Every icon a story event can show (the HUD fetches them).
pub fn story_icons(content: &Content) -> Vec<String> {
    let mut all: Vec<String> = ICONS
        .iter()
        .filter(|i| !i.1.is_empty())
        .map(|i| i.1.to_string())
        .collect();
    all.extend(content.skills.iter().map(|s| s.icon.clone()));
    all.extend(
        content
            .goals
            .iter()
            .map(|g| g.icon.clone())
            .filter(|i| !i.is_empty()),
    );
    all.push("icon.ui.skills".into());
    all
}

fn at<T>(list: &[T], i: Option<f64>) -> Option<&T> {
    let i = i.unwrap_or(-1.0);
    (i >= 0.0 && i.fract() == 0.0)
        .then(|| list.get(i as usize))
        .flatten()
}

pub fn story_icon(content: &Content, e: &SocialEvent) -> String {
    if e.kind == "skillUp" {
        return at(&content.skills, e.skill).map_or("icon.ui.skills".into(), |s| s.icon.clone());
    }
    if e.kind == "goalReached" {
        return at(&content.goals, e.goal)
            .map(|g| g.icon.clone())
            .filter(|i| !i.is_empty())
            .unwrap_or_else(|| "icon.ui.calendar".into());
    }
    ICONS
        .iter()
        .find(|i| i.0 == e.kind && !i.0.is_empty())
        .map_or("icon.need.social", |i| i.1)
        .to_string()
}

/// `love`, `bad` or `good`.
pub fn story_tone(kind: &str) -> &'static str {
    const LOVE: [&str; 7] = [
        "crush",
        "firstKiss",
        "startedDating",
        "movedInWith",
        "expecting",
        "born",
        "adopted",
    ];
    const BAD: [&str; 14] = [
        "died",
        "becameEnemies",
        "brokeUp",
        "fight",
        "jealous",
        "proposalRejected",
        "missedWork",
        "rentDebt",
        "fired",
        "broke",
        "accident",
        "turnedAway",
        "deniedAgain",
        "sentBack",
    ];
    if LOVE.contains(&kind) {
        "love"
    } else if BAD.contains(&kind) {
        "bad"
    } else {
        "good"
    }
}

fn tone_ink(tone: &str) -> Color {
    match tone {
        "love" => rgb(0xd9577f, 1.0),
        "bad" => BAD,
        _ => GOOD,
    }
}

/// An item in a sentence (sim-core `view::some_of`): "a snack", "an ice cream", "some toast".
fn some_of(content: &Content, item: Option<f64>) -> String {
    let Some(label) = at(&content.items, item)
        .map(|i| &i.label)
        .filter(|l| !l.is_empty())
    else {
        return "something".into();
    };
    let thing = label.to_lowercase();
    if thing.ends_with('s') || thing == "toast" || thing == "takeout" {
        return format!("some {thing}");
    }
    format!(
        "{} {thing}",
        if thing.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        }
    )
}

/// `{object}` as the object's name in lower case; "a {object}" says "an" where it fits (`fillObject`).
fn fill_object(content: &Content, text: &str, object: Option<f64>) -> String {
    let thing =
        at(&content.object_list, object).map_or("something".to_string(), |o| o.name.to_lowercase());
    let mut text = text.to_string();
    if let Some(i) = text.find("a {object}")
        && !text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && thing.starts_with(['a', 'e', 'i', 'o', 'u'])
    {
        text.insert(i + 1, 'n');
    }
    text.replacen("{object}", &thing, 1)
}

/// A goal of an event, by its content indices (`goalText` given numbers).
fn goal_text(content: &Content, e: &SocialEvent) -> String {
    let Some(goal) = at(&content.goals, e.goal) else {
        return "a goal".into();
    };
    let skill = at(&content.skills, e.skill).map_or("", |s| s.label.as_str());
    let field = at(&content.career_categories, e.career).map_or("any field", |c| c.label.as_str());
    let n = e.n.map_or(String::new(), |n| js::group_en_us(js::round(n)));
    let text = goal
        .label
        .replacen("{skill}", skill, 1)
        .replacen("{n}", &n, 1)
        .replacen("{category}", field, 1);
    if text.contains("{object}") {
        fill_object(content, &text, e.object)
    } else {
        text
    }
}

/// Who an event names: a resident (the gone too) or a former resident.
fn name(game: &Game, id: Option<f64>) -> String {
    let Some(id) = id else {
        return "Someone".into();
    };
    let p = &game.people;
    let found = if id >= FORMER {
        p.former.get((id - FORMER) as usize).map(|f| f.name.clone())
    } else {
        p.everyone
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
    };
    found.unwrap_or_else(|| "Someone".into())
}

/// The sentence an event reads as (`storyText`).
pub fn story_text(game: &Game, content: &Content, e: &SocialEvent) -> String {
    let texts = &content.event_texts;
    // (A promotion saved before promotions paid a bonus names neither the job nor the bonus.)
    let kind = if e.kind == "promoted" && e.pay.is_none() {
        "promotedEarlier"
    } else {
        e.kind.as_str()
    };
    let template = texts
        .get(kind)
        .or_else(|| texts.get(&e.kind))
        .cloned()
        .unwrap_or_else(|| "{a} and {b}".into());
    let job = {
        let careers = game
            .place
            .catalog
            .as_ref()
            .map(|c| &c.careers[..])
            .unwrap_or(&[]);
        let career = at(careers, e.career);
        let level = career.and_then(|c| {
            let i = (e.n.unwrap_or(0.0)).min(c.levels.len() as f64 - 1.0);
            at(&c.levels, Some(i))
        });
        level
            .map(|l| l.title.clone())
            .or_else(|| career.map(|c| c.label.clone()))
            .unwrap_or_else(|| "a new job".into())
    };
    let mut t = template
        .replacen("{a}", &name(game, Some(e.a)), 1)
        .replacen("{b}", &name(game, Some(e.b)), 1)
        .replacen("{c}", &name(game, e.c), 1)
        .replacen(
            "{and c}",
            &e.c.map_or(String::new(), |c| format!(" and {}", name(game, Some(c)))),
            1,
        )
        .replacen("{job}", &job, 1)
        .replacen("{goal}", &goal_text(content, e), 1)
        .replacen(
            "{accident}",
            at(&content.accidents, e.n)
                .and_then(|a| a.story.as_deref())
                .unwrap_or("had a bad moment"),
            1,
        )
        .replacen(
            "{stage}",
            at(&content.life_stages, e.n)
                .and_then(|s| s.story.as_deref())
                .unwrap_or("is a year older"),
            1,
        );
    if t.contains("{item}") {
        t = t.replacen("{item}", &some_of(content, e.n), 1);
    }
    t = t.replacen(
        "{car}",
        at(&content.car_bodies, e.n).map_or("car", |c| c.label.as_str()),
        1,
    );
    if t.contains("{object}") {
        t = fill_object(content, &t, e.object.or(e.n));
    }
    let letter = grade_letter(e.n.unwrap_or(0.0));
    t.replacen(
        "{grade}",
        &format!(
            "{} {letter}",
            if letter == "A" || letter == "F" {
                "an"
            } else {
                "a"
            }
        ),
        1,
    )
    .replacen("{n}", &e.n.map_or(String::new(), js::number_to_string), 1)
    .replacen(
        "{money}",
        &money(e.pay.or(e.n).unwrap_or(0.0), &content.economy.currency),
        1,
    )
    .replacen(
        "{skill}",
        at(&content.skills, e.skill).map_or("", |s| s.label.as_str()),
        1,
    )
}

/// Whether an event is about the player's household (`aboutUs`).
pub fn about_us(game: &Game, e: &SocialEvent) -> bool {
    let p = &game.people;
    [Some(e.a), Some(e.b), e.c].iter().flatten().any(|id| {
        *id < FORMER
            && p.everyone
                .iter()
                .find(|s| s.id == *id)
                .filter(|s| s.household >= 0.0)
                .and_then(|s| p.households.get(s.household as usize))
                .is_some_and(|h| h.player)
    })
}

/// The journal's width (`--journal-width`): the household strip stops short of it.
pub const JOURNAL_WIDTH: f32 = 340.0;

/// One line of the story: its icon, its words, maybe its time; a press shows its people.
fn line(b: &mut Build, h: &mut Hud, v: &View, e: &SocialEvent, time: Option<f64>, title: &str) {
    let tone = story_tone(&e.kind);
    let milestone = e.importance >= 2.0;
    let class = if milestone {
        format!("{tone} milestone")
    } else {
        tone.to_string()
    };
    let icon = b.ui.drawings.named(&story_icon(v.content, e));
    let id = b.id_of(("event", e.id as i64));
    let (hovered, _) = b.held(id);
    let item = El::row()
        .key(("event", e.id as i64))
        .gap(8.0)
        .pad_xy(10.0, 7.0)
        .w_full()
        .bg(if hovered { HAIRLINE } else { CLEAR }, RADIUS_SM)
        .access(Kind::Button, "")
        .tip(title)
        .class(&class)
        .sense(sense::CLICK | sense::HOVER | sense::FOCUS);
    let text = story_text(v.game, v.content, e);
    let r = b.with(item, |b| {
        b.with(
            El::new()
                .size(26.0, 26.0)
                .fixed()
                .center()
                .bg(crate::paint::faded(tone_ink(tone), 0.14), 13.0),
            |b| {
                if let Some(d) = icon {
                    b.add(El::icon(
                        d,
                        if time.is_some() { 15.0 } else { 16.0 },
                        tone_ink(tone),
                    ));
                }
            },
        );
        b.add(
            El::text(
                &text,
                Style::new(13.0, if milestone { 650 } else { 550 }),
                TEXT,
            )
            .wrapped()
            .grow(),
        );
        if let Some(m) = time {
            b.add(El::text(&v.time(m), Style::new(11.0, 600), TEXT_MUTED).tabular());
        }
    });
    if r.clicked {
        let event = e.clone();
        h.act(move |p| p.show_event(&event));
    }
}

/// The newest story events, under the top bar on the left; hidden while the journal or the town map is open.
pub(super) fn feed(b: &mut Build, h: &mut Hud, v: &View) {
    let live = &v.game.live;
    if live.journal_open || live.town_open || live.feed.is_empty() {
        return;
    }
    let list = El::column()
        .key("feed")
        .w(300.0)
        .gap(6.0)
        .absolute(None, Some(super::TOP), Some(EDGE), None)
        .access(Kind::Box, "")
        .role("list")
        .attr("aria-live", "polite")
        .class("feed");
    let feed = live.feed.clone();
    b.with(list, |b| {
        for f in &feed {
            let mut look = glass();
            look.radius = RADIUS_MD;
            b.with(
                El::new()
                    .key(f.event.id as i64)
                    .look(look)
                    .enter(crate::kit::Move::RISE),
                |b| {
                    line(b, h, v, &f.event, None, "Show");
                },
            );
        }
    });
}

/// The household's story so far, newest day first: all of it, or its big moments.
pub(super) fn journal(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    if !g.live.journal_open {
        return;
    }
    let panel = El::column()
        .key("journal")
        .w(JOURNAL_WIDTH)
        .gap(10.0)
        .pad(14.0)
        .absolute(None, Some(super::TOP), Some(EDGE), Some(EDGE))
        .look(glass())
        .sense(sense::CLICK)
        .access(Kind::Box, "")
        .role("complementary")
        .named("Journal")
        .class("journal glass");
    b.with(panel, |b| {
        b.with(
            El::row().key("head").gap(8.0).align(AlignItems::CENTER),
            |b| {
                b.icon("icon.ui.journal", 18.0, TEXT);
                b.add(El::text("Journal", TITLE, TEXT_STRONG).grow());
                if tool(
                    b,
                    "icon.ui.close",
                    "Close journal (J)",
                    "",
                    false,
                    None,
                    false,
                    28.0,
                )
                .clicked
                {
                    h.act(|p| p.game_mut().live.journal_open = false);
                }
            },
        );
        let mut chosen = usize::from(h.journal_milestones);
        if b.segmented(
            "Show",
            &[("Our home", false), ("Milestones", false)],
            &mut chosen,
            true,
        ) {
            h.journal_milestones = chosen == 1;
        }
        let milestones = h.journal_milestones;
        // The days, newest first.
        let mut days: Vec<(f64, Vec<(&SocialEvent, f64)>)> = Vec::new();
        for e in g.live.journal.iter().rev() {
            if !about_us(g, e) || (milestones && e.importance < 2.0) {
                continue;
            }
            let (day, minute) = tick_clock(e.tick);
            if days.last().map(|d| d.0) != Some(day) {
                days.push((day, Vec::new()));
            }
            days.last_mut().expect("a day").1.push((e, minute));
        }
        b.scroll(El::column().key("days").gap(12.0).grow().min_h(0.0), |b| {
            if days.is_empty() {
                super::muted(
                    b,
                    if milestones {
                        "No big moments yet. Give them time."
                    } else {
                        "Nothing has happened yet. Leave them be for a while."
                    },
                    13.0,
                );
            }
            for (day, events) in &days {
                b.with(El::column().key(*day as i64).gap(2.0), |b| {
                    let weekday = WEEKDAYS[(((*day - 1.0) % 7.0) as usize).min(6)];
                    b.add(
                        El::text(&format!("{weekday} · Day {day}"), EYEBROW, TEXT_MUTED)
                            .margin(0.0, 0.0, 0.0, 4.0),
                    );
                    for (e, minute) in events {
                        line(b, h, v, e, Some(*minute), "Show them");
                    }
                });
            }
        });
    });
}
