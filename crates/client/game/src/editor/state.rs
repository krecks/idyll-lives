//! The town editor as the screens see it, in step 2 (Streets & zones: the layout) and step 3 (Build: the built town)
//! (`ui/townedit/editor.svelte.ts`): the edit session (`session.rs`: the plan draft, the settled town, undo, the Problems
//! list) with what the tools and cards share besides: the tool in hand, what is picked and what is under the pointer (kept
//! by what they are, `pick.rs`), the tools' own ghosts, step 2's zones and a line of hint, all drawn over the town through
//! the host (`menuScene` in the TS).
//!
//! The state never waits: what the TS awaits (the town worker's settle, putting the settled town on screen, the Problems
//! list's checks) it asks of the `EditorHost` and is told the answer (`settled`, `shown`, `checked`). The host's own calls
//! (`ground`, `ghosts`...) are made as the TS made `menuScene`'s.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use client_base::content_index::Content;
use client_base::render_types::{
    GhostBox, GhostBoxTone, GhostLotTone, GhostRoadTone, LandCursor, TownGhosts,
};
use client_worldgen::edit::Edited;
use client_worldgen::edit::lots::{lot_key, slot_of};
use client_worldgen::edit_history::TownHistory;
use client_worldgen::open_draft::UseLayer;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::{NeighbourhoodDraft, Templates};

use super::ghosts::{PartialGhosts, edit_ghosts, join_ghosts, lot_box, lot_ghost, road_ghost};
use super::layout_api::{hatched, shown_uses};
use super::lot_tool::LotTool;
use super::pick::{PickWhat, Picked, find, key_of, pick};
use super::problems::{Issue, TownIssues};
use super::remove_tool::RemoveTool;
use super::select_tool::SelectTool;
use super::session::{Batch, Checked, EditSession, Failed, SessionHooks, SettleTiming, Settled};
use super::street_tool::StreetTool;
use super::tools::{Choices, EditStep, StageTool, ToolId, ToolInfo, TownEditor, tools_for};
use super::village_tool::VillageTool;
use super::words::sentence;
use super::zone_tool::ZoneTool;

/// How long a refusal's note stays under the tools (ms).
const NOTE_FOR: f64 = 6000.0;

/// What the editor asks of the screen it is on (`menuScene`, the town worker, the app).
pub trait EditorHost<W> {
    /// The point on the ground under a screen point (CSS pixels), if the town is there (`menuScene.landAt`).
    fn land_at(&self, x: f64, y: f64) -> Option<Pt>;
    /// How many m a CSS px is on the land at a screen point (`menuScene.scale`).
    fn scale(&self, x: f64, y: f64) -> f64;
    /// The ghosts over the town, drawn again (None: none); the land brush's ring; step 2's zones and where they are hatched.
    fn ghosts(&mut self, g: Option<TownGhosts>);
    fn brush(&mut self, cursor: Option<LandCursor>);
    fn set_uses(&mut self, layer: Option<UseLayer>, hatched: Option<Vec<u8>>);
    /// A plan to settle (the town worker's `edit` job): answered with `settled(run, ..)`.
    fn settle(&mut self, run: u64, plan: &Arc<NeighbourhoodDraft>, ops: usize, batch: &Batch);
    /// The settled town to put on screen (`menuScene.prepare`, `show`): answered with `shown(run, ..)`.
    fn show(&mut self, run: u64, settled: &Settled<W>, plan: &Arc<NeighbourhoodDraft>);
    /// A plan's Problems list to work out (the check worker): answered with `checked(..)`.
    fn check(&mut self, plan: &Arc<NeighbourhoodDraft>, base: Option<&TownIssues>);
    /// The town on screen kept with `plan`'s zones (no settle).
    fn kept(&mut self, _settled: &Arc<NeighbourhoodDraft>, _plan: &Arc<NeighbourhoodDraft>) {}
    /// An edit was taken on: the plan before it and after (step 3's streets go into the layout too).
    fn edited(&mut self, _before: &NeighbourhoodDraft, _after: &NeighbourhoodDraft) {}
    /// A line shown for a while.
    fn toast(&mut self, text: &str, ms: f64);
    /// The camera to a lot of the town on screen (its plot), or back to the whole world (None).
    fn glide(&mut self, plot: Option<usize>);
}

