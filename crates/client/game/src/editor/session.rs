//! Step 2's editing, as state (`ui/townedit/session.ts`): the town's plan draft (what the player's edits make), the
//! town settled from it and on screen, undo and redo (`TownHistory`), and what is wrong with the plan (the Problems
//! list). No screen in it, so the tests can drive it.
//!
//! Editing is two-layer. An edit takes at once: the plan changes, and the screen shows the change as ghosts over the
//! town (`ghosts::edit_ghosts`, the plan against the town on screen). Once edits have paused (`QUIET` ms after one made
//! in a run, as the Lot tool's homes put down click after click; `QUIET_ONE` after one on its own) the plan is settled
//! (the host's job: the town worker's `edit`) and the town built again from it (`show`); edits made meanwhile wait for
//! the next pause. One settle at a time: a pause that comes while one runs is taken once it is done. `flush` settles now.
//!
//! Where the TS awaits, the session asks its host and is told the answer (`settle_done`, `show_done`, `check_done`);
//! its timers are deadlines on the host's clock, run by `tick`. An edit the settle refuses (a road too steep, say) is
//! taken back, with every edit after it; what it was and why stays for the editor to show (`refusals`): the road or lot
//! red for `REFUSED_SHOW` ms (`refusal_ghosts`), a line under the tools (`refusal_line`) and an entry for the Problems
//! list (`refusal_issues`), these two until the next edit. A settle that fails outright takes back every edit since the
//! town on screen was settled, so nothing is left as a ghost over it; a town settled well but not put on screen is
//! still the one settled.

use std::sync::Arc;

use client_base::render_types::{GhostLot, GhostLotTone, GhostRoad, GhostRoadTone, TownGhosts};
use client_worldgen::edit::uses::with_uses;
use client_worldgen::edit::{Edited, Made};
use client_worldgen::edit_history::TownHistory;
use client_worldgen::land_follow::EditRefusal;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::NeighbourhoodDraft;

use super::problems::{Issue, TownIssues};
use super::words::sentence;

/// How long edits pause (ms) after one made in a run (`apply`'s `run`) before the town is settled and built again.
pub const QUIET: f64 = 1200.0;
/// The same after an edit made on its own (a button, a drag let go, an undo): the town is built again soon after.
pub const QUIET_ONE: f64 = 250.0;
/// How long after an edit (ms) the Problems list is checked again (the ghosts first).
pub const CHECK_AFTER: f64 = 40.0;
/// How long (ms) what a settle refused stays red over the town.
pub const REFUSED_SHOW: f64 = 4000.0;
/// Why every edit since the last settle was taken back when the settle failed outright.
pub const SETTLE_FAILED: &str =
    "the town could not be built again with your changes, so they were taken back";

/// An edit the settle took back, as the editor shows it: why, in words (a clause), where (`at`: a road's points with
/// its `width`, else a lot's corners; none if not known), and until when (`now()` ms) it stays red.
#[derive(Clone, Debug, PartialEq)]
pub struct SettleRefusal {
    pub why: String,
    pub at: Vec<Pt>,
    pub width: Option<f64>,
    pub until: f64,
}

/// A plan draft settled: the town the next steps read, its preview (for the renderer), the edits the settle refused,
/// with why (by their place among the edits since the last settle), the plan that was settled (`step`: its index among
/// the batch's `steps`) and what in it is over a slope limit (`marks`: the next settle's `before`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settled<W> {
    pub draft: Arc<NeighbourhoodDraft>,
    pub preview: W,
    pub refused: Vec<EditRefusal>,
    pub step: Option<usize>,
    pub marks: Option<Vec<String>>,
}

/// The batch a settle is of: the plans it went through, the first the plan the town on screen was settled from, the
/// last the one settled; and that settle's `marks`, if known.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub steps: Vec<Arc<NeighbourhoodDraft>>,
    pub before: Option<Vec<String>>,
}

/// Why a settle or a show did not finish.
#[derive(Clone, Debug, PartialEq)]
pub enum Failed {
    /// A newer settle replaced it, or the session let it go: nothing to say.
    Superseded,
    /// It broke (the town worker fell over, the renderer failed).
    Broke(String),
}

