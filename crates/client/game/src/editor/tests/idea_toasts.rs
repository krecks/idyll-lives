//! `ideaToasts.ts` (no TS test): a toast for each new idea of the household, once the resident is known; answered, what it asks
//! of the game; gone with the idea; the oldest dropped past four.

use std::sync::Arc;

use client_base::content_index::Content;
use client_base::protocol_ui::SimView;
use client_worldgen::shipped::content;
use serde_json::{Value, json};

use super::super::idea_toasts::*;

struct World;
impl IdeaWorld for World {
    fn content(&self) -> &Content {
        content()
    }
    fn broken_at_home(&self, _def: &str) -> bool {
        false
    }
}

#[derive(Default)]
struct Sink {
    asked: Vec<(u64, String)>,
    dropped: Vec<u64>,
    chimes: usize,
}
impl ToastSink for Sink {
    fn ask(&mut self, text: &str, _icon: Option<&str>, _title: Option<&str>) -> u64 {
        let id = self.asked.len() as u64 + 1;
        self.asked.push((id, text.into()));
        id
    }
    fn drop_toast(&mut self, id: u64) {
        self.dropped.push(id);
    }
    fn chime(&mut self) {
        self.chimes += 1;
    }
}

fn goal(def: &str, target: f64) -> Value {
    json!({ "def": def, "kind": "skill", "icon": "", "progress": 0, "trend": 0, "skill": null, "category": null, "object": null,
        "target": target, "sinceDay": 0, "steps": [] })
}

fn sim(id: f64, name: &str, suggestions: Vec<Value>, purchase: Value) -> Arc<SimView> {
    Arc::new(
        serde_json::from_value(json!({
            "id": id, "detail": true, "name": name, "household": 0, "traits": [], "perks": [], "plot": null, "awayUntil": null,
            "visiting": null, "job": null, "needs": [], "mood": 0, "emotion": null, "feelings": [], "actions": [], "skills": [],
            "plan": { "routines": [], "skipHousehold": [], "current": null, "history": [], "goals": [], "suggestions": suggestions,
                "wishes": [], "homeWishes": [], "adherence": 1, "purchase": purchase }
        }))
        .expect("a resident"),
    )
}

#[test]
fn a_toast_for_each_new_idea_answered_it_asks_the_game_gone_with_the_idea() {
    let def = content().goals[0].id.clone();
    let mut toasts = IdeaToasts::new();
    let mut sink = Sink::default();
    // (What they had when they turned up isn't new.)
    toasts.update(
        &[sim(1.0, "Mika", vec![goal(&def, 3.0)], Value::Null)],
        &World,
        &mut sink,
        true,
    );
    assert!(sink.asked.is_empty());
    // A second idea, and a purchase.
    let buy = json!({ "object": content().shop[0].id, "price": 120, "declines": 0 });
    toasts.update(
        &[sim(
            1.0,
            "Mika",
            vec![goal(&def, 3.0), goal(&def, 5.0)],
            buy,
        )],
        &World,
        &mut sink,
        true,
    );
    assert_eq!(sink.asked.len(), 2);
    assert!(
        sink.asked[0].1.starts_with("Mika has an idea: "),
        "{}",
        sink.asked[0].1
    );
    assert!(
        sink.asked[1].1.starts_with("Mika would like to buy "),
        "{}",
        sink.asked[1].1
    );
    assert!(sink.asked[1].1.ends_with("($120)"), "{}", sink.asked[1].1);
    assert_eq!(sink.chimes, 2);
    // (Answered: where the idea is on their list now.)
    assert_eq!(
        toasts.answer(1, true),
        Some(IdeaAction::AcceptSuggestion { sim: 1.0, index: 1 })
    );
    assert_eq!(
        toasts.answer(2, false),
        Some(IdeaAction::DeclinePurchase { sim: 1.0 })
    );
    assert_eq!(toasts.answer(2, false), None);
    // The same ideas again: no new toasts. A purchase gone: its toast goes (none is open: answered).
    toasts.update(
        &[sim(
            1.0,
            "Mika",
            vec![goal(&def, 3.0), goal(&def, 5.0)],
            Value::Null,
        )],
        &World,
        &mut sink,
        true,
    );
    assert_eq!(sink.asked.len(), 2);
    // (An idea that goes takes its toast down.)
    toasts.update(
        &[sim(1.0, "Mika", vec![goal(&def, 9.0)], Value::Null)],
        &World,
        &mut sink,
        false,
    );
    assert_eq!(sink.asked.len(), 3);
    assert_eq!(sink.chimes, 2);
    toasts.update(
        &[sim(1.0, "Mika", vec![], Value::Null)],
        &World,
        &mut sink,
        true,
    );
    assert_eq!(sink.dropped, vec![3]);
    toasts.clear(&mut sink);
}
