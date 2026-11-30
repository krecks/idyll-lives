//! `townEditor.test.ts`: the edit session (13 cases), then the Problems list and picking on a generated town.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan};
use client_base::render_types::{GhostLot, GhostLotTone, GhostRoad, GhostRoadTone, TownGhosts};
use client_worldgen::edit::Made;
use client_worldgen::edit_history::TownHistory;
use client_worldgen::land_follow::EditRefusal;
use client_worldgen::open_draft::{OpenWorldDraft, UseLayer};
use client_worldgen::town_types::NeighbourhoodDraft;

use super::super::ghosts::edit_ghosts;
use super::super::problems::{Issue, TownIssues};
use super::super::session::*;
use super::tt;
use std::sync::Arc;

type D = Arc<NeighbourhoodDraft>;

/// A draft standing for a town (the session compares them by identity only).
fn draft(name: &str) -> D {
    Arc::new(NeighbourhoodDraft {
        name: name.into(),
        size: None,
        width: 0.0,
        depth: 0.0,
        slots: vec![],
        roads: vec![],
        greens: vec![],
        households: vec![],
        shells: None,
        residents_most: None,
        seed: None,
        world: None,
        open: None,
        diagnostics: None,
    })
}

fn edit(d: &D) -> client_worldgen::edit::Edited {
    Ok(Made::of((**d).clone(), vec![]))
}

enum Req {
    Settle(u64, D, usize, Batch),
    Show(u64),
}

type Check = Option<Box<dyn Fn(&D) -> TownIssues>>;
type Asked = Rc<RefCell<Vec<(Vec<D>, Option<Vec<String>>)>>>;
type SettleFn = Box<dyn FnMut(&D, usize, &Batch) -> Result<Settled<()>, Failed>>;
type ShowFn = Box<dyn FnMut() -> Result<(), Failed>>;

struct Hooks {
    now: Rc<Cell<f64>>,
    queue: Rc<RefCell<VecDeque<Req>>>,
    settles: Rc<RefCell<Vec<D>>>,
    shown: Rc<RefCell<Vec<D>>>,
    kept: Rc<Cell<usize>>,
    changed: Rc<Cell<usize>>,
    told: Rc<RefCell<Vec<String>>>,
    check: Check,
}

impl SessionHooks<()> for Hooks {
    fn now(&self) -> f64 {
        self.now.get()
    }
    fn settle(&mut self, run: u64, plan: &D, ops: usize, batch: &Batch) {
        self.settles.borrow_mut().push(plan.clone());
        self.queue
            .borrow_mut()
            .push_back(Req::Settle(run, plan.clone(), ops, batch.clone()));
    }
    fn show(&mut self, run: u64, settled: &Settled<()>, _plan: &D) {
        self.shown.borrow_mut().push(settled.draft.clone());
        self.queue.borrow_mut().push_back(Req::Show(run));
    }
    fn kept(&mut self, _settled: &D, _plan: &D) {
        self.kept.set(self.kept.get() + 1);
    }
    fn changed(&mut self) {
        self.changed.set(self.changed.get() + 1);
    }
    fn check(&mut self, plan: &D, _base: Option<&TownIssues>) -> Option<Checked> {
        self.check.as_ref().map(|c| Checked::Now(c(plan)))
    }
    fn report(&mut self, why: &str) {
        self.told.borrow_mut().push(why.into());
    }
}

/// A session and the host that answers it: timers the test moves on by hand, and the settles' answers.
struct Rig {
    s: EditSession<(), Hooks>,
    now: Rc<Cell<f64>>,
    queue: Rc<RefCell<VecDeque<Req>>>,
    settles: Rc<RefCell<Vec<D>>>,
    shown: Rc<RefCell<Vec<D>>>,
    changed: Rc<Cell<usize>>,
    told: Rc<RefCell<Vec<String>>>,
    kept: Rc<Cell<usize>>,
    settle_fn: Rc<RefCell<SettleFn>>,
    show_fn: Rc<RefCell<ShowFn>>,
    /// Hold each settle until `release`d.
    hold: Rc<Cell<bool>>,
    held: VecDeque<(u64, Result<Settled<()>, Failed>)>,
}