/// What a check answers: the issues now, or later (the host calls `check_done`).
pub enum Checked {
    Now(TownIssues),
    Later,
}

/// What the session needs from outside it.
pub trait SessionHooks<W> {
    /// The host's clock (ms).
    fn now(&self) -> f64;
    /// A plan to settle (`ops`: edits since the last, `batch` the plans they went through); the host answers with
    /// `settle_done(run, ..)`.
    fn settle(&mut self, run: u64, plan: &Arc<NeighbourhoodDraft>, ops: usize, batch: &Batch);
    /// The settled town to put on screen (`plan`: what it was settled from); the host answers with `show_done(run, ..)`.
    fn show(&mut self, run: u64, settled: &Settled<W>, plan: &Arc<NeighbourhoodDraft>);
    /// The town on screen kept, with `plan`'s zones, for a plan that changed its zones alone (no settle).
    fn kept(&mut self, _settled: &Arc<NeighbourhoodDraft>, _plan: &Arc<NeighbourhoodDraft>) {}
    /// Something the screens show changed (the plan, the town on screen, the problems, whether a settle runs).
    fn changed(&mut self);
    /// What is wrong with a plan (`problems::town_issues`; `base`: the town as it was laid's). None: the session has
    /// no checks. A big town's checks take seconds: the host may answer later (`Checked::Later`); one runs at a time.
    fn check(
        &mut self,
        _plan: &Arc<NeighbourhoodDraft>,
        _base: Option<&TownIssues>,
    ) -> Option<Checked> {
        None
    }
    /// A settle refused an edit, or failed: why (shown to the player).
    fn report(&mut self, _why: &str) {}
    /// The pauses (ms) after an edit made in a run and after one on its own.
    fn quiet(&self) -> f64 {
        QUIET
    }
    fn quiet_one(&self) -> f64 {
        QUIET_ONE
    }
}

/// One settle's timing (ms): the settle itself, putting the town on screen, and from the last edit before it to the
/// town on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettleTiming {
    pub settle: f64,
    pub show: f64,
    pub from_edit: f64,
}

/// A refusal said: why, and that the change was taken back (the failure says so itself).
fn said(why: &str) -> String {
    if why == SETTLE_FAILED {
        sentence(why)
    } else {
        format!("{} The change was taken back.", sentence(why))
    }
}

/// Whether `b` is `a` but for its zones (`open.uses`): every other part the same, as an edit of the zones alone
/// (`uses::paint_uses`) leaves them. What needs no settle.
pub fn uses_only(a: &Arc<NeighbourhoodDraft>, b: &Arc<NeighbourhoodDraft>) -> bool {
    if Arc::ptr_eq(a, b) {
        return false;
    }
    let (x, y) = (a.as_ref(), b.as_ref());
    if x.name != y.name
        || x.size != y.size
        || x.width != y.width
        || x.depth != y.depth
        || x.slots != y.slots
        || x.roads != y.roads
        || x.greens != y.greens
        || x.households != y.households
        || x.shells != y.shells
        || x.residents_most != y.residents_most
        || x.seed != y.seed
        || x.world != y.world
        || x.diagnostics != y.diagnostics
    {
        return false;
    }
    match (&x.open, &y.open) {
        (None, None) => true,
        (Some(p), Some(q)) => {
            p.areas == q.areas
                && p.zones == q.zones
                && p.water == q.water
                && p.pads == q.pads
                && p.parking == q.parking
                && p.car_parks == q.car_parks
                && p.places == q.places
                && p.centre == q.centre
                && p.high_streets == q.high_streets
                && p.squares == q.squares
                && p.relief == q.relief
                && p.heights == q.heights
                && p.land == q.land
                && p.plan == q.plan
                && p.site == q.site
                && p.gentle == q.gentle
        }
        _ => false,
    }
}

fn same(a: &Arc<NeighbourhoodDraft>, b: &Arc<NeighbourhoodDraft>) -> bool {
    Arc::ptr_eq(a, b)
}

