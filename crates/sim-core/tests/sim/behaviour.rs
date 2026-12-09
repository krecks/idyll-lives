//! How residents behave, in small scenes (from the 0.2.0 release review). Each proof keeps one bug
//! fixed: someone too tired to talk leaves others be, nobody follows someone across town for a
//! chat, practising doesn't stutter, newborns are born at age 0.

use crate::common;
use common::{TICKS_PER_MINUTE, mins};

use sim_core::social::EventKind;
use sim_core::world::{Phase, TaskKind};
use sim_core::{World, clock};

/// Two people on an empty lot, a book, and a chat (acceptance certain); energy is urgent.
const TALK: &str = r#"{
    "needs":[{"id":"energy","label":"Energy","decayPerHour":0.05},{"id":"social","label":"Social","decayPerHour":0.1},
             {"id":"fun","label":"Fun","decayPerHour":0.05}],
    "autonomy":{"urgent":["energy"],"urgentBelow":0.1},
    "objects":[{"id":"book","name":"Book","interactions":[{"id":"read","label":"Read","minutes":30,"effects":{"fun":0.6}}]}],
    "socials":[{"id":"chat","label":"Chat","minutes":10,"tags":["social"],"acceptance":{"base":1.0},
                "needs":{"social":0.4},"targetNeeds":{"social":0.4},"success":{"friendship":2,"targetFriendship":2}}],
    "bondPresets":{"roommates":{"friendship":20}},"socialRules":{"defaultBond":"roommates"}}"#;

fn talk_town(width: u32, sims: &str) -> World {
    let lot = format!(
        r#"{{"width":{width},"depth":12,"objects":[{{"def":"book","x":8,"z":3,"rot":0}}],"sims":[{sims}]}}"#
    );
    World::from_json(TALK, &lot, 5).unwrap()
}