/// A town given to the editor: the town on screen, the edits made before (if the town has them), the plan it was settled
/// from and what in it is over a slope limit.
pub type Given = (
    Arc<NeighbourhoodDraft>,
    Option<TownHistory>,
    Option<Arc<NeighbourhoodDraft>>,
    Option<Vec<String>>,
);

/// What the session asked, held until the state hands it to the host.
enum Request<W> {
    Settle(u64, Arc<NeighbourhoodDraft>, usize, Batch),
    Show(u64, Settled<W>, Arc<NeighbourhoodDraft>),
    Check(Arc<NeighbourhoodDraft>, Option<TownIssues>),
    Kept(Arc<NeighbourhoodDraft>, Arc<NeighbourhoodDraft>),
}

/// The session's hooks: they only queue what the session asks, for the state to hand on.
struct Queue<W> {
    now: Rc<Cell<f64>>,
    asks: Rc<RefCell<VecDeque<Request<W>>>>,
    changed: Rc<Cell<bool>>,
    told: Rc<RefCell<Vec<String>>>,
}

impl<W: Clone> SessionHooks<W> for Queue<W> {
    fn now(&self) -> f64 {
        self.now.get()
    }
    fn settle(&mut self, run: u64, plan: &Arc<NeighbourhoodDraft>, ops: usize, batch: &Batch) {
        self.asks
            .borrow_mut()
            .push_back(Request::Settle(run, plan.clone(), ops, batch.clone()));
    }
    fn show(&mut self, run: u64, settled: &Settled<W>, plan: &Arc<NeighbourhoodDraft>) {
        self.asks
            .borrow_mut()
            .push_back(Request::Show(run, settled.clone(), plan.clone()));
    }
    fn kept(&mut self, settled: &Arc<NeighbourhoodDraft>, plan: &Arc<NeighbourhoodDraft>) {
        self.asks
            .borrow_mut()
            .push_back(Request::Kept(settled.clone(), plan.clone()));
    }
    fn changed(&mut self) {
        self.changed.set(true);
    }
    fn check(
        &mut self,
        plan: &Arc<NeighbourhoodDraft>,
        base: Option<&TownIssues>,
    ) -> Option<Checked> {
        self.asks
            .borrow_mut()
            .push_back(Request::Check(plan.clone(), base.cloned()));
        Some(Checked::Later)
    }
    fn report(&mut self, why: &str) {
        self.told.borrow_mut().push(why.into());
    }
}