/// A settle under way.
struct Running<W> {
    id: u64,
    plan: Arc<NeighbourhoodDraft>,
    ops: usize,
    steps: Vec<Arc<NeighbourhoodDraft>>,
    since: f64,
    t0: f64,
    t1: f64,
    /// Set once the settle answered, while the town is being put on screen.
    shown: Option<(Settled<W>, Option<Arc<NeighbourhoodDraft>>)>,
}

/// What the check under way is asking.
enum Stage {
    /// The town as it was laid, for `plan`'s check after it.
    Base(Arc<NeighbourhoodDraft>),
    /// `plan` itself.
    Plan(Arc<NeighbourhoodDraft>),
}

pub struct EditSession<W, H: SessionHooks<W>> {
    pub history: TownHistory,
    /// The plan draft as the edits left it.
    pub plan: Arc<NeighbourhoodDraft>,
    /// The settled town on screen, and the plan it was settled from.
    pub settled: Arc<NeighbourhoodDraft>,
    pub settled_from: Arc<NeighbourhoodDraft>,
    /// What is wrong with the plan, and with the town as it was laid (its problems block nothing).
    pub issues: TownIssues,
    base_issues: Option<TownIssues>,
    /// A settle under way.
    pub settling: bool,
    pub timings: Vec<SettleTiming>,
    hooks: H,
    timer: Option<f64>,
    /// The Problems list's next check, waiting for its moment; the checks under way.
    check_timer: Option<f64>,
    checking: Option<Stage>,
    /// The plan `issues` are of.
    checked_for: Option<Arc<NeighbourhoodDraft>>,
    running: Option<Running<W>>,
    next_run: u64,
    again: bool,
    flushing: usize,
    last_edit: f64,
    /// Edits since the town on screen was settled, and the plans they made, in turn.
    ops: usize,
    taken: Vec<Arc<NeighbourhoodDraft>>,
    /// What is over a slope limit in the town on screen (its settle's `marks`), once known.
    marks: Option<Vec<String>>,
    disposed: bool,
    /// What the last settle took back (see the top of this file); none once an edit is made.
    pub refusals: Vec<SettleRefusal>,
    refusal_timer: Option<f64>,
    has_check: bool,
}

impl<W, H: SessionHooks<W>> EditSession<W, H> {
    /// `settled`: the town on screen (as laid, or settled before); `history`: the edits made before (kept while the
    /// player goes back and forth through the steps), else none; `from`: the plan `settled` came from (else `settled`
    /// itself). A plan past it is settled after the first pause. `marks`: what in `settled` is over a slope limit
    /// (`Settled::marks`), if known: the first settle need not find it.
    pub fn new(
        settled: Arc<NeighbourhoodDraft>,
        hooks: H,
        history: Option<TownHistory>,
        from: Option<Arc<NeighbourhoodDraft>>,
        marks: Option<Vec<String>>,
    ) -> Self {
        let history = history
            .unwrap_or_else(|| TownHistory::new(from.clone().unwrap_or_else(|| settled.clone())));
        let now = hooks.now();
        let mut s = EditSession {
            plan: history.draft(),
            history,
            settled_from: from.unwrap_or_else(|| settled.clone()),
            settled,
            issues: TownIssues::default(),
            base_issues: None,
            settling: false,
            timings: Vec::new(),
            hooks,
            timer: None,
            check_timer: None,
            checking: None,
            checked_for: None,
            running: None,
            next_run: 0,
            again: false,
            flushing: 0,
            last_edit: now,
            ops: 0,
            taken: Vec::new(),
            marks,
            disposed: false,
            refusals: Vec::new(),
            refusal_timer: None,
            has_check: false,
        };
        // (Whether the hooks have checks: asked of a plan nobody uses.)
        s.has_check = s.hooks.check(&s.plan.clone(), None).is_some();
        s.checked_for = None;
        s.checking = None;
        s.recheck(true);
        if s.pending() {
            let ms = s.hooks.quiet_one();
            s.schedule(ms);
        }
        s
    }