#[test]
fn someone_too_tired_to_talk_leaves_others_be() {
    let mut w = talk_town(
        16,
        r#"{"name":"Ann","x":4.5,"z":5.5},{"name":"Bob","x":8.5,"z":5.5}"#,
    );
    // Ann is about to drop (pressed: a chat would end at once) and lonely; Bob wants to read.
    let e: f32 = std::env::var("ENERGY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.05);
    w.sims[0].needs[..3].copy_from_slice(&[e, 0.1, 1.0]);
    w.sims[1].needs[..3].copy_from_slice(&[1.0, 1.0, 0.2]);
    // Chats Bob is pulled into that end straight away (his reading dropped for nothing).
    let (mut cut_short, mut since) = (0, None);
    for t in 0..mins(30.0) {
        w.tick_once();
        if std::env::var("SHOW").is_ok() && t.is_multiple_of(TICKS_PER_MINUTE) {
            eprintln!(
                "{t}: Ann {:?} | Bob {:?} engaged {:?}",
                w.sims[0]
                    .current()
                    .map(|a| (a.task.kind, phase_name(&a.phase))),
                w.sims[1]
                    .current()
                    .map(|a| (a.task.kind, phase_name(&a.phase))),
                w.sims[1].engaged_with
            );
        }
        match (w.sims[1].engaged_with, since) {
            (Some(_), None) => since = Some(w.tick),
            (None, Some(from)) => {
                cut_short += usize::from(w.tick - from <= 2);
                since = None;
            }
            _ => {}
        }
    }
    eprintln!(
        "Bob was pulled into {cut_short} chats that ended at once in 30 minutes; his fun is {:.2}",
        w.sims[1].needs[2]
    );
    assert!(
        cut_short <= 1,
        "Bob was pulled into {cut_short} chats that ended at once"
    );
}

#[test]
fn told_to_chat_while_about_to_drop_they_leave_the_other_be() {
    let mut w = talk_town(
        16,
        r#"{"name":"Ann","x":4.5,"z":5.5},{"name":"Bob","x":8.5,"z":5.5}"#,
    );
    w.apply(sim_core::Command::SetAutonomy {
        enabled: false,
        household: None,
    })
    .unwrap();
    w.sims[0].needs[..3].copy_from_slice(&[0.05, 0.1, 1.0]);
    w.apply(sim_core::Command::Use {
        sim: 1,
        object: 0,
        interaction: 0,
    })
    .unwrap();
    for _ in 0..mins(3.0) {
        w.tick_once();
    }
    assert!(
        matches!(
            w.sims[1].current().map(|a| &a.phase),
            Some(Phase::Using { .. })
        ),
        "Bob is reading"
    );
    w.apply(sim_core::Command::Social {
        sim: 0,
        target: 1,
        social: 0,
    })
    .unwrap();
    for _ in 0..mins(5.0) {
        w.tick_once();
        assert!(
            w.sims[1].engaged_with.is_none(),
            "Bob's reading was dropped for a chat that ends at once"
        );
    }
    assert!(w.sims[0].current().is_none(), "Ann gave up on the chat");
    assert!(
        matches!(
            w.sims[1].current().map(|a| &a.phase),
            Some(Phase::Using { .. })
        ),
        "Bob reads on"
    );
}

#[test]
fn nobody_follows_someone_over_the_fence_for_a_chat() {
    // Bob, from next door, is in Ann's garden; he heads home to watch TV as lonely Ann (within
    // earshot) calls out to him.
    let content = r#"{
        "needs":[{"id":"social","label":"Social","decayPerHour":0.1},{"id":"fun","label":"Fun","decayPerHour":0.05}],
        "objects":[{"id":"tv","name":"TV","interactions":[{"id":"watch","label":"Watch","minutes":60,"effects":{"fun":0.6}}]}],
        "socials":[{"id":"chat","label":"Chat","minutes":10,"tags":["social"],"acceptance":{"base":1.0},"needs":{"social":0.4}}],
        "bondPresets":{"friends":{"friendship":40}}}"#;
    let lot = r#"{"width":40,"depth":14,
        "plots":[{"name":"West","x":0,"z":0,"w":20,"d":10,"entry":[10.5,9.5]},{"name":"East","x":20,"z":0,"w":20,"d":10,"entry":[30.5,9.5]}],
        "households":[{"name":"Ann's","plot":0,"player":true},{"name":"Bob's","plot":1}],
        "objects":[{"def":"tv","x":34,"z":2,"rot":0}],
        "sims":[{"name":"Ann","household":0,"x":10.5,"z":5.5},{"name":"Bob","household":1,"x":17.5,"z":5.5}],
        "relationships":[{"a":0,"b":1,"preset":"friends"}]}"#;
    let mut w = World::from_json(content, lot, 5).unwrap();
    w.sims[0].needs[..2].copy_from_slice(&[0.1, 1.0]);
    w.sims[1].needs[..2].copy_from_slice(&[1.0, 0.1]);
    let (mut went_after, mut talked) = (false, false);
    for _ in 0..mins(40.0) {
        w.tick_once();
        went_after |= matches!(
            w.sims[0].current().map(|a| a.task.kind),
            Some(TaskKind::Social { target: 1, .. })
        );
        talked |= w.sims[1].engaged_with == Some(0);
        let (x, z) = w.sims[0].tile();
        assert_ne!(
            w.plot_at(x, z),
            Some(1),
            "Ann followed Bob into his garden for a chat"
        );
    }
    assert!(went_after, "Ann never went to chat with Bob");
    // (He turned when she called him, and they met on her side.)
    assert!(talked, "Bob never came over to talk");
}

#[test]
fn someone_calls_a_housemate_and_they_meet_halfway() {
    let mut w = talk_town(
        24,
        r#"{"name":"Ann","x":3.5,"z":5.5},{"name":"Bob","x":11.5,"z":5.5}"#,
    );
    w.sims[0].needs[..3].copy_from_slice(&[1.0, 0.1, 1.0]);
    w.sims[1].needs[..3].copy_from_slice(&[1.0, 1.0, 1.0]);
    let (mut called, mut heeded) = (false, false);
    for _ in 0..mins(30.0) {
        w.tick_once();
        let phase = w.sims[0]
            .current()
            .map(|a| (a.task.kind, phase_name(&a.phase)));
        called |= matches!(phase, Some((TaskKind::Social { target: 1, .. }, "Calling")));
        heeded |= w.sims[1].heeding == Some(0);
        if matches!(phase, Some((_, "Conversing"))) {
            break;
        }
    }
    assert!(called, "Ann never called Bob");
    assert!(heeded, "Bob never turned to Ann");
    assert!(w.sims[1].engaged_with == Some(0), "they never talked");
    // Both walked, neither all the way.
    let (ann, bob) = (w.sims[0].pos[0], w.sims[1].pos[0]);
    eprintln!("They met at {ann:.1} and {bob:.1}");
    assert!(ann > 4.5 && bob < 10.5, "Ann at {ann:.1}, Bob at {bob:.1}");
}

