//! The editor's state over a fake screen (`editor.svelte.ts`): a tool taken in hand draws a street, the session asks the
//! host to settle after the pause, the host's answers put the town on screen, and the ghosts, the zones and the hint are
//! drawn as the TS draws them. (No TS test: the state is the Svelte glue; this is a smoke test of the same flow.)

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use client_base::protocol_town::RoadKind;
use client_base::render_types::{LandCursor, TownGhosts};
use client_worldgen::open_draft::UseLayer;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::NeighbourhoodDraft;

use super::super::problems::TownIssues;
use super::super::session::{Batch, QUIET_ONE, Settled};
use super::super::state::{EditorHost, TownEditorState};
use super::super::tools::{EditStep, ToolId, TownEditor};
use super::*;

#[derive(Default)]
struct Seen {
    settles: Vec<(u64, Arc<NeighbourhoodDraft>)>,
    shows: Vec<u64>,
    checks: usize,
    ghosts: Vec<Option<TownGhosts>>,
    toasts: Vec<String>,
    edited: usize,
}

struct Screen(Rc<RefCell<Seen>>);

impl EditorHost<()> for Screen {
    fn land_at(&self, x: f64, y: f64) -> Option<Pt> {
        Some([x, y])
    }
    fn scale(&self, _x: f64, _y: f64) -> f64 {
        1.0
    }
    fn ghosts(&mut self, g: Option<TownGhosts>) {
        self.0.borrow_mut().ghosts.push(g);
    }
    fn brush(&mut self, _c: Option<LandCursor>) {}
    fn set_uses(&mut self, _l: Option<UseLayer>, _h: Option<Vec<u8>>) {}
    fn settle(&mut self, run: u64, plan: &Arc<NeighbourhoodDraft>, _ops: usize, _batch: &Batch) {
        self.0.borrow_mut().settles.push((run, plan.clone()));
    }
    fn show(&mut self, run: u64, _settled: &Settled<()>, _plan: &Arc<NeighbourhoodDraft>) {
        self.0.borrow_mut().shows.push(run);
    }
    fn check(&mut self, _plan: &Arc<NeighbourhoodDraft>, _base: Option<&TownIssues>) {
        self.0.borrow_mut().checks += 1;
    }
    fn edited(&mut self, _before: &NeighbourhoodDraft, _after: &NeighbourhoodDraft) {
        self.0.borrow_mut().edited += 1;
    }
    fn toast(&mut self, text: &str, _ms: f64) {
        self.0.borrow_mut().toasts.push(text.into());
    }
    fn glide(&mut self, _plot: Option<usize>) {}
}