    /// The town on screen, the edits made, the plan it was settled from and what in it is over a slope limit: what a
    /// session over the same town (back from step 3) is made from.
    pub fn into_parts(
        self,
    ) -> (
        Arc<NeighbourhoodDraft>,
        TownHistory,
        Arc<NeighbourhoodDraft>,
        Option<Vec<String>>,
    ) {
        (self.settled, self.history, self.settled_from, self.marks)
    }

    /// The host's hooks.
    pub fn hooks(&mut self) -> &mut H {
        &mut self.hooks
    }

    /// The Problems list is of the plan as it stands.
    pub fn checked(&self) -> bool {
        !self.has_check
            || self
                .checked_for
                .as_ref()
                .is_some_and(|c| same(c, &self.plan))
    }

    /// The plan has edits the town on screen hasn't yet.
    pub fn pending(&self) -> bool {
        !same(&self.plan, &self.settled_from)
    }

    pub fn edits(&self) -> usize {
        self.history.edits()
    }
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// The town is on screen as the plan has it and nothing is under way.
    pub fn is_settled(&self) -> bool {
        !self.pending() && self.running.is_none()
    }

    /// An edit made (`edit::*`): taken on (None), or why it was refused. An edit that changes nothing is not one. `run`:
    /// one of a run of edits (more are likely to follow it soon): the town is built again once they pause for longer.
    pub fn apply(&mut self, edited: Edited, run: bool) -> Option<String> {
        match edited {
            Err(why) => Some(why),
            Ok(Made { draft, .. }) => {
                if *self.plan == draft {
                    return None;
                }
                self.apply_draft(Arc::new(draft), run);
                None
            }
        }
    }

    /// An edit's draft taken on (not the plan already).
    pub fn apply_draft(&mut self, draft: Arc<NeighbourhoodDraft>, run: bool) {
        if same(&draft, &self.plan) {
            return;
        }
        self.history.push(draft.clone());
        self.take(draft, run);
    }