/// No town (the editor has none to edit yet).
fn empty() -> Arc<NeighbourhoodDraft> {
    Arc::new(NeighbourhoodDraft {
        name: String::new(),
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

pub struct TownEditorState<W: Clone + 'static, H: EditorHost<W>> {
    pub host: H,
    step: EditStep,
    tools: Vec<ToolInfo>,
    content: Arc<Content>,
    /// The house templates (the tools can't run before they are loaded).
    templates: Option<Arc<Templates>>,
    session: Option<EditSession<W, Queue<W>>>,
    asks: Rc<RefCell<VecDeque<Request<W>>>>,
    clock: Rc<Cell<f64>>,
    changed_flag: Rc<Cell<bool>>,
    told: Rc<RefCell<Vec<String>>>,
    /// Bumped whenever anything the panel shows changes.
    version: u64,
    tool: Option<ToolId>,
    stages: HashMap<ToolId, Box<dyn StageTool>>,
    picked_key: Option<String>,
    hovered: Option<Picked>,
    hint_text: Option<String>,
    /// The last edit refused, in a sentence, and until when.
    pub note: Option<(String, f64)>,
    tool_ghosts: Option<PartialGhosts>,
    edit_ghosts_of: Option<(
        Arc<NeighbourhoodDraft>,
        Arc<NeighbourhoodDraft>,
        Option<TownGhosts>,
    )>,
    drawn: Option<String>,
    stroke_uses: Option<Arc<NeighbourhoodDraft>>,
    uses_drawn: Option<Option<Arc<NeighbourhoodDraft>>>,
    seeds: u32,
    choices: Choices,
}

impl<W: Clone + 'static, H: EditorHost<W>> TownEditorState<W, H> {
    pub fn new(host: H, content: Arc<Content>, step: EditStep, seed: u32) -> Self {
        TownEditorState {
            host,
            step,
            tools: tools_for(step),
            content,
            templates: None,
            session: None,
            asks: Rc::default(),
            clock: Rc::new(Cell::new(0.0)),
            changed_flag: Rc::default(),
            told: Rc::default(),
            version: 0,
            tool: None,
            stages: HashMap::new(),
            picked_key: None,
            hovered: None,
            hint_text: None,
            note: None,
            tool_ghosts: None,
            edit_ghosts_of: None,
            drawn: None,
            stroke_uses: None,
            uses_drawn: None,
            seeds: seed,
            choices: Choices::default(),
        }
    }

    /// The house templates loaded: the tools can run.
    pub fn templates_loaded(&mut self, t: Arc<Templates>) {
        self.templates = Some(t);
        self.changed();
    }

    /// The edits made, as the session keeps them (none: no town to edit).
    pub fn history(&self) -> Option<&TownHistory> {
        self.session.as_ref().map(|s| &s.history)
    }

    /// When a timer of the session's is next due (the host's clock, ms): frames are wanted till then.
    pub fn next_due(&self) -> Option<f64> {
        self.session.as_ref().and_then(|s| s.next_due())
    }

    /// What the cards set (read).
    pub fn choices_ref(&self) -> &Choices {
        &self.choices
    }

    /// The tools of the step, in its palette's order.
    pub fn tools(&self) -> &[ToolInfo] {
        &self.tools
    }

    /// The editor can take edits: a town to edit and the templates loaded.
    pub fn ready(&self) -> bool {
        self.session.is_some() && self.templates.is_some()
    }

    pub fn can_undo(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.can_undo())
    }
    pub fn can_redo(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.can_redo())
    }
    pub fn edits(&self) -> usize {
        self.session.as_ref().map_or(0, |s| s.edits())
    }
    /// A settle under way, or edits waiting for one.
    pub fn settling(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.settling || s.pending())
    }
    /// What is wrong with the plan (what the last settle took back is listed too, first among the warnings).
    pub fn issues(&self) -> TownIssues {
        let Some(s) = &self.session else {
            return TownIssues::default();
        };
        let refused = s.refusal_issues();
        if refused.is_empty() {
            s.issues.clone()
        } else {
            TownIssues {
                blocking: s.issues.blocking.clone(),
                warnings: refused
                    .into_iter()
                    .chain(s.issues.warnings.clone())
                    .collect(),
            }
        }
    }
    /// The line under the tools about what the last settle took back.
    pub fn refusal_line(&self) -> Option<String> {
        self.session.as_ref().and_then(|s| s.refusal_line())
    }
    /// The Problems list is of the plan as it stands.
    pub fn checked_now(&self) -> bool {
        self.session.as_ref().is_none_or(|s| s.checked())
    }
    /// How long the settles took.
    pub fn timings(&self) -> &[SettleTiming] {
        self.session.as_ref().map_or(&[], |s| &s.timings)
    }
    pub fn hint_line(&self) -> Option<&str> {
        self.hint_text.as_deref()
    }
    /// The plan draft as the edits left it.
    pub fn plan(&self) -> Option<Arc<NeighbourhoodDraft>> {
        self.session.as_ref().map(|s| s.plan.clone())
    }
    /// The town on screen (settled), and the plan it was settled from.
    pub fn shown_town(&self) -> Option<(Arc<NeighbourhoodDraft>, Arc<NeighbourhoodDraft>)> {
        self.session
            .as_ref()
            .map(|s| (s.settled.clone(), s.settled_from.clone()))
    }

    // ---- the town given ---------------------------------------------------------------------------

    /// The town the step shows from now on: a new session over it, with the edits made before if the town has them. None:
    /// none (the editor lets go).
    pub fn attach(&mut self, world: Option<Given>) {
        if let Some(mut s) = self.session.take() {
            s.dispose();
        }
        self.asks.borrow_mut().clear();
        // (A street half drawn on the town let go is of that town.)
        let ids: Vec<ToolId> = self.stages.keys().copied().collect();
        for id in ids {
            self.with_stage(id, |st, ed| st.cancel(ed));
        }
        self.edit_ghosts_of = None;
        self.picked_key = None;
        self.hovered = None;
        self.tool_ghosts = None;
        self.stroke_uses = None;
        self.note = None;
        if let Some((draft, history, plan, marks)) = world {
            let hooks = Queue {
                now: self.clock.clone(),
                asks: self.asks.clone(),
                changed: self.changed_flag.clone(),
                told: self.told.clone(),
            };
            self.session = Some(EditSession::new(draft, hooks, history, plan, marks));
        }
        self.changed();
    }

    /// The editor let go (the step left): its ghosts, zones, brush and lights taken off the town.
    pub fn dispose(&mut self) {
        self.attach(None);
        self.host.ghosts(None);
        self.host.brush(None);
        self.host.set_uses(None, None);
        self.uses_drawn = None;
    }

    // ---- time and the host's answers --------------------------------------------------------------

    /// The host's clock (ms) moved on: the session's timers and the tools' run, what they asked handed to the host.
    pub fn tick(&mut self, now: f64) {
        self.clock.set(now);
        if let Some(s) = self.session.as_mut() {
            s.tick();
        }
        if let Some(id) = self.tool {
            self.with_stage(id, |st, ed| st.tick(ed));
        }
        self.settle_up();
    }

    /// The settle asked for is done (or failed).
    pub fn settled(&mut self, run: u64, result: Result<Settled<W>, Failed>) {
        if let Some(s) = self.session.as_mut() {
            s.settle_done(run, result);
        }
        self.settle_up();
    }

    /// The settled town is on screen (or could not be put there).
    pub fn shown(&mut self, run: u64, result: Result<(), Failed>) {
        if let Some(s) = self.session.as_mut() {
            s.show_done(run, result);
        }
        self.settle_up();
    }

    /// The Problems list asked for is worked out.
    pub fn checked(&mut self, issues: Result<TownIssues, String>) {
        if let Some(s) = self.session.as_mut() {
            s.check_done(issues);
        }
        self.settle_up();
    }

    /// What the session asked, handed to the host; what changed, told; the toasts of what a settle refused.
    fn settle_up(&mut self) {
        loop {
            let Some(req) = self.asks.borrow_mut().pop_front() else {
                break;
            };
            match req {
                Request::Settle(run, plan, ops, batch) => self.host.settle(run, &plan, ops, &batch),
                Request::Show(run, settled, plan) => self.host.show(run, &settled, &plan),
                Request::Check(plan, base) => self.host.check(&plan, base.as_ref()),
                Request::Kept(settled, plan) => self.host.kept(&settled, &plan),
            }
        }
        let told: Vec<String> = self.told.borrow_mut().drain(..).collect();
        for why in told {
            self.host.toast(&sentence(&why), 4000.0);
        }
        if self.changed_flag.replace(false) {
            self.changed();
        }
    }

    /// Something changed: the panel told, the ghosts drawn again.
    fn changed(&mut self) {
        self.version += 1;
        // What was picked may have gone with the edit.
        if let (Some(key), Some(s)) = (&self.picked_key, &self.session)
            && find(&s.plan, key).is_none()
        {
            self.picked_key = None;
        }
        self.redraw();
    }

    // ---- edits ------------------------------------------------------------------------------------

    pub fn undo(&mut self) {
        self.told_of(|s| {
            s.undo();
        });
    }
    pub fn redo(&mut self) {
        self.told_of(|s| {
            s.redo();
        });
    }
    pub fn reset(&mut self) {
        self.told_of(|s| s.reset());
    }
    /// Undo, redo and reset are edits too: told as `apply`'s are (step 3's streets go into the layout, and out again).
    fn told_of(&mut self, go: impl FnOnce(&mut EditSession<W, Queue<W>>)) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let before = s.plan.clone();
        go(s);
        let after = s.plan.clone();
        if !Arc::ptr_eq(&before, &after) {
            self.host.edited(&before, &after);
        }
        self.settle_up();
    }

    /// The town settled and on screen, and its problems checked, as the plan stands (the way on waits for it).
    pub fn ready_up(&mut self) {
        if let Some(s) = self.session.as_mut() {
            s.ready();
        }
        self.settle_up();
    }

    /// Whether the town on screen is the plan's and its problems are checked.
    pub fn is_ready_to_go_on(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.is_settled() && s.checked())
    }

    // ---- the tools --------------------------------------------------------------------------------

    fn make_stage(&mut self, id: ToolId) -> Box<dyn StageTool> {
        match id {
            ToolId::Select => Box::new(SelectTool),
            ToolId::Street => Box::new(StreetTool::new(self)),
            ToolId::Lot => Box::new(LotTool::new(self)),
            ToolId::Village => Box::new(VillageTool::new(self)),
            ToolId::Remove => Box::new(RemoveTool::new()),
            ToolId::Zones => Box::new(ZoneTool::new()),
        }
    }

    /// Runs `f` on the stage of tool `id` (made on first use, kept: the stage keys on it), the editor given as itself.
    fn with_stage<R>(
        &mut self,
        id: ToolId,
        f: impl FnOnce(&mut dyn StageTool, &mut Self) -> R,
    ) -> Option<R> {
        if !self.ready() {
            return None;
        }
        let mut stage = match self.stages.remove(&id) {
            Some(s) => s,
            None => self.make_stage(id),
        };
        let r = f(stage.as_mut(), self);
        self.stages.insert(id, stage);
        Some(r)
    }

    /// The tool in hand's call: the town stage's pointer and keys go through these.
    pub fn stage_down(&mut self, x: f64, y: f64) -> bool {
        self.tool
            .and_then(|id| self.with_stage(id, |s, e| s.down(e, x, y)))
            .unwrap_or(false)
    }
    pub fn stage_move(&mut self, x: f64, y: f64) {
        if let Some(id) = self.tool {
            self.with_stage(id, |s, e| s.move_(e, x, y));
        }
    }
    pub fn stage_up(&mut self) {
        if let Some(id) = self.tool {
            self.with_stage(id, |s, e| s.up(e));
        }
    }
    pub fn stage_hover(&mut self, x: f64, y: f64) {
        if let Some(id) = self.tool {
            self.with_stage(id, |s, e| s.hover(e, x, y));
        }
    }
    pub fn stage_leave(&mut self) {
        if let Some(id) = self.tool {
            self.with_stage(id, |s, e| s.leave(e));
        }
    }
    pub fn stage_cancel(&mut self) {
        if let Some(id) = self.tool {
            self.with_stage(id, |s, e| s.cancel(e));
        }
    }
    /// A key pressed meanwhile (not in a text field): true if the tool took it.
    pub fn stage_key(&mut self, key: &str) -> bool {
        self.tool
            .and_then(|id| self.with_stage(id, |s, e| s.key(e, key)))
            .unwrap_or(false)
    }

    // ---- what is picked and pointed at ------------------------------------------------------------

    /// A lot of the town on screen (a plot of its draft) picked: the same lot of the plan.
    pub fn select_shown(&mut self, plot: Option<usize>) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let slot = plot
            .and_then(|p| s.settled.slots.get(p))
            .and_then(|lot| slot_of(&s.plan, &lot_key(lot.x, lot.z)));
        self.select(slot.map(Picked::Lot));
    }

    /// The plot of the town on screen that lot `slot` of the plan is (None: it isn't built yet).
    pub fn shown_plot(&self, slot: Option<usize>) -> Option<usize> {
        let s = self.session.as_ref()?;
        let lot = s.plan.slots.get(slot?)?;
        slot_of(&s.settled, &lot_key(lot.x, lot.z))
    }

    /// The lot picked and the one pointed at, as plots of the town on screen (for its lights).
    pub fn selected_plot(&self) -> Option<usize> {
        match self.selected() {
            Some(Picked::Lot(s)) => self.shown_plot(Some(s)),
            _ => None,
        }
    }
    pub fn hover_plot(&self) -> Option<usize> {
        match self.hovered {
            Some(Picked::Lot(s)) => self.shown_plot(Some(s)),
            _ => None,
        }
    }

    /// The camera to where a problem is (the lot of the town on screen nearest it).
    pub fn glide(&mut self, issue: &Issue) {
        let (Some(s), Some(t), Some((x, z))) =
            (self.session.as_ref(), self.templates.clone(), issue.at)
        else {
            return;
        };
        let mut best: Option<usize> = None;
        let mut near = f64::INFINITY;
        for lot in &s.settled.slots {
            let b = lot_box(&t, lot);
            let d = (b.x + b.w / 2.0 - x).hypot(b.z + b.d / 2.0 - z);
            if d < near {
                (best, near) = (Some(lot.index as usize), d);
            }
        }
        // (Its lot is a slot of the plan checked: an edit since, a lot removed, numbers the slots again. Till checked, by
        // where it is.)
        if let (Some(lot), true) = (issue.lot, s.checked()) {
            if let Some(shown) = self.shown_plot(Some(lot)) {
                best = Some(shown);
            }
            self.select(Some(Picked::Lot(lot)));
        }
        self.host.glide(best);
    }

    // ---- drawing ----------------------------------------------------------------------------------

    /// What is picked or pointed at that the renderer's lot lights don't show (a road, a village, a lot not built yet), as
    /// ghosts.
    fn lit_ghosts(&self) -> Option<PartialGhosts> {
        let (s, t) = (self.session.as_ref()?, self.templates.as_ref()?);
        let mut out = PartialGhosts::default();
        for p in [self.selected(), self.hovered].into_iter().flatten() {
            match p {
                // (A road picked or pointed at is outlined: the road shows through, never a band over it.)
                Picked::Road(r) => {
                    if let Some(road) = s.plan.roads.get(r) {
                        out.roads.push(road_ghost(road, GhostRoadTone::Pick));
                    }
                }
                Picked::Village(a) => {
                    if let Some(a) = s.plan.open.as_ref().and_then(|o| o.areas.get(a)) {
                        out.boxes.push(GhostBox {
                            x: a.x,
                            z: a.z,
                            w: a.w,
                            d: a.d,
                            tone: GhostBoxTone::New,
                        });
                    }
                }
                Picked::Lot(l) => {
                    if let Some(lot) = s.plan.slots.get(l)
                        && self.shown_plot(Some(l)).is_none()
                    {
                        out.lots
                            .push(lot_ghost(&lot_box(t, lot), GhostLotTone::New));
                    }
                }
                Picked::Town => {}
            }
        }
        (!out.roads.is_empty() || !out.lots.is_empty() || !out.boxes.is_empty()).then_some(out)
    }

    /// Step 2's zones drawn over the town, as a stroke under way or the plan has them, hatched where nothing would be built
    /// (when they changed).
    fn draw_uses(&mut self) {
        let plan = if self.step == EditStep::Layout {
            self.session
                .as_ref()
                .map(|s| self.stroke_uses.clone().unwrap_or_else(|| s.plan.clone()))
        } else {
            None
        };
        let same =
            |a: &Option<Arc<NeighbourhoodDraft>>, b: &Option<Arc<NeighbourhoodDraft>>| match (a, b)
            {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
        if let Some(was) = &self.uses_drawn
            && same(was, &plan)
        {
            return;
        }
        let was = self.uses_drawn.replace(plan.clone()).flatten();
        // (An edit that left the zones and the roads as they were leaves the overlay as it is.)
        if let (Some(p), Some(w)) = (&plan, &was)
            && p.open.as_ref().and_then(|o| o.uses.as_ref())
                == w.open.as_ref().and_then(|o| o.uses.as_ref())
            && p.roads == w.roads
        {
            return;
        }
        // (None on a road: a street drawn across zones leaves the cells under it painted.)
        let layer = plan.as_ref().and_then(|p| shown_uses(p));
        let hatch = layer.as_ref().and(plan.as_ref()).map(|p| hatched(p));
        self.host.set_uses(layer, hatch);
    }

    /// The ghosts drawn again: the edits not yet built, what is picked or pointed at, the tool's own.
    fn redraw(&mut self) {
        self.draw_uses();
        let (Some(s), Some(t)) = (self.session.as_ref(), self.templates.clone()) else {
            if self.drawn.take().is_some() {
                self.host.ghosts(None);
            }
            return;
        };
        let (settled, plan) = (s.settled.clone(), s.plan.clone());
        if self
            .edit_ghosts_of
            .as_ref()
            .is_none_or(|(a, b, _)| !Arc::ptr_eq(a, &settled) || !Arc::ptr_eq(b, &plan))
        {
            let g = edit_ghosts(&settled, &plan, &t);
            self.edit_ghosts_of = Some((settled, plan, g));
        }
        let edits = self.edit_ghosts_of.as_ref().and_then(|e| e.2.clone());
        // (What the last settle took back shows red for a while, under what is picked and the tool's own.)
        let lit = join_ghosts(s.refusal_ghosts().as_ref(), self.lit_ghosts().as_ref());
        let out = join_ghosts(
            join_ghosts(
                edits.as_ref(),
                lit.as_ref()
                    .map(|l| PartialGhosts::from(l.clone()))
                    .as_ref(),
            )
            .as_ref(),
            self.tool_ghosts.as_ref(),
        );
        // (Drawn again only when they changed: a new ghost makes the renderer draw a whole frame, and the pointer moves many
        // times over while a lot's ghost stays snapped where it is.)
        let key = format!("{out:?}");
        if self.drawn.as_deref() == Some(key.as_str()) {
            return;
        }
        self.drawn = Some(key);
        self.host.ghosts(out);
    }
}