#[test]
fn nobody_chats_with_someone_out_of_earshot() {
    let mut w = talk_town(
        48,
        r#"{"name":"Ann","x":3.5,"z":5.5},{"name":"Bob","x":30.5,"z":5.5}"#,
    );
    w.sims[0].needs[..3].copy_from_slice(&[1.0, 0.1, 1.0]);
    w.sims[1].needs[..3].copy_from_slice(&[1.0, 1.0, 1.0]);
    for _ in 0..mins(60.0) {
        w.tick_once();
        let social = matches!(
            w.sims[0].current().map(|a| a.task.kind),
            Some(TaskKind::Social { .. })
        );
        assert!(!social, "Ann set off across the lot to chat with Bob");
    }
}

#[test]
fn told_to_chat_from_afar_they_walk_until_in_earshot() {
    let mut w = talk_town(
        60,
        r#"{"name":"Ann","x":3.5,"z":5.5},{"name":"Bob","x":40.5,"z":5.5}"#,
    );
    w.apply(sim_core::Command::SetAutonomy {
        enabled: false,
        household: None,
    })
    .unwrap();
    w.apply(sim_core::Command::Social {
        sim: 0,
        target: 1,
        social: 0,
    })
    .unwrap();
    let phase = |w: &World| w.sims[0].current().map(|a| phase_name(&a.phase));
    for _ in 0..mins(60.0) {
        w.tick_once();
        if phase(&w) == Some("Calling") {
            break;
        }
    }
    assert_eq!(phase(&w), Some("Calling"), "Ann never called Bob");
    let gap = w.sims[1].pos[0] - w.sims[0].pos[0];
    assert!(
        gap > 2.0 && w.within_earshot(w.sims[0].pos, w.sims[1].pos),
        "Ann called from {gap:.1} m"
    );
    for _ in 0..mins(60.0) {
        w.tick_once();
        if phase(&w) == Some("Conversing") {
            break;
        }
    }
    assert_eq!(phase(&w), Some("Conversing"), "they never talked");
    assert!(w.sims[1].pos[0] < 39.5, "Bob never came to meet Ann");
}

#[test]
fn nobody_follows_someone_across_town_for_a_chat() {
    let mut w = talk_town(
        80,
        r#"{"name":"Ann","x":4.5,"z":5.5},{"name":"Bob","x":6.5,"z":5.5}"#,
    );
    w.sims[0].needs[..3].copy_from_slice(&[1.0, 0.1, 1.0]);
    w.sims[1].needs[..3].copy_from_slice(&[1.0, 1.0, 1.0]);
    // Ann decides to chat with Bob...
    let chatting = |w: &World| {
        matches!(
            w.sims[0].current().map(|a| a.task.kind),
            Some(TaskKind::Social { target: 1, .. })
        )
    };
    for _ in 0..mins(10.0) {
        if chatting(&w) {
            break;
        }
        w.tick_once();
    }
    assert!(chatting(&w), "Ann never went to chat with Bob");
    // ...and Bob is told to walk to the far end and back (busy: not someone to talk to).
    for x in [75.5, 3.5, 75.5] {
        w.apply(sim_core::Command::MoveTo { sim: 1, x, z: 5.5 })
            .unwrap();
    }
    let mut minutes = 0;
    while chatting(&w) && minutes < 120 {
        for _ in 0..TICKS_PER_MINUTE {
            w.tick_once();
        }
        minutes += 1;
    }
    eprintln!(
        "Ann followed Bob for {minutes} minutes; she's at {:.1}",
        w.sims[0].pos[0]
    );
    assert!(minutes <= 15, "Ann followed Bob for {minutes} minutes");
}

/// A TV and a toilet; the bladder is urgent, and a programme is long enough to run it out.
const PRESSED: &str = r#"{
    "needs":[{"id":"fun","label":"Fun","decayPerHour":0.05},{"id":"bladder","label":"Bladder","decayPerHour":0.1},
             {"id":"energy","label":"Energy","decayPerHour":0.05}],
    "autonomy":{"urgent":["bladder"],"urgentBelow":0.1},
    "objects":[{"id":"tv","name":"TV","interactions":[
        {"id":"watch","label":"Watch","minutes":60,"effects":{"fun":0.8}}]},
      {"id":"toilet","name":"Toilet","interactions":[
        {"id":"use","label":"Use","minutes":5,"effects":{"bladder":1.0}}]}]}"#;