fn plain(plan: &D, _ops: usize, _b: &Batch) -> Result<Settled<()>, Failed> {
    Ok(Settled {
        draft: plan.clone(),
        preview: (),
        refused: vec![],
        step: None,
        marks: None,
    })
}

fn rig_with(
    base: D,
    settle_fn: SettleFn,
    show_fn: ShowFn,
    hold: bool,
    check: Check,
    over: Option<(TownHistory, D)>,
    marks: Option<Vec<String>>,
) -> Rig {
    let now = Rc::new(Cell::new(0.0));
    let queue = Rc::new(RefCell::new(VecDeque::new()));
    let (settles, shown) = (Rc::new(RefCell::new(vec![])), Rc::new(RefCell::new(vec![])));
    let (changed, kept, told) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
        Rc::new(RefCell::new(vec![])),
    );
    let hooks = Hooks {
        now: now.clone(),
        queue: queue.clone(),
        settles: settles.clone(),
        shown: shown.clone(),
        kept: kept.clone(),
        changed: changed.clone(),
        told: told.clone(),
        check,
    };
    let (history, from) = match over {
        Some((h, f)) => (Some(h), Some(f)),
        None => (None, None),
    };
    let mut r = Rig {
        s: EditSession::new(base, hooks, history, from, marks),
        now,
        queue,
        settles,
        shown,
        changed,
        told,
        kept,
        settle_fn: Rc::new(RefCell::new(settle_fn)),
        show_fn: Rc::new(RefCell::new(show_fn)),
        hold: Rc::new(Cell::new(hold)),
        held: VecDeque::new(),
    };
    r.pump();
    r
}

fn rig(base: D) -> Rig {
    rig_with(
        base,
        Box::new(plain),
        Box::new(|| Ok(())),
        false,
        None,
        None,
        None,
    )
}

impl Rig {
    /// The host answers what the session asked.
    fn pump(&mut self) {
        loop {
            let Some(req) = self.queue.borrow_mut().pop_front() else {
                break;
            };
            match req {
                Req::Settle(id, plan, ops, batch) => {
                    let answer = (self.settle_fn.borrow_mut())(&plan, ops, &batch);
                    if self.hold.get() {
                        self.held.push_back((id, answer));
                    } else {
                        self.s.settle_done(id, answer);
                    }
                }
                Req::Show(id) => {
                    let r = (self.show_fn.borrow_mut())();
                    self.s.show_done(id, r);
                }
            }
        }
    }

    /// Time moved on `ms`, every timer due meanwhile run in turn.
    fn advance(&mut self, ms: f64) {
        let end = self.now.get() + ms;
        while let Some(due) = self.s.next_due().filter(|d| *d <= end) {
            self.now.set(due.max(self.now.get()));
            self.s.tick();
            self.pump();
        }
        self.now.set(end);
        self.pump();
    }

    /// The oldest held settle answered.
    fn release(&mut self) {
        if let Some((id, a)) = self.held.pop_front() {
            self.s.settle_done(id, a);
        }
        self.advance(0.0);
    }

    fn settle_names(&self) -> Vec<String> {
        self.settles
            .borrow()
            .iter()
            .map(|d| d.name.clone())
            .collect()
    }
}

fn layer(n: f64) -> UseLayer {
    UseLayer {
        v: 1,
        cols: 1.0,
        rows: 1.0,
        cells: vec![1.0, n],
    }
}

fn open_of(uses: UseLayer) -> OpenWorldDraft {
    OpenWorldDraft {
        uses: Some(uses),
        ..super::town(30.0, None).open.expect("an open world")
    }
}