impl<W: Clone + 'static, H: EditorHost<W>> TownEditor for TownEditorState<W, H> {
    fn step(&self) -> EditStep {
        self.step
    }
    fn draft(&self) -> Arc<NeighbourhoodDraft> {
        self.session.as_ref().map_or_else(empty, |s| s.plan.clone())
    }
    fn t(&self) -> Arc<Templates> {
        self.templates
            .clone()
            .expect("The house templates are not loaded yet.")
    }
    fn content(&self) -> Arc<Content> {
        self.content.clone()
    }
    fn version(&self) -> u64 {
        self.version
    }
    fn apply(&mut self, edited: Edited, run: bool) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        let before = s.plan.clone();
        if let Some(why) = s.apply(edited, run) {
            self.refuse(&why);
            return false;
        }
        self.note = None;
        let after = self.session.as_ref().expect("a session").plan.clone();
        if !Arc::ptr_eq(&before, &after) {
            self.host.edited(&before, &after);
        }
        self.settle_up();
        true
    }
    fn refuse(&mut self, why: &str) {
        let note = sentence(why);
        self.host.toast(&note, 4000.0);
        self.note = Some((note, self.clock.get() + NOTE_FOR));
    }
    fn seed(&mut self) -> f64 {
        let s = self.seeds;
        self.seeds = (s ^ (s >> 15))
            .wrapping_mul(0x2c1b_3c6d)
            .wrapping_add(0x9e37_79b9);
        f64::from(self.seeds)
    }
    fn ground(&self, x: f64, y: f64) -> Option<Pt> {
        self.host.land_at(x, y)
    }
    fn pick(&self, x: f64, y: f64, what: PickWhat) -> Option<Picked> {
        let g = self.ground(x, y)?;
        let (s, t) = (self.session.as_ref()?, self.templates.as_ref()?);
        pick(&s.plan, t, g[0], g[1], what)
    }
    fn selected(&self) -> Option<Picked> {
        let (key, s) = (self.picked_key.as_ref()?, self.session.as_ref()?);
        find(&s.plan, key)
    }
    fn select(&mut self, p: Option<Picked>) {
        self.picked_key = p.and_then(|p| self.session.as_ref().and_then(|s| key_of(&s.plan, p)));
        self.redraw();
    }
    fn hover(&mut self, p: Option<Picked>) {
        if p == self.hovered {
            return;
        }
        self.hovered = p;
        self.redraw();
    }
    fn preview(&mut self, g: Option<PartialGhosts>) {
        self.tool_ghosts = g;
        self.redraw();
    }
    fn hint(&mut self, text: Option<&str>) {
        if text != self.hint_text.as_deref() {
            self.hint_text = text.map(String::from);
        }
    }
    fn scale(&self, x: f64, y: f64) -> Option<f64> {
        Some(self.host.scale(x, y))
    }
    fn brush(&mut self, cursor: Option<LandCursor>) {
        self.host.brush(cursor);
    }
    fn show_uses(&mut self, plan: Option<Arc<NeighbourhoodDraft>>) {
        self.stroke_uses = plan;
        self.draw_uses();
    }
    fn tool_id(&self) -> Option<ToolId> {
        self.tool
    }
    fn take(&mut self, id: Option<ToolId>) {
        // (What the tool put down was drawing is dropped with it; a tool this step hasn't is none.)
        let was = self.tool;
        self.tool = match id {
            Some(i) if Some(i) != self.tool && self.tools.iter().any(|t| t.id == i) => Some(i),
            _ => None,
        };
        if let Some(w) = was.filter(|w| Some(*w) != self.tool) {
            self.with_stage(w, |st, ed| st.cancel(ed));
        }
        self.preview(None);
        self.hint(None);
        self.hover(None);
        self.brush(None);
    }
    fn choices(&mut self) -> &mut Choices {
        &mut self.choices
    }
    fn toast(&mut self, text: &str, ms: f64) {
        self.host.toast(text, ms);
    }
    fn now(&self) -> f64 {
        self.clock.get()
    }
}