#[test]
fn an_urgent_need_doesnt_choose_a_programme_it_would_stop_at_once() {
    let lot = r#"{"width":12,"depth":12,
        "plots":[{"name":"Home","x":0,"z":0,"w":12,"d":12,"entry":[5.5,11.5]}],
        "households":[{"name":"Home","plot":0,"player":true}],
        "objects":[{"def":"tv","x":2,"z":2,"rot":0},{"def":"toilet","x":8,"z":2,"rot":0}],
        "sims":[{"name":"Ann","x":5.5,"z":7.5}]}"#;
    let mut w = World::from_json(PRESSED, lot, 5).unwrap();
    // Bored and about to burst: the TV is tempting, but watching it would be cut off at once.
    w.sims[0].needs[..3].copy_from_slice(&[0.0, 0.05, 1.0]);
    let (mut tv_starts, mut toilet, mut was) = (0, false, false);
    for _ in 0..mins(30.0) {
        w.tick_once();
        let using_tv = matches!(
            w.sims[0].current().map(|a| (&a.task.kind, &a.phase)),
            Some((TaskKind::Use { object: 0, .. }, Phase::Using { .. }))
        );
        tv_starts += usize::from(using_tv && !was);
        was = using_tv;
        toilet |= matches!(
            w.sims[0].current().map(|a| (&a.task.kind, &a.phase)),
            Some((TaskKind::Use { object: 1, .. }, Phase::Using { .. }))
        );
    }
    eprintln!(
        "Ann started watching {tv_starts} times; toilet {toilet}; bladder {:.2}",
        w.sims[0].needs[1]
    );
    assert!(
        toilet && w.sims[0].needs[1] > 0.9,
        "Ann never dealt with the urgent need"
    );
    assert!(
        tv_starts <= 2,
        "Ann started watching {tv_starts} times in 30 minutes"
    );
}

#[test]
fn practising_with_nothing_else_to_do_doesnt_stutter() {
    let content = r#"{
        "needs":[{"id":"fun","label":"Fun","decayPerHour":0.05}],
        "skills":[{"id":"gardening","label":"Gardening"}],
        "skillRules":{"interest":0.05},
        "objects":[{"id":"flowerbed","name":"Flowerbed","interactions":[
            {"id":"tend","label":"Tend","minutes":20,"effects":{"fun":0.12},"skills":{"gardening":0.3}}]}]}"#;
    let lot = r#"{"width":12,"depth":12,"objects":[{"def":"flowerbed","x":5,"z":5,"rot":0}],"sims":[{"name":"Ann","x":5.5,"z":7.5}]}"#;
    let mut w = World::from_json(content, lot, 5).unwrap();
    w.sims[0].needs[0] = 1.0;
    let (mut starts, mut was) = (0, false);
    for _ in 0..mins(30.0) {
        w.tick_once();
        let now = matches!(
            w.sims[0].current().map(|a| &a.phase),
            Some(Phase::Using { .. })
        );
        starts += usize::from(now && !was);
        was = now;
    }
    eprintln!(
        "Ann started tending {starts} times in 30 minutes (skill {:.3})",
        w.sims[0].skills[0]
    );
    assert!(
        starts <= 2,
        "Ann started tending {starts} times in 30 minutes"
    );
}

/// A bed and a toilet; energy and the bladder are urgent below 0.1.
const NIGHT: &str = r#"{
    "needs":[{"id":"energy","label":"Energy","decayPerHour":0.05},{"id":"bladder","label":"Bladder","decayPerHour":0.1}],
    "autonomy":{"urgent":["energy","bladder"],"urgentBelow":0.1},
    "dayRhythm":{"sleepTags":["sleep"]},
    "objects":[{"id":"bed","name":"Bed","footprint":[1,2],"interactions":[
        {"id":"sleep","label":"Sleep","minutes":480,"pose":"lie","effects":{"energy":1.0},"tags":["sleep"]}]},
      {"id":"toilet","name":"Toilet","interactions":[{"id":"use","label":"Use","minutes":5,"effects":{"bladder":1.0},"after":"wash"}]},
      {"id":"sink","name":"Sink","interactions":[{"id":"wash","label":"Wash hands","minutes":1,"effects":{"bladder":0.0},"tags":["wash"],"autonomous":false}]}]}"#;