#[test]
fn an_edit_of_the_zones_alone_isnt_settled_the_town_on_screen_takes_the_zones_and_its_undo_too_one_of_the_land_after_it_is()
 {
    let base = Arc::new(NeighbourhoodDraft {
        open: Some(open_of(layer(0.0))),
        ..(*draft("base")).clone()
    });
    let mut r = rig(base.clone());
    let zoned = Arc::new(NeighbourhoodDraft {
        open: Some(open_of(layer(1.0))),
        ..(*base).clone()
    });
    r.s.apply_draft(zoned.clone(), false);
    r.advance(QUIET * 2.0);
    assert!(r.settles.borrow().is_empty());
    assert!(r.shown.borrow().is_empty());
    assert!(!r.s.pending());
    assert_eq!(
        r.s.settled.open.as_ref().unwrap().uses,
        zoned.open.as_ref().unwrap().uses
    );
    r.s.undo();
    r.advance(QUIET * 2.0);
    assert!(r.settles.borrow().is_empty());
    assert_eq!(r.kept.get(), 2);
    assert_eq!(
        r.s.settled.open.as_ref().unwrap().uses,
        base.open.as_ref().unwrap().uses
    );
    // (A road drawn after it: settled as ever, zones and all.)
    let road = Arc::new(NeighbourhoodDraft {
        roads: vec![RoadPlan {
            points: vec![],
            width: 7.0,
            ends: [RoadEnd::Out, RoadEnd::Out],
            name: None,
            lots: None,
            island: None,
            kind: None,
            area: None,
            bridge: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        }],
        ..(*zoned).clone()
    });
    r.s.apply_draft(road.clone(), false);
    r.advance(QUIET * 2.0);
    assert_eq!(r.settles.borrow().len(), 1);
    assert_eq!(*r.settles.borrow()[0], *road);
}

#[test]
fn an_edit_takes_at_once_the_town_is_settled_once_edits_have_paused_once_for_several() {
    let mut r = rig(draft("base"));
    let (a, b) = (draft("a"), draft("b"));
    // (Edits made in a run, as the Lot tool's homes: the longer pause.)
    r.s.apply_draft(a.clone(), true);
    assert!(Arc::ptr_eq(&r.s.plan, &a));
    assert!(r.s.pending());
    r.advance(QUIET - 100.0);
    r.s.apply_draft(b.clone(), true);
    r.advance(QUIET - 1.0);
    assert!(r.settles.borrow().is_empty());
    r.advance(1.0);
    assert_eq!(r.settle_names(), vec!["b"]);
    assert!(Arc::ptr_eq(&r.shown.borrow()[0], &b));
    assert!(Arc::ptr_eq(&r.s.settled, &b));
    assert!(!r.s.pending());
    assert_eq!(r.s.timings.len(), 1);
}

#[test]
fn an_edit_on_its_own_is_settled_after_the_short_pause_the_marks_the_town_was_laid_with_go_to_the_first_settle()
 {
    let asked: Rc<RefCell<Vec<Option<Vec<String>>>>> = Rc::default();
    let log = asked.clone();
    let mut r = rig_with(
        draft("base"),
        Box::new(move |plan, ops, batch| {
            log.borrow_mut().push(batch.before.clone());
            Ok(Settled {
                draft: plan.clone(),
                preview: (),
                refused: vec![],
                step: Some(ops),
                marks: Some(vec!["n".into()]),
            })
        }),
        Box::new(|| Ok(())),
        false,
        None,
        None,
        Some(vec!["m".into()]),
    );
    r.s.apply_draft(draft("a"), false);
    r.advance(QUIET_ONE - 1.0);
    assert!(asked.borrow().is_empty());
    r.advance(1.0);
    assert_eq!(*asked.borrow(), vec![Some(vec!["m".to_string()])]);
    r.s.apply_draft(draft("b"), false);
    r.advance(QUIET_ONE);
    assert_eq!(
        *asked.borrow(),
        vec![Some(vec!["m".to_string()]), Some(vec!["n".to_string()])]
    );
}