#[test]
fn a_street_drawn_with_the_tool_in_hand_is_settled_once_edits_pause_and_put_on_screen() {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut ed = TownEditorState::new(Screen(seen.clone()), cc(), EditStep::Build, 7);
    ed.templates_loaded(tt());
    let base = Arc::new(town(30.0, None));
    ed.attach(Some((base.clone(), None, None, None)));
    assert!(ed.ready());
    assert_eq!(
        ed.tools().iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![
            ToolId::Select,
            ToolId::Street,
            ToolId::Lot,
            ToolId::Village,
            ToolId::Remove
        ]
    );
    // (No houses along these streets: the templates have none.)
    ed.choices().street.along = super::super::tools::Along::None;
    ed.take(Some(ToolId::Street));
    assert_eq!(ed.tool_id(), Some(ToolId::Street));
    // A street from the high street to Far Lane, over the river, by clicks.
    ed.stage_hover(87.0, MAIN_Z + 12.0);
    assert!(
        ed.hint_line()
            .unwrap()
            .contains("Click to start a street off High Street")
    );
    for (x, y) in [(87.0, MAIN_Z + 8.0), (87.0, FAR_Z - 3.0)] {
        assert!(ed.stage_down(x, y));
        ed.stage_up();
    }
    assert_eq!(ed.plan().unwrap().roads.len(), 4 + 3, "split at its bridge");
    assert_eq!(ed.edits(), 1);
    assert_eq!(seen.borrow().edited, 1);
    assert!(ed.selected().is_some());
    // The edit's ghosts are over the town at once.
    assert!(
        seen.borrow()
            .ghosts
            .last()
            .unwrap()
            .as_ref()
            .is_some_and(|g| !g.roads.is_empty())
    );
    // Once edits pause, the host is asked to settle it; its answer puts the town on screen.
    ed.tick(QUIET_ONE - 1.0);
    assert!(seen.borrow().settles.is_empty());
    ed.tick(QUIET_ONE);
    let (run, plan) = seen.borrow().settles[0].clone();
    assert!(Arc::ptr_eq(&plan, &ed.plan().unwrap()));
    ed.settled(
        run,
        Ok(Settled {
            draft: plan.clone(),
            preview: (),
            refused: vec![],
            step: None,
            marks: None,
        }),
    );
    assert_eq!(seen.borrow().shows, vec![run]);
    ed.shown(run, Ok(()));
    assert!(!ed.settling());
    assert!(Arc::ptr_eq(&ed.shown_town().unwrap().0, &plan));
    // (The town on screen is the plan's: no ghosts of the edit are left.)
    assert!(
        seen.borrow()
            .ghosts
            .last()
            .unwrap()
            .as_ref()
            .is_none_or(|g| g
                .roads
                .iter()
                .all(|r| r.tone != client_base::render_types::GhostRoadTone::Laid))
    );
    // Undo is an edit too.
    ed.undo();
    assert_eq!(ed.plan().unwrap().roads.len(), 4);
    assert_eq!(seen.borrow().edited, 2);
    // A tool put down: nothing in hand.
    ed.take(Some(ToolId::Street));
    assert_eq!(ed.tool_id(), None);
    let _ = RoadKind::Street;
}

#[test]
fn the_panel_says_the_tool_in_hand_and_a_road_picked_and_its_presses_edit() {
    use super::super::cards::Cards;
    use super::super::pick::Picked;
    use client_ui::screens::editor::{EditAsk, Picked as Card, ToolCard};
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut ed = TownEditorState::new(Screen(seen.clone()), cc(), EditStep::Build, 7);
    ed.templates_loaded(tt());
    ed.attach(Some((Arc::new(town(30.0, None)), None, None, None)));
    let mut cards = Cards::default();
    // The palette's Street: its card, the kind by where it runs.
    ed.act(&mut cards, EditAsk::Take(1));
    let p = ed.panel(&cards, false, "Bramley");
    assert_eq!(p.tool, Some(1));
    assert_eq!(p.tools[1].id, "street");
    let ToolCard::Street(s) = &p.card else {
        panic!("the Street tool's card")
    };
    assert_eq!(s.kind, 0);
    assert!(s.kind_hint.contains("Bramley"));
    // The card's one-way taken: the tool draws one-way streets.
    ed.act(&mut cards, EditAsk::OneWay(true));
    assert!(ed.choices_ref().street.oneway);
    // A road picked: its card, and removing it from there is an edit.
    let roads = ed.plan().unwrap().roads.len();
    let r = (0..roads)
        .find(|r| {
            ed.select(Some(Picked::Road(*r)));
            matches!(ed.panel(&cards, false, "").picked, Card::Road(ref c) if !c.removal.refused)
        })
        .expect("a road that may go");
    let Card::Road(c) = ed.panel(&cards, false, "").picked else {
        panic!("a road's card")
    };
    assert!(c.removal.button.starts_with("Remove"));
    ed.act(&mut cards, EditAsk::RemoveRoad);
    assert!(ed.plan().unwrap().roads.len() < roads, "road {r} removed");
    assert_eq!(ed.edits(), 1);
    assert!(ed.panel(&cards, false, "").can_undo);
    // Reset is asked first.
    ed.act(&mut cards, EditAsk::Reset);
    assert!(ed.panel(&cards, false, "").resetting);
    ed.act(&mut cards, EditAsk::ResetAnswer(true));
    assert_eq!(ed.plan().unwrap().roads.len(), roads);
    // Off while the step's town is made: no card.
    assert_eq!(ed.panel(&cards, true, "").card, ToolCard::None);
}