fn night_town() -> World {
    let lot = r#"{"width":12,"depth":12,"plots":[{"name":"Home","x":0,"z":0,"w":12,"d":12,"entry":[5.5,11.5]}],
        "households":[{"name":"Home","plot":0,"player":true}],
        "objects":[{"def":"bed","x":2,"z":2,"rot":0},{"def":"toilet","x":8,"z":2,"rot":0},{"def":"sink","x":10,"z":2,"rot":0}],
        "sims":[{"name":"Ann","x":5.5,"z":7.5},{"name":"Bob","x":2.5,"z":5.5}]}"#;
    World::from_json(NIGHT, lot, 5).unwrap()
}

#[test]
fn worn_out_with_every_bed_taken_they_still_finish_on_the_toilet() {
    let mut w = night_town();
    // Bob has the only bed; Ann is worn out (nothing she can do about it) and needs the toilet.
    w.apply(sim_core::Command::Use {
        sim: 1,
        object: 0,
        interaction: 0,
    })
    .unwrap();
    w.sims[0].needs[..2].copy_from_slice(&[0.05, 0.3]);
    let mut on_toilet = 0;
    for _ in 0..mins(20.0) {
        w.tick_once();
        w.sims[0].needs[0] = 0.05;
        if matches!(w.sims[0].current(), Some(a) if matches!(a.task.kind, TaskKind::Use { object: 1, .. }) && matches!(a.phase, Phase::Using { .. }))
        {
            on_toilet += 1;
        }
    }
    assert!(
        matches!(
            w.sims[1].current().map(|a| a.task.kind),
            Some(TaskKind::Use { object: 0, .. })
        ),
        "Bob is in bed"
    );
    let minutes = on_toilet as f32 * sim_core::MINUTES_PER_TICK;
    assert!(
        minutes >= 2.0 && w.sims[0].needs[1] > 0.9,
        "Ann was cut off on the toilet: {minutes:.2} minutes, bladder {:.2}",
        w.sims[0].needs[1]
    );
}

#[test]
fn practice_lasts_its_time_while_the_skill_is_wanted() {
    let content = r#"{
        "needs":[{"id":"fun","label":"Fun","decayPerHour":0.05}],
        "skills":[{"id":"gardening","label":"Gardening"}],
        "skillRules":{"interest":0.05,"maxLevel":10},
        "objects":[{"id":"flowerbed","name":"Flowerbed","interactions":[
            {"id":"tend","label":"Tend","minutes":20,"effects":{"fun":0.12},"skills":{"gardening":0.3}}]}]}"#;
    let lot = r#"{"width":12,"depth":12,"objects":[{"def":"flowerbed","x":5,"z":5,"rot":0}],"sims":[{"name":"Ann","x":5.5,"z":7.5}]}"#;
    // Told to tend it with fun full: for its 20 minutes while she'd like to get better at it;
    // a master gardener stops as soon as it's no fun any more (nothing left to learn).
    for (skill, lasts) in [(0.0, 15.0), (10.0, 1.0)] {
        let mut w = World::from_json(content, lot, 5).unwrap();
        w.apply(sim_core::Command::SetAutonomy {
            enabled: false,
            household: None,
        })
        .unwrap();
        w.sims[0].needs[0] = 1.0;
        w.sims[0].skills[0] = skill;
        w.apply(sim_core::Command::Use {
            sim: 0,
            object: 0,
            interaction: 0,
        })
        .unwrap();
        let mut using = 0;
        for _ in 0..mins(30.0) {
            w.tick_once();
            using += usize::from(matches!(
                w.sims[0].current().map(|a| &a.phase),
                Some(Phase::Using { .. })
            ));
        }
        let minutes = using as f32 * sim_core::MINUTES_PER_TICK;
        eprintln!("skill {skill}: tended for {minutes:.1} minutes");
        assert!(
            if skill == 0.0 {
                minutes >= lasts
            } else {
                minutes <= lasts
            },
            "skill {skill}: tended for {minutes:.1} minutes"
        );
    }
}