#[test]
fn an_edit_the_settle_refuses_is_undone_and_the_plan_before_it_settled_the_next_settle_has_the_batch_and_the_marks()
 {
    let base = draft("base");
    let (a, b, d) = (draft("a"), draft("b"), draft("d"));
    let asked: Asked = Rc::default();
    let log = asked.clone();
    let a2 = a.clone();
    let mut r = rig_with(
        base.clone(),
        Box::new(move |plan, ops, batch| {
            log.borrow_mut()
                .push((batch.steps.clone(), batch.before.clone()));
            // (The second edit of the first batch goes over a limit.)
            Ok(if log.borrow().len() == 1 {
                Settled {
                    draft: a2.clone(),
                    preview: (),
                    refused: vec![EditRefusal {
                        op: 1,
                        why: "too steep".into(),
                        at: vec![],
                        width: None,
                    }],
                    step: Some(1),
                    marks: Some(vec!["m".into()]),
                }
            } else {
                Settled {
                    draft: plan.clone(),
                    preview: (),
                    refused: vec![],
                    step: Some(ops),
                    marks: Some(vec!["m".into(), "n".into()]),
                }
            })
        }),
        Box::new(|| Ok(())),
        false,
        None,
        None,
        None,
    );
    r.s.apply_draft(a.clone(), false);
    r.s.apply_draft(b.clone(), false);
    r.advance(QUIET);
    let first = asked.borrow()[0].clone();
    assert_eq!(first.0.len(), 3);
    assert!(
        Arc::ptr_eq(&first.0[0], &base)
            && Arc::ptr_eq(&first.0[1], &a)
            && Arc::ptr_eq(&first.0[2], &b)
    );
    assert_eq!(first.1, None);
    assert_eq!(*r.told.borrow(), vec!["too steep"]);
    assert!(Arc::ptr_eq(&r.s.plan, &a));
    assert!(Arc::ptr_eq(&r.s.settled_from, &a));
    assert!(!r.s.pending());
    assert!(!r.s.can_redo());
    assert_eq!(r.s.edits(), 1);
    r.s.apply_draft(d.clone(), false);
    r.advance(QUIET);
    let second = asked.borrow()[1].clone();
    assert!(Arc::ptr_eq(&second.0[0], &a) && Arc::ptr_eq(&second.0[1], &d) && second.0.len() == 2);
    assert_eq!(second.1, Some(vec!["m".to_string()]));
    assert!(r.s.undo());
    assert!(Arc::ptr_eq(&r.s.plan, &a));
}

#[test]
fn a_refusal_is_given_back_and_changes_nothing() {
    let mut r = rig(draft("base"));
    let before = r.s.plan.clone();
    assert_eq!(
        r.s.apply(Err("The town keeps its last home.".into()), false)
            .as_deref(),
        Some("The town keeps its last home.")
    );
    assert!(Arc::ptr_eq(&r.s.plan, &before));
    assert_eq!(r.s.edits(), 0);
    // (An edit that changes nothing is not one: the same draft made again.)
    assert_eq!(r.s.apply(edit(&before), false), None);
    assert_eq!(r.s.edits(), 0);
}

#[test]
fn edits_during_a_settle_are_settled_after_it_the_latest_plan_once() {
    let mut r = rig_with(
        draft("base"),
        Box::new(plain),
        Box::new(|| Ok(())),
        true,
        None,
        None,
        None,
    );
    r.s.apply_draft(draft("a"), false);
    r.advance(QUIET);
    assert_eq!(r.settle_names(), vec!["a"]);
    assert!(r.s.settling);
    r.s.apply_draft(draft("b"), false);
    r.s.apply_draft(draft("c"), false);
    r.advance(QUIET);
    // (Still the first: one settle at a time.)
    assert_eq!(r.settle_names(), vec!["a"]);
    r.release();
    assert_eq!(r.settle_names(), vec!["a", "c"]);
    r.release();
    assert_eq!(r.s.settled.name, "c");
    assert!(!r.s.pending());
    assert!(!r.s.settling);
}

#[test]
fn flush_settles_now_without_waiting_for_the_pause() {
    let mut r = rig(draft("base"));
    r.s.apply_draft(draft("a"), false);
    r.s.flush();
    r.pump();
    assert_eq!(r.settle_names(), vec!["a"]);
    assert!(!r.s.pending());
}

#[test]
fn undo_redo_and_reset_give_the_drafts_back_as_they_were_and_settle_them_like_any_edit() {
    let base = draft("base");
    let mut r = rig(base.clone());
    let (a, b) = (draft("a"), draft("b"));
    r.s.apply_draft(a.clone(), false);
    r.s.apply_draft(b.clone(), false);
    assert_eq!(r.s.edits(), 2);
    assert!(r.s.undo());
    assert!(Arc::ptr_eq(&r.s.plan, &a));
    assert!(r.s.can_redo());
    assert!(r.s.redo());
    assert!(Arc::ptr_eq(&r.s.plan, &b));
    r.s.reset();
    assert!(Arc::ptr_eq(&r.s.plan, &base));
    assert_eq!(r.s.edits(), 0);
    assert!(!r.s.can_undo());
    // Back where the town on screen is: nothing to settle.
    r.advance(QUIET);
    assert!(r.settles.borrow().is_empty());
    assert!(!r.s.undo());
}