    /// The last edit undone; false if there was none.
    pub fn undo(&mut self) -> bool {
        match self.history.undo() {
            Some(d) => {
                self.take(d, false);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.history.redo() {
            Some(d) => {
                self.take(d, false);
                true
            }
            None => false,
        }
    }

    /// Back to the town as it was laid, every edit dropped.
    pub fn reset(&mut self) {
        let base = self.history.reset();
        if !same(&base, &self.plan) {
            self.take(base, false);
        } else {
            self.hooks.changed();
        }
    }

    /// The town settled from the plan as it stands, now (the timer not waited for): a settle starts at once, and, if
    /// the plan moves on meanwhile, another after it (up to four, as the TS's loop).
    pub fn flush(&mut self) {
        self.clear_timer();
        self.flushing = 4;
        if self.running.is_none() {
            self.run();
        }
    }

    /// The Problems list checked, as the plan stands now (the way on to step 3 waits for the town settled and this).
    pub fn ready(&mut self) {
        self.flush();
        self.check_timer = None;
        if !self.checked() {
            self.run_checks();
        }
    }

    /// The session let go: no settle starts after this, and one under way is dropped.
    pub fn dispose(&mut self) {
        self.disposed = true;
        self.clear_timer();
        self.check_timer = None;
        self.refusal_timer = None;
        if self.running.take().is_some() {
            self.settling = false;
        }
    }

    /// The line under the tools about what the last settle took back (the first, if several), as a sentence; None:
    /// nothing, or an edit made since.
    pub fn refusal_line(&self) -> Option<String> {
        self.refusals.first().map(|r| said(&r.why))
    }

    /// What the last settle took back, red over the town for `REFUSED_SHOW` ms after: a road as a `bad` road, a lot as
    /// a `bad` box. None: nothing.
    pub fn refusal_ghosts(&self) -> Option<TownGhosts> {
        let now = self.hooks.now();
        let mut out = TownGhosts {
            roads: Vec::new(),
            lots: Vec::new(),
            boxes: Vec::new(),
        };
        for r in &self.refusals {
            if now >= r.until || r.at.is_empty() {
                continue;
            }
            if let Some(width) = r.width.filter(|w| *w != 0.0) {
                out.roads.push(GhostRoad {
                    points: r.at.clone(),
                    width,
                    tone: GhostRoadTone::Bad,
                });
            } else {
                let xs = r.at.iter().map(|p| p[0]);
                let zs = r.at.iter().map(|p| p[1]);
                let x = xs.clone().fold(f64::INFINITY, f64::min);
                let z = zs.clone().fold(f64::INFINITY, f64::min);
                out.lots.push(GhostLot {
                    x,
                    z,
                    w: xs.fold(f64::NEG_INFINITY, f64::max) - x,
                    d: zs.fold(f64::NEG_INFINITY, f64::max) - z,
                    tone: GhostLotTone::Bad,
                });
            }
        }
        (!out.roads.is_empty() || !out.lots.is_empty()).then_some(out)
    }

    /// What the last settle took back, as Problems list entries (where each is: its middle); none once an edit is made.
    pub fn refusal_issues(&self) -> Vec<Issue> {
        self.refusals
            .iter()
            .map(|r| {
                let at = r.at.get(r.at.len() / 2).copied();
                let mid = match at {
                    Some(_) if r.at.len() == 2 && r.width.is_none_or(|w| w == 0.0) => Some([
                        (r.at[0][0] + r.at[1][0]) / 2.0,
                        (r.at[0][1] + r.at[1][1]) / 2.0,
                    ]),
                    other => other,
                };
                Issue {
                    text: said(&r.why),
                    lot: None,
                    at: mid.map(|[x, z]| (x, z)),
                }
            })
            .collect()
    }

    /// What a settle took back, kept for the editor to show (see `refusals`); the editor told again once the red is due
    /// to go.
    fn refused(&mut self, list: Vec<(String, Vec<Pt>, Option<f64>)>) {
        let until = self.hooks.now() + REFUSED_SHOW;
        self.refusals = list
            .into_iter()
            .map(|(why, at, width)| SettleRefusal {
                why,
                at,
                width: width.filter(|w| *w != 0.0),
                until,
            })
            .collect();
        self.refusal_timer = Some(self.hooks.now() + REFUSED_SHOW);
    }

    fn take(&mut self, draft: Arc<NeighbourhoodDraft>, run: bool) {
        self.refusals.clear();
        self.plan = draft.clone();
        self.last_edit = self.hooks.now();
        // A plan that differs from the one on screen by its zones alone (a stroke of the zone brush, its undo or
        // redo) needs no settle: the town on screen takes its zones, and nothing is asked of the worker. Not while a
        // settle runs: its town is about to replace the one on screen.
        if self.running.is_none() && uses_only(&self.settled_from, &draft) {
            self.clear_timer();
            self.ops = 0;
            self.taken.clear();
            self.settled = Arc::new(with_uses(&self.settled, &draft));
            self.settled_from = draft.clone();
            let (s, p) = (self.settled.clone(), draft);
            self.hooks.kept(&s, &p);
            self.hooks.changed();
            self.recheck(false);
            return;
        }
        self.ops += 1;
        self.taken.push(draft);
        self.hooks.changed();
        self.recheck(false);
        let ms = if run {
            self.hooks.quiet()
        } else {
            self.hooks.quiet_one()
        };
        self.schedule(ms);
    }

    // ---- timers ---------------------------------------------------------------------------------------

    /// When the next timer is due (the host's clock), if any.
    pub fn next_due(&self) -> Option<f64> {
        [self.timer, self.check_timer, self.refusal_timer]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }

    /// Runs the timers that are due (in order of their deadlines).
    pub fn tick(&mut self) {
        loop {
            let now = self.hooks.now();
            let due = [
                (0, self.timer),
                (1, self.check_timer),
                (2, self.refusal_timer),
            ]
            .into_iter()
            .filter_map(|(k, t)| t.filter(|t| *t <= now).map(|t| (k, t)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((k, _)) = due else { break };
            match k {
                0 => {
                    self.timer = None;
                    if self.running.is_some() {
                        self.again = true;
                    } else {
                        self.run();
                    }
                }
                1 => {
                    self.check_timer = None;
                    self.run_checks();
                }
                _ => {
                    self.refusal_timer = None;
                    if !self.disposed {
                        self.hooks.changed();
                    }
                }
            }
        }
    }

    fn clear_timer(&mut self) {
        self.timer = None;
    }

    fn schedule(&mut self, ms: f64) {
        self.clear_timer();
        if self.disposed {
            return;
        }
        self.timer = Some(self.hooks.now() + ms);
    }

    // ---- the Problems list ----------------------------------------------------------------------------

    /// The Problems list checked again: now (`now`), else shortly (so the edit's ghosts show first). A check under way
    /// takes the new plan up when it is done.
    fn recheck(&mut self, now: bool) {
        if !self.has_check || self.checking.is_some() {
            return;
        }
        self.check_timer = None;
        if now {
            self.run_checks();
        } else {
            self.check_timer = Some(self.hooks.now() + CHECK_AFTER);
        }
    }

    /// The plan checked, again while it moved on meanwhile (the town as it was laid first, once: its problems block
    /// nothing).
    fn run_checks(&mut self) {
        if !self.has_check || self.checking.is_some() {
            return;
        }
        loop {
            if self.disposed
                || self
                    .checked_for
                    .as_ref()
                    .is_some_and(|c| same(c, &self.plan))
            {
                return;
            }
            let plan = self.plan.clone();
            if self.base_issues.is_none() {
                let base = self.history.base.clone();
                match self.hooks.check(&base, None) {
                    Some(Checked::Now(i)) => self.base_issues = Some(i),
                    Some(Checked::Later) => {
                        self.checking = Some(Stage::Base(plan));
                        return;
                    }
                    None => return,
                }
            }
            let issues = if same(&plan, &self.history.base) {
                self.base_issues.clone().unwrap_or_default()
            } else {
                let base = self.base_issues.clone();
                match self.hooks.check(&plan, base.as_ref()) {
                    Some(Checked::Now(i)) => i,
                    Some(Checked::Later) => {
                        self.checking = Some(Stage::Plan(plan));
                        return;
                    }
                    None => return,
                }
            };
            self.set_checked(plan, issues);
        }
    }

    /// A plan's issues in: shown even if the plan moved on meanwhile (the last known, until the next is).
    fn set_checked(&mut self, plan: Arc<NeighbourhoodDraft>, issues: TownIssues) {
        self.issues = issues;
        self.checked_for = Some(plan);
        self.hooks.changed();
    }

    /// The host's answer to a `Checked::Later` check.
    pub fn check_done(&mut self, issues: Result<TownIssues, String>) {
        let Some(stage) = self.checking.take() else {
            return;
        };
        if self.disposed {
            return;
        }
        match (stage, issues) {
            (Stage::Base(_), Ok(i)) => {
                self.base_issues = Some(i);
                self.run_checks();
            }
            (Stage::Plan(plan), Ok(i)) => {
                self.set_checked(plan, i);
                self.run_checks();
            }
            // (A check that fails: the plan counts as checked, so nothing is asked again until the next edit.)
            (Stage::Base(plan) | Stage::Plan(plan), Err(_)) => {
                self.checked_for = Some(plan);
            }
        }
    }

    // ---- the settle -----------------------------------------------------------------------------------

    /// The plan settled and put on screen (one at a time: see `flush` and `schedule`).
    fn run(&mut self) {
        if self.running.is_some() || !self.pending() || self.disposed {
            return;
        }
        let plan = self.plan.clone();
        let ops = self.ops;
        let steps: Vec<Arc<NeighbourhoodDraft>> = std::iter::once(self.settled_from.clone())
            .chain(self.taken.iter().cloned())
            .collect();
        let id = self.next_run;
        self.next_run += 1;
        let t0 = self.hooks.now();
        self.running = Some(Running {
            id,
            plan: plan.clone(),
            ops,
            steps: steps.clone(),
            since: self.last_edit,
            t0,
            t1: t0,
            shown: None,
        });
        self.settling = true;
        self.hooks.changed();
        let batch = Batch {
            steps,
            before: self.marks.clone(),
        };
        self.hooks.settle(id, &plan, ops, &batch);
    }

    /// The host's answer to `SessionHooks::settle`.
    pub fn settle_done(&mut self, run: u64, result: Result<Settled<W>, Failed>) {
        let Some(r) = self.running.as_mut().filter(|r| r.id == run) else {
            return;
        };
        if self.disposed {
            return;
        }
        r.t1 = self.hooks.now();
        match result {
            Err(Failed::Superseded) => self.finish(),
            Err(Failed::Broke(_)) => {
                // (Every edit since the town on screen was settled taken back, those made meanwhile too: the plan is
                // the town on screen's again, so no ghost of them stays over it, and nothing is tried again until the
                // next edit.)
                self.hooks.report(SETTLE_FAILED);
                self.again = false;
                let back = self.settled_from.clone();
                self.history.revert(back.clone());
                self.plan = back;
                self.ops = 0;
                self.taken.clear();
                self.refused(vec![(SETTLE_FAILED.into(), Vec::new(), None)]);
                self.hooks.changed();
                self.recheck(true);
                self.finish();
            }
            Ok(s) => {
                // (An edit refused: the plan it was made on is the one settled; it and every edit after it go, those
                // made meanwhile too.)
                let back = if s.refused.is_empty() {
                    None
                } else {
                    r.steps.get(s.step.unwrap_or(0)).cloned()
                };
                let plan = r.plan.clone();
                if let Some(back) = &back {
                    self.history.revert(back.clone());
                    self.plan = back.clone();
                    self.again = false;
                    let list = s
                        .refused
                        .iter()
                        .map(|e| (e.why.clone(), e.at.clone(), e.width))
                        .collect();
                    self.refused(list);
                    self.hooks.changed();
                    self.recheck(true);
                }
                let shown_plan = back.clone().unwrap_or(plan);
                self.hooks.show(run, &s, &shown_plan);
                if let Some(r) = self.running.as_mut() {
                    r.shown = Some((s, back));
                }
            }
        }
    }

    /// The host's answer to `SessionHooks::show`: the town is on screen, or it failed to be (the town is still the one
    /// settled).
    pub fn show_done(&mut self, run: u64, result: Result<(), Failed>) {
        if self.disposed || self.running.as_ref().is_none_or(|r| r.id != run) {
            return;
        }
        if let Err(Failed::Superseded) = result {
            return self.finish();
        }
        let r = self.running.as_mut().expect("the settle under way");
        let Some((s, back)) = r.shown.take() else {
            return;
        };
        let (plan, ops, since, t0, t1) = (r.plan.clone(), r.ops, r.since, r.t0, r.t1);
        // (Settled well but not shown: still the town settled, so its ghosts don't stay over it for good.)
        self.settled = s.draft.clone();
        self.marks = s.marks.clone();
        if let Some(back) = back {
            self.settled_from = back;
            self.ops = 0;
            self.taken.clear();
        } else {
            self.settled_from = plan;
            self.ops -= ops;
            self.taken.drain(..ops.min(self.taken.len()));
        }
        let t2 = self.hooks.now();
        self.timings.push(SettleTiming {
            settle: t1 - t0,
            show: t2 - t1,
            from_edit: t2 - since,
        });
        for e in &s.refused {
            self.hooks.report(&e.why);
        }
        self.finish();
    }

    /// The settle under way is over: another if the plan moved on and one was waiting.
    fn finish(&mut self) {
        self.running = None;
        self.settling = false;
        if self.disposed {
            return;
        }
        self.hooks.changed();
        if self.flushing > 0 {
            self.flushing -= 1;
            if self.pending() {
                self.run();
                return;
            }
            self.flushing = 0;
        }
        if self.again && self.pending() {
            self.again = false;
            self.run();
        }
    }
}