/// An order holds against needs: told to watch television, a resident watches it to the end,
/// with free will off even as the essentials run low (`urgentBelow`), and with free will on while
/// none is urgent. (Only a need running out ends it: an accident.)
#[test]
fn an_order_holds_against_needs() {
    use sim_core::Command;
    let content = common::content();
    let town = common::town(&content, 7, 2);
    for (free_will, low) in [(false, 0.12), (true, 0.4)] {
        let mut w = World::from_json(&content, &town, 7).unwrap();
        let h = w.households.iter().position(|h| h.player).unwrap();
        w.households[h].funds = 100_000;
        w.apply(Command::SetAutonomy {
            enabled: free_will,
            household: Some(h as u32),
        })
        .unwrap();
        let noon = clock::tick_at(1, 12.0 * 60.0).unwrap();
        while w.tick < noon {
            w.tick_once();
        }
        w.apply(Command::Buy {
            household: h as u32,
            object: "tv".into(),
            at: None,
            colors: Default::default(),
            turn: None,
            offset: None,
            size: None,
            tall: None,
        })
        .unwrap();
        let tv = w.objects.last().unwrap().stable;
        let tv_at = w.index_of(tv).unwrap() as u32;
        let sim = w
            .sims
            .iter()
            .position(|s| s.household as usize == h)
            .unwrap();
        let n = w.content.needs.len();
        w.sims[sim].needs[..n].fill(low);
        let fun = w.content.needs.iter().position(|d| d.id == "fun").unwrap();
        w.sims[sim].needs[fun] = 0.0;
        w.apply(Command::Use {
            sim: sim as u32,
            object: tv,
            interaction: 0,
        })
        .unwrap();
        let (mut watched, mut other) = (0u64, None);
        // (Time for the walk home first: at noon with free will on they may be out in town.)
        for _ in 0..mins(150.0) {
            w.tick_once();
            match w.sims[sim].current().map(|a| (a.task.kind, &a.phase)) {
                Some((TaskKind::Use { object, .. }, Phase::Using { .. })) if object == tv_at => {
                    watched += 1
                }
                Some((TaskKind::Use { object, .. }, _)) if object == tv_at => {}
                None if watched > 0 => break,
                what => {
                    other = Some(format!("{what:?}"));
                    break;
                }
            }
        }
        let minutes = watched / TICKS_PER_MINUTE;
        assert!(
            other.is_none(),
            "free will {free_will}: {other:?} after {minutes} minutes of television"
        );
        assert!(
            minutes >= 59,
            "free will {free_will}: watched for {minutes} minutes"
        );
    }
}

#[test]
fn newborns_are_born_at_age_zero() {
    let content = common::content();
    let town = common::town(&content, 7, 2);
    let mut w = World::from_json(&content, &town, 7).unwrap();
    let h = w.households.iter().position(|h| h.player).unwrap();
    let adults: Vec<u32> = w
        .sims
        .iter()
        .filter(|s| s.household as usize == h && s.adult(&w.content))
        .map(|s| s.id)
        .collect();
    w.households[h].expecting = Some(sim_core::world::Expecting {
        parents: [adults[0], adults[1]],
        due: 2,
    });
    let midnight = clock::tick_at(2, 0.0).unwrap();
    while w.tick < midnight {
        w.tick_once();
    }
    let born = w
        .events
        .iter()
        .find(|e| e.kind == EventKind::Born)
        .expect("the baby was born");
    let (baby, parent) = (born.a as usize, adults[0] as usize);
    let age = w.sims[baby].age;
    eprintln!("born at age {age}");
    assert_eq!(age, 0.0, "a newborn is a day's ageing old already");
    // From the next midnight on, a day older each night, like everyone else.
    let before = w.sims[parent].age;
    let midnight = clock::tick_at(3, 0.0).unwrap();
    while w.tick < midnight {
        w.tick_once();
    }
    assert!(
        w.sims[baby].age > 0.0 && w.sims[baby].age == w.sims[parent].age - before,
        "the baby ages from the next night"
    );
}

fn phase_name(p: &Phase) -> &'static str {
    match p {
        Phase::Routing { .. } => "Routing",
        Phase::Using { .. } => "Using",
        Phase::Calling { .. } => "Calling",
        Phase::Waiting { .. } => "Waiting",
        Phase::Conversing { .. } => "Conversing",
        Phase::Queued { .. } => "Queued",
        Phase::Knocking { .. } => "Knocking",
        Phase::Boarding { .. } => "Boarding",
        Phase::Alighting { .. } => "Alighting",
        Phase::Driving => "Driving",
        Phase::AtKerb { .. } => "AtKerb",
    }
}