#[test]
fn the_problems_list_is_checked_shortly_after_an_edit_the_laid_towns_own_problems_blocking_nothing()
{
    let mut r = rig_with(
        draft("base"),
        Box::new(plain),
        Box::new(|| Ok(())),
        false,
        Some(Box::new(|plan| TownIssues {
            blocking: if plan.name == "bad" {
                vec![Issue::said("Bad")]
            } else {
                vec![]
            },
            warnings: vec![],
        })),
        None,
        None,
    );
    assert!(r.s.issues.blocking.is_empty());
    r.s.apply_draft(draft("bad"), false);
    assert!(r.s.issues.blocking.is_empty());
    r.advance(CHECK_AFTER);
    assert_eq!(
        r.s.issues
            .blocking
            .iter()
            .map(|i| i.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Bad"]
    );
}

#[test]
fn a_session_over_edits_made_before_back_from_step_3_settles_the_plan_if_the_town_on_screen_is_behind_it()
 {
    let mut first = rig(draft("base"));
    let a = draft("a");
    first.s.apply_draft(a.clone(), false);
    let (settled, history, from, _) = first.s.into_parts();
    let mut again = rig_with(
        settled,
        Box::new(plain),
        Box::new(|| Ok(())),
        false,
        None,
        Some((history, from)),
        None,
    );
    assert!(Arc::ptr_eq(&again.s.plan, &a));
    assert_eq!(again.s.edits(), 1);
    again.advance(QUIET);
    assert_eq!(again.settles.borrow().len(), 1);
    assert!(Arc::ptr_eq(&again.settles.borrow()[0], &a));
}

fn street(x: f64) -> RoadPlan {
    RoadPlan {
        points: vec![[x, 0.0], [x, 50.0]],
        width: 7.0,
        ends: [RoadEnd::Join, RoadEnd::Dead],
        name: None,
        lots: None,
        island: None,
        kind: Some(RoadKind::Street),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

#[test]
fn a_settle_that_fails_takes_every_edit_since_the_town_on_screen_back_so_no_ghost_of_them_stays_tried_again_only_after_the_next_edit()
 {
    let base = draft("base");
    // (Each edit a street more, so the plan has ghosts over the town on screen.)
    let a = Arc::new(NeighbourhoodDraft {
        roads: vec![street(10.0)],
        ..(*draft("a")).clone()
    });
    let b = Arc::new(NeighbourhoodDraft {
        roads: vec![street(10.0), street(40.0)],
        ..(*draft("b")).clone()
    });
    let fail = Rc::new(Cell::new(true));
    let f = fail.clone();
    let mut r = rig_with(
        base.clone(),
        Box::new(move |plan, o, bt| {
            if f.get() {
                Err(Failed::Broke("the worker fell over".into()))
            } else {
                plain(plan, o, bt)
            }
        }),
        Box::new(|| Ok(())),
        false,
        None,
        None,
        None,
    );
    let t0 = tt();
    r.s.apply_draft(a.clone(), false);
    r.s.apply_draft(b.clone(), false);
    assert!(edit_ghosts(&r.s.settled, &r.s.plan, &t0).is_some());
    let before = r.changed.get();
    r.advance(QUIET);
    assert_eq!(r.settle_names(), vec!["b"]);
    assert_eq!(*r.told.borrow(), vec![SETTLE_FAILED]);
    assert!(Arc::ptr_eq(&r.s.plan, &base));
    assert!(Arc::ptr_eq(&r.s.settled_from, &base));
    assert!(!r.s.pending());
    assert_eq!(r.s.edits(), 0);
    assert!(!r.s.can_redo());
    assert!(r.changed.get() > before);
    // (The town on screen and the plan are one again: no ghosts.)
    assert!(edit_ghosts(&r.s.settled, &r.s.plan, &t0).is_none());
    assert_eq!(
        r.s.refusal_line().as_deref(),
        Some("The town could not be built again with your changes, so they were taken back.")
    );
    assert!(r.s.refusal_ghosts().is_none());
    r.advance(QUIET * 3.0);
    assert_eq!(r.settle_names(), vec!["b"]);
    // The next edit settles again, and clears the line.
    fail.set(false);
    r.s.apply_draft(a.clone(), false);
    assert!(r.s.refusal_line().is_none());
    r.advance(QUIET);
    assert!(Arc::ptr_eq(&r.s.settled_from, &a));
    assert!(!r.s.pending());
}

#[test]
fn a_town_settled_well_but_not_put_on_screen_is_still_the_one_settled() {
    let (base, a, settled_a) = (draft("base"), draft("a"), draft("settled a"));
    let sa = settled_a.clone();
    let mut r = rig_with(
        base,
        Box::new(move |_, _, _| {
            Ok(Settled {
                draft: sa.clone(),
                preview: (),
                refused: vec![],
                step: None,
                marks: Some(vec!["m".into()]),
            })
        }),
        Box::new(|| Err(Failed::Broke("the renderer fell over".into()))),
        false,
        None,
        None,
        None,
    );
    r.s.apply_draft(a.clone(), false);
    r.advance(QUIET);
    assert!(Arc::ptr_eq(&r.s.settled, &settled_a));
    assert!(Arc::ptr_eq(&r.s.settled_from, &a));
    assert!(!r.s.pending());
    assert!(Arc::ptr_eq(&r.s.plan, &a));
}

#[test]
fn what_a_settle_refused_red_over_the_town_for_a_few_seconds_a_line_and_a_problems_entry_until_the_next_edit()
 {
    let (base, a, b) = (draft("base"), draft("a"), draft("b"));
    let road: Vec<[f64; 2]> = vec![[10.0, 10.0], [30.0, 10.0], [50.0, 10.0]];
    let (a2, road2) = (a.clone(), road.clone());
    let mut r = rig_with(
        base,
        Box::new(move |_, _, _| {
            Ok(Settled {
                draft: a2.clone(),
                preview: (),
                refused: vec![
                    EditRefusal { op: 1, why: "Mill Lane would climb 21 %, more than a street may (8 %)".into(), at: road2.clone(), width: Some(7.0) },
                    EditRefusal {
                        op: 2,
                        why: "the ground under 3 Mill Lane would have to be dug out or built up 5.0 m (4.0 m at most)".into(),
                        at: vec![[0.0, 0.0], [10.0, 20.0]],
                        width: None,
                    },
                ],
                step: Some(1),
                marks: None,
            })
        }),
        Box::new(|| Ok(())),
        false,
        None,
        None,
        None,
    );
    r.s.apply_draft(a.clone(), false);
    r.s.apply_draft(b.clone(), false);
    r.advance(QUIET);
    assert!(Arc::ptr_eq(&r.s.plan, &a));
    assert_eq!(
        r.s.refusal_line().as_deref(),
        Some(
            "Mill Lane would climb 21 %, more than a street may (8 %). The change was taken back."
        )
    );
    assert_eq!(
        r.s.refusal_ghosts(),
        Some(TownGhosts {
            roads: vec![GhostRoad {
                points: road.clone(),
                width: 7.0,
                tone: GhostRoadTone::Bad
            }],
            lots: vec![GhostLot {
                x: 0.0,
                z: 0.0,
                w: 10.0,
                d: 20.0,
                tone: GhostLotTone::Bad
            }],
            boxes: vec![],
        })
    );
    assert_eq!(
        r.s.refusal_issues(),
        vec![
            Issue { text: "Mill Lane would climb 21 %, more than a street may (8 %). The change was taken back.".into(), lot: None, at: Some((30.0, 10.0)) },
            Issue {
                text: "The ground under 3 Mill Lane would have to be dug out or built up 5.0 m (4.0 m at most). The change was taken back.".into(),
                lot: None,
                at: Some((5.0, 10.0)),
            },
        ]
    );
    // The red goes after a few seconds (the editor told, to draw again); the line and the entry stay.
    let before = r.changed.get();
    r.advance(REFUSED_SHOW);
    assert!(r.changed.get() > before);
    assert!(r.s.refusal_ghosts().is_none());
    assert!(r.s.refusal_line().is_some());
    // The next edit clears them.
    r.s.apply_draft(b.clone(), false);
    assert!(r.s.refusal_line().is_none());
    assert!(r.s.refusal_issues().is_empty());
}

#[test]
fn a_disposed_session_settles_nothing_more() {
    let mut r = rig(draft("base"));
    r.s.apply_draft(draft("a"), false);
    r.s.dispose();
    r.advance(QUIET * 2.0);
    assert!(r.settles.borrow().is_empty());
}
