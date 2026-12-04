//! New game's town editor in steps 2 and 3 (U-07D; today's `CreateLayout`'s and `CreateTown`'s `TownEditorState`, its
//! host `menuScene`, the settle and the checks): G-13's `TownEditorState` over the step's town, its panel
//! (`client_ui::screens::editor`) filled into `Setup::editor`, the stage's pointer and keys given to the tool in hand,
//! the ghosts drawn over the stage's town, each settle a `TownJob::Edit` in the town worker, each Problems list worked
//! out here a moment after the edit, and the settled town shown on the stage (step 3: a game of the town made again, the
//! town before drawn until it is up; step 2: the layout's preview laid on the land stage, U-07G, with the zones and the
//! zone brush's ring over it).
//!
//! What the edits make is kept in `Kept` (today's `app.layout` / `app.world` `history`, `plan`, `edited`, `marks`): back
//! a step and on again with nothing changed, the editor takes up the edits where they were.

#[cfg(feature = "bench")]
#[path = "editor_bench.rs"]
mod bench;

use super::{NewGame, Step, land_view::LandView, stage::Stage};
use client_base::content_index::Content;
use client_base::render_types::{LandCursor, TownGhosts};
use client_game::editor::cards::{Cards, Outcome};
use client_game::editor::problems::{TownIssues, town_issues};
use client_game::editor::session::{Batch, Failed, Settled};
use client_game::editor::state::{EditorHost, Given, TownEditorState};
use client_game::editor::tools::{EditStep, TownEditor};
use client_game::jobs::{TownJob, TownResult};
use client_logic::new_game::{added_streets, layout_plan, people_seed_of, world_key_of};
use client_ui::screens::editor::EditAsk;
use client_web::events::{ALT, CTRL, Input, META, PointerKind, SHIFT};
use client_worldgen::edit_history::TownHistory;
use client_worldgen::open_draft::UseLayer;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::{NeighbourhoodDraft, Templates};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// How far either side of a point (CSS px) the land is read for the scale there (`menuScene`'s `SCALE_SPAN`).
const SCALE_SPAN: f64 = 40.0;
/// A Problems list is worked out this long (ms) after it is asked, so the edit's ghosts show first.
const CHECK_AFTER: f64 = 30.0;

/// What the session asked the host, for the step to do.
enum HostAsk {
    Settle(u64, Arc<NeighbourhoodDraft>, Batch),
    Show(
        u64,
        Arc<NeighbourhoodDraft>,
        Arc<NeighbourhoodDraft>,
        Option<Vec<String>>,
    ),
    Check(Arc<NeighbourhoodDraft>, Option<TownIssues>),
    Kept(Arc<NeighbourhoodDraft>, Arc<NeighbourhoodDraft>),
    Edited(Arc<NeighbourhoodDraft>, Arc<NeighbourhoodDraft>),
    Glide(Option<usize>),
}

/// The editor's host (`menuScene` and the town worker in the TS): the stage, lent while the editor runs, answers where
/// the land is under the pointer; the rest is asked of the step (`HostAsk`).
#[derive(Default)]
pub struct Host {
    stage: Stage,
    /// Step 2's: the land stage's view lent instead (U-07G), and its canvas (CSS px).
    land: Box<LandView>,
    land_size: Option<(f64, f64)>,
    asks: Vec<HostAsk>,
    /// The ghosts as last asked (Some: changed since drawn), and as drawn.
    ghosts: Option<Option<TownGhosts>>,
    drawn: Option<TownGhosts>,
    toasts: Vec<String>,
    last_scale: Cell<f64>,
    /// Step 2's zone brush's ring and zones as last asked (Some: changed since drawn).
    cursor: Option<Option<LandCursor>>,
    uses: Option<(Option<UseLayer>, Option<Vec<u8>>)>,
}

/// How many m a CSS px is at screen point (`x`, `y`) of a stage whose land is under a point at `pick`.
fn metres_per_px(pick: impl Fn(f64, f64) -> Option<[f64; 3]>, x: f64, y: f64) -> Option<f64> {
    let (a, b) = (pick(x - SCALE_SPAN, y)?, pick(x + SCALE_SPAN, y)?);
    let m = (b[0] - a[0]).hypot(b[1] - a[1]).hypot(b[2] - a[2]) / (2.0 * SCALE_SPAN);
    (m > 0.0 && m.is_finite()).then_some(m)
}

impl Host {
    /// The land under a screen point: the land stage's in step 2, else the town stage's.
    fn pick(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        match self.land_size {
            Some((w, h)) => self.land.pick(x, y, w, h),
            None => self.stage.pick(x, y),
        }
    }
}

impl EditorHost<()> for Host {
    fn land_at(&self, x: f64, y: f64) -> Option<Pt> {
        self.pick(x, y).map(|p| [p[0], p[2]])
    }
    fn scale(&self, x: f64, y: f64) -> f64 {
        if let Some(m) = metres_per_px(|x, y| self.pick(x, y), x, y) {
            self.last_scale.set(m);
        }
        let s = self.last_scale.get();
        if s > 0.0 { s } else { 1.0 }
    }
    fn ghosts(&mut self, g: Option<TownGhosts>) {
        self.ghosts = Some(g);
    }
    fn brush(&mut self, cursor: Option<LandCursor>) {
        self.cursor = Some(cursor);
    }
    fn set_uses(&mut self, layer: Option<UseLayer>, hatched: Option<Vec<u8>>) {
        self.uses = Some((layer, hatched));
    }
    fn settle(&mut self, run: u64, plan: &Arc<NeighbourhoodDraft>, _ops: usize, batch: &Batch) {
        self.asks
            .push(HostAsk::Settle(run, plan.clone(), batch.clone()));
    }
    fn show(&mut self, run: u64, settled: &Settled<()>, plan: &Arc<NeighbourhoodDraft>) {
        self.asks.push(HostAsk::Show(
            run,
            settled.draft.clone(),
            plan.clone(),
            settled.marks.clone(),
        ));
    }
    fn check(&mut self, plan: &Arc<NeighbourhoodDraft>, base: Option<&TownIssues>) {
        self.asks.push(HostAsk::Check(plan.clone(), base.cloned()));
    }
    fn kept(&mut self, settled: &Arc<NeighbourhoodDraft>, plan: &Arc<NeighbourhoodDraft>) {
        self.asks.push(HostAsk::Kept(settled.clone(), plan.clone()));
    }
    fn edited(&mut self, before: &NeighbourhoodDraft, after: &NeighbourhoodDraft) {
        self.asks.push(HostAsk::Edited(
            Arc::new(before.clone()),
            Arc::new(after.clone()),
        ));
    }
    fn toast(&mut self, text: &str, _ms: f64) {
        self.toasts.push(text.to_string());
    }
    fn glide(&mut self, plot: Option<usize>) {
        self.asks.push(HostAsk::Glide(plot));
    }
}

pub type Ed = TownEditorState<(), Host>;

/// Step 3's edits kept: the built town's key, the edits, the plan its town on screen was settled from, its marks.
pub type KeptWorld = (
    String,
    TownHistory,
    Option<Arc<NeighbourhoodDraft>>,
    Option<Vec<String>>,
);
/// The settles answered: their runs and answers.
type Answers = Rc<RefCell<Vec<(u64, Result<TownResult, String>)>>>;

/// What the edits made, kept while the editor comes and goes (today's `app.layout` and `app.world` fields).
#[derive(Default)]
pub struct Kept {
    /// Step 2's edits (the layout's key), and the plan the layout on screen was settled from.
    pub layout: Option<(String, TownHistory, Option<Arc<NeighbourhoodDraft>>)>,
    /// Step 3's (the built town's key), the plan it was settled from and its marks.
    pub world: Option<KeptWorld>,
    /// The build's own plan and marks for the town of that key (`LaidTown`'s).
    pub built: Option<(String, Option<NeighbourhoodDraft>, Option<Vec<String>>)>,
    /// How many times the built town was edited and shown: the stage's town is made again for each.
    pub shown: u32,
    /// Step 3's town edited (Build again asks first).
    pub world_edited: bool,
    /// The towns asked of the stage since its town on screen (their stage keys and drafts), and the draft of the one on
    /// screen: while an edited town is made, the edits since the one on screen are drawn over it as ghosts.
    pub asked: Vec<(String, Arc<NeighbourhoodDraft>)>,
    pub on_stage: Option<Arc<NeighbourhoodDraft>>,
    /// The lot (x, z, w, d) of the household the stage's town was last made with (U-07H): an edited town is made with
    /// the household offered there, if any, so the lot in view stays and the town is taken on in place.
    pub stage_home: Option<[f64; 4]>,
    /// The household it was made with, put back on that lot when the people drawn again live elsewhere.
    pub stage_household: Option<client_base::household_types::HouseholdDraft>,
}

/// The editor of the step on screen.
pub struct Edit {
    step: Step,
    pub ed: Ed,
    cards: Cards,
    /// The panel's own: the rename field's words while typed, the card brought into view last.
    typed: Option<(String, String)>,
    revealed: String,
    /// The town attached (its key), and the version filled last.
    attached: Option<String>,
    filled: Option<(u64, bool, usize)>,
    /// The settles answered (run, answer), and the show under way (run, the stage's key).
    settled: Answers,
    showing: Option<(u64, Option<String>)>,
    /// A Problems list to work out, and when.
    check: Option<(f64, Arc<NeighbourhoodDraft>, Option<TownIssues>)>,
    /// The way on asked for: once the town is settled and checked.
    pub leaving: bool,
    /// The scale the ghosts were drawn at.
    drawn_scale: f64,
    /// A stroke of the tool in hand under way (the left button held since it took the press).
    stroke: bool,
    /// The last settle's preview (its run): step 2's layout shown on the land stage (U-07G), step 3's town shown from
    /// it on the stage while its game starts (`Stage::draft`).
    preview: Option<(u64, Box<client_base::protocol_world::WorldStructure>)>,
    /// The stage's town the ghosts were last drawn over (its key, up), and the last seen up.
    ghosts_on: (Option<String>, bool),
    stage_seen: Option<String>,
}

/// The editor's part of `NewGame`.
#[derive(Default)]
pub struct Part {
    edit: Option<Box<Edit>>,
    pub kept: Kept,
    shared: Option<Rc<Shared>>,
    /// The frames' gaps (ms) since `__townEditor.startFrames` (bench builds), and the last frame's time.
    #[cfg(feature = "bench")]
    frames: Option<Vec<f64>>,
    last_frame: f64,
    /// `__townEditor` put up on the page (bench builds).
    #[cfg(feature = "bench")]
    pub hooked: bool,
    /// Lines for the shell's toasts.
    pub toasts: Vec<String>,
    /// The lot a problem pressed is at: the stage's shot (None: the whole town).
    pub glide: Option<usize>,
    /// The canvas (CSS px) and the interface's scale, as last framed.
    pub canvas: (f64, f64),
    pub scale: f32,
    /// Step 2's layout or step 3's town changed: the step's figures and summary filled again.
    refill: bool,
}

impl Part {
    /// The tool in hand (the stage's tags are left out meanwhile).
    pub fn tool_in_hand(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.tool_in_hand())
    }
}

/// The game data's content and templates, shared with the editor (made once a New game).
pub struct Shared {
    content: Arc<Content>,
    templates: Arc<Templates>,
}

impl Edit {
    /// The tool in hand.
    pub fn tool_in_hand(&self) -> bool {
        self.ed.tool_id().is_some()
    }
}

impl NewGame {
    /// The editor of steps 2 and 3, as the step and its town are: made for the step, attached to its town once made
    /// (with the edits kept for it), let go on another step.
    fn editor_up(&mut self) {
        let step = self.ui.step;
        if !matches!(step, Step::Streets | Step::Town) {
            if let Some(mut e) = self.te.edit.take() {
                self.lend(&mut e, |ed| ed.dispose());
                self.ui.editor = None;
            }
            return;
        }
        let Some(data) = self.data.clone() else {
            return;
        };
        if self.ui.editor.is_none() {
            (self.ui.blocked, self.ui.leaving) = (String::new(), false);
        }
        if self.te.edit.as_ref().is_some_and(|e| e.step != step) {
            let mut e = self.te.edit.take().expect("an editor");
            self.lend(&mut e, |ed| ed.dispose());
        }
        if self.te.edit.is_none() {
            let shared = self.te.shared.get_or_insert_with(|| {
                Rc::new(Shared {
                    content: Arc::new(data.0.content.clone()),
                    templates: Arc::new(data.0.templates.clone()),
                })
            });
            let edit_step = if step == Step::Streets {
                EditStep::Layout
            } else {
                EditStep::Build
            };
            // (Its edits' dice from New game's: `?random=` makes them the same run to run, as the TS's `Math.random`.)
            let seed = (super::random() * 2_147_483_648.0) as u32;
            let mut ed =
                TownEditorState::new(Host::default(), shared.content.clone(), edit_step, seed);
            ed.templates_loaded(shared.templates.clone());
            self.te.edit = Some(Box::new(Edit {
                step,
                ed,
                cards: Cards::default(),
                typed: None,
                revealed: String::new(),
                attached: None,
                filled: None,
                settled: Rc::default(),
                showing: None,
                check: None,
                leaving: false,
                drawn_scale: 0.0,
                stroke: false,
                preview: None,
                ghosts_on: (None, false),
                stage_seen: None,
            }));
        }
        // The town to edit: the step's, once made (none while it is being made).
        let given = if self.ui.making.is_some() {
            None
        } else if step == Step::Streets {
            self.layout.as_ref().map(|l| {
                let kept = self.te.kept.layout.as_ref().filter(|k| k.0 == l.key);
                let from = kept.and_then(|k| k.2.clone()).unwrap_or_else(|| {
                    Arc::new(l.plan.clone().unwrap_or_else(|| l.proposal.plan.clone()))
                });
                let history = kept.map(|k| k.1.clone());
                (
                    l.key.clone(),
                    (Arc::new(l.draft.clone()), history, Some(from), None),
                )
            })
        } else {
            self.world.as_ref().map(|(draft, key)| {
                let (history, plan, marks) = match &self.te.kept.world {
                    Some((k, h, p, m)) if k == key => (Some(h.clone()), p.clone(), m.clone()),
                    _ => match &self.te.kept.built {
                        Some((k, p, m)) if k == key => (None, p.clone().map(Arc::new), m.clone()),
                        _ => (None, None, None),
                    },
                };
                (key.clone(), (Arc::new(draft.clone()), history, plan, marks))
            })
        };
        let e = self.te.edit.as_mut().expect("an editor");
        let key = given.as_ref().map(|(k, _)| k.clone());
        if e.attached != key {
            e.attached = key;
            (self.te.kept.on_stage, self.te.kept.asked) = (None, Vec::new());
            e.showing = None;
            e.check = None;
            e.leaving = false;
            let given: Option<Given> = given.map(|(_, g)| g);
            let mut e = self.te.edit.take().expect("an editor");
            self.lend(&mut e, |ed| ed.attach(given));
            self.te.edit = Some(e);
        }
    }

    /// Runs `f` on the editor with the stage lent to its host (where the land is under the pointer), then what it asked
    /// done.
    fn lend<R>(&mut self, e: &mut Edit, f: impl FnOnce(&mut Ed) -> R) -> R {
        if e.step == Step::Streets {
            e.ed.host.land_size = Some(self.land_stage.size());
            std::mem::swap(&mut self.land_stage.view, &mut e.ed.host.land);
            let r = f(&mut e.ed);
            std::mem::swap(&mut self.land_stage.view, &mut e.ed.host.land);
            return r;
        }
        std::mem::swap(&mut self.stage, &mut e.ed.host.stage);
        let r = f(&mut e.ed);
        std::mem::swap(&mut self.stage, &mut e.ed.host.stage);
        r
    }

    /// With the editor of the step, if any: `f` run with the stage lent, then what it asked of the step done.
    pub(super) fn with_editor<R>(&mut self, f: impl FnOnce(&mut Ed, &mut Cards) -> R) -> Option<R> {
        let mut e = self.te.edit.take()?;
        let mut cards = std::mem::take(&mut e.cards);
        let r = self.lend(&mut e, |ed| f(ed, &mut cards));
        e.cards = cards;
        self.te.edit = Some(e);
        Some(r)
    }

    /// The editor's share of the frame: its timers, the settles answered, the town shown, the Problems list, the ghosts
    /// drawn, the panel filled. Whether another frame is wanted.
    pub(super) fn editor_tick(&mut self, now: f64) -> bool {
        #[cfg(feature = "bench")]
        if let Some(f) = &mut self.te.frames {
            f.push(now - self.te.last_frame);
        }
        self.te.last_frame = now;
        self.editor_up();
        let Some(mut e) = self.te.edit.take() else {
            return false;
        };
        let answers: Vec<_> = e.settled.borrow_mut().drain(..).collect();
        let answers: Vec<_> = answers
            .into_iter()
            .map(|(run, answer)| {
                let result = match answer {
                    Ok(TownResult::Edit(made)) => {
                        // (Step 2 shows the layout settled as its preview, U-07G; step 3 its town from it while
                        // the town's game starts behind it.)
                        e.preview = Some((run, Box::new(made.preview)));
                        Ok(Settled {
                            draft: Arc::new(made.draft),
                            preview: (),
                            refused: made.refused,
                            step: Some(made.step),
                            marks: Some(made.marks),
                        })
                    }
                    Ok(_) => Err(Failed::Broke("the town worker made something else".into())),
                    Err(why) => Err(Failed::Broke(why)),
                };
                (run, result)
            })
            .collect();
        self.lend(&mut e, |ed| {
            ed.tick(now);
            for (run, result) in answers {
                ed.settled(run, result);
            }
        });
        self.editor_showing(&mut e);
        if let Some((at, plan, base)) = e.check.take() {
            if now >= at {
                let issues = town_issues(&plan, &e.ed.t(), &e.ed.content(), base.as_ref());
                self.lend(&mut e, |ed| ed.checked(Ok(issues)));
            } else {
                e.check = Some((at, plan, base));
            }
        }
        let more = self.editor_asks(&mut e, now);
        // (A town settled just now asked for at once, not a frame on.)
        self.editor_showing(&mut e);
        // The way on asked for, once the town is settled and checked: unless a problem blocks it.
        if e.leaving && e.ed.is_ready_to_go_on() {
            e.leaving = false;
            if e.ed.issues().blocking.is_empty() && !self.few_homes() {
                self.te.edit = Some(e);
                self.next();
                self.fill();
                return true;
            }
        }
        let [l, t, r, b] = self.stage_css_box();
        if e.step == Step::Streets {
            // Step 2's over the land stage: the ghosts, the zones and the zone brush's ring (U-07G).
            let size = self.land_stage.size();
            let view = &mut self.land_stage.view;
            if let Some(m) = metres_per_px(
                |x, y| view.pick(x, y, size.0, size.1),
                (l + r) / 2.0,
                (t + b) / 2.0,
            ) {
                view.set_scale(m);
            }
            if let Some(g) = e.ed.host.ghosts.take() {
                view.set_ghosts(g);
            }
            if let Some((layer, hatched)) = e.ed.host.uses.take() {
                let unpacked = layer.map(|l| {
                    let codes = client_worldgen::uses::unpack_uses(&l);
                    (codes, l.cols as i64, l.rows as i64)
                });
                view.set_uses(unpacked, hatched);
            }
            if let Some(c) = e.ed.host.cursor.take() {
                view.cursor(c);
            }
        }
        // The ghosts over the stage's town, again when they changed or the camera's scale crossed a step.
        let scale = e.ed.host.scale((l + r) / 2.0, (t + b) / 2.0);
        let stepped = client_render::interact::town_ghosts::stepped(scale);
        let on = self.stage.showing();
        let on = (on.0.map(String::from), on.1);
        if on.1 && on.0 != e.stage_seen {
            e.stage_seen.clone_from(&on.0);
            // (The town asked under that key is the one on screen now.)
            let k = on.0.clone().unwrap_or_default();
            if let Some(at) = self.te.kept.asked.iter().position(|(a, _)| *a == k) {
                self.te.kept.on_stage = Some(self.te.kept.asked[at].1.clone());
                self.te.kept.asked.drain(..=at);
            }
        }
        if e.step != Step::Streets
            && (stepped != e.drawn_scale || e.ed.host.ghosts.is_some() || on != e.ghosts_on)
            && self.stage.view().is_some()
        {
            (e.drawn_scale, e.ghosts_on) = (stepped, on.clone());
            if let Some(g) = e.ed.host.ghosts.take() {
                e.ed.host.drawn = g;
            }
            // (While an edited town is made: the edits since the town on screen, under the editor's own.)
            let since = match (&self.te.kept.on_stage, e.ed.shown_town(), on.1) {
                (Some(shown), Some((settled, _)), false) if !Arc::ptr_eq(shown, &settled) => {
                    client_game::editor::ghosts::edit_ghosts(shown, &settled, &e.ed.t())
                }
                _ => None,
            };
            let g = match since {
                Some(since) => client_game::editor::ghosts::join_ghosts(
                    Some(&since),
                    e.ed.host.drawn.clone().map(Into::into).as_ref(),
                ),
                None => e.ed.host.drawn.clone(),
            };
            if let Some(view) = self.stage.view() {
                view.set_stage_ghosts(g.as_ref(), scale);
            }
        }
        // The panel, when what it shows changed.
        let seen = (
            e.ed.version(),
            self.ui.making.is_some(),
            e.ed.host.toasts.len(),
        );
        let busy = e.ed.settling() || e.check.is_some() || e.showing.is_some() || e.leaving;
        if e.filled != Some(seen) || busy {
            e.filled = Some(seen);
            let mut panel =
                e.ed.panel(&e.cards, self.ui.making.is_some(), &self.town_shown_name());
            panel.typed = e.typed.clone();
            panel.picked_key = format!("{:?}", e.ed.selected());
            panel.revealed.clone_from(&e.revealed);
            panel.zoned =
                e.ed.plan()
                    .is_some_and(|p| p.open.as_ref().is_some_and(|o| o.uses.is_some()));
            let blocked = if !panel.blocking.is_empty() {
                if e.step == Step::Streets {
                    "A problem in the list keeps the streets from being built on"
                } else {
                    "A problem in the list keeps the town from its households"
                }
            } else if self.ui.making.is_none() && self.few_homes() {
                "Zone room for at least two homes along the streets"
            } else {
                ""
            };
            if self.ui.editor.as_ref() != Some(&panel)
                || self.ui.blocked != blocked
                || self.ui.leaving != e.leaving
            {
                self.ui.editor = Some(panel);
                self.ui.blocked = blocked.to_string();
                self.ui.leaving = e.leaving;
                self.shown += 1;
            }
        }
        let due = e.ed.next_due().is_some() || busy || e.ed.note.is_some();
        self.te.edit = Some(e);
        if std::mem::take(&mut self.te.refill) {
            self.fill();
        }
        more || due
    }

    /// What the editor asked of the step: settles in the town worker, shows on the stage, checks, the layout and town
    /// kept. Whether another frame is wanted.
    fn editor_asks(&mut self, e: &mut Edit, now: f64) -> bool {
        let asks = std::mem::take(&mut e.ed.host.asks);
        let mut more = !asks.is_empty();
        for ask in asks {
            match ask {
                HostAsk::Settle(run, plan, batch) => {
                    let Some(data) = self.data.clone() else {
                        continue;
                    };
                    let job = TownJob::Edit {
                        plan: (*plan).clone(),
                        steps: Some(batch.steps.iter().map(|d| (**d).clone()).collect()),
                        before: batch.before.clone(),
                        check: false,
                    };
                    let (into, wake) = (e.settled.clone(), self.wake.clone());
                    wasm_bindgen_futures::spawn_local(async move {
                        let began = client_web::worker::now();
                        let answer = data.1.ask(&job, None).await.map_err(|e| e.to_string());
                        crate::debug::span("new game: settle", began, || None);
                        into.borrow_mut().push((run, answer));
                        wake();
                    });
                }
                HostAsk::Check(plan, base) => e.check = Some((now + CHECK_AFTER, plan, base)),
                HostAsk::Show(run, settled, plan, marks) => {
                    self.show_settled(e, run, settled, plan, marks)
                }
                HostAsk::Kept(settled, plan) => {
                    if let (Step::Streets, Some(l)) = (e.step, &mut self.layout) {
                        l.draft = (*settled).clone();
                        l.set_plan(Some((*plan).clone()));
                    }
                    self.keep(e);
                }
                HostAsk::Edited(before, after) => self.edited(e, &before, &after),
                HostAsk::Glide(plot) => self.te.glide = plot,
            }
        }
        for t in std::mem::take(&mut e.ed.host.toasts) {
            self.te.toasts.push(t);
            more = true;
        }
        more
    }

    /// The edits kept with the step's town (`app.layout` / `app.world`).
    fn keep(&mut self, e: &Edit) {
        let Some(key) = e.attached.clone() else {
            return;
        };
        let Some(history) = e.ed.history().cloned() else {
            return;
        };
        match e.step {
            Step::Streets => {
                if let Some(l) = &mut self.layout {
                    l.set_plan(e.ed.plan().map(|p| (*p).clone()));
                }
                self.te.refill = true;
                let from = e.ed.shown_town().map(|(_, from)| from);
                self.te.kept.layout = Some((key, history, from));
            }
            _ => {
                let plan = e.ed.shown_town().map(|(_, from)| from);
                let marks = self
                    .te
                    .kept
                    .world
                    .as_ref()
                    .filter(|w| w.0 == key)
                    .and_then(|w| w.3.clone());
                self.te.kept.world = Some((key, history, plan, marks));
                self.te.kept.world_edited = e.ed.edits() > 0;
            }
        }
    }

    /// An edit was taken on: step 2's plan is the layout's from now on (step 3 builds from it); a street drawn on step
    /// 3's town goes into the layout as well, and the built town is keyed by the layout as it is now.
    fn edited(&mut self, e: &mut Edit, before: &NeighbourhoodDraft, after: &NeighbourhoodDraft) {
        match e.step {
            Step::Streets => self.keep(e),
            _ => {
                let Some(l) = &mut self.layout else { return };
                let was = layout_plan(&l.like()).clone();
                let now = added_streets(&was, before, after);
                if now == was {
                    return;
                }
                // (Into the layout's own edits too, as the TS's `history.push`: step 2 has it as an edit to undo.)
                let kept = self.te.kept.layout.take().filter(|k| k.0 == l.key);
                let (mut history, from) = match kept {
                    Some((_, h, from)) => (h, from),
                    None => (
                        TownHistory::new(Arc::new(was.clone())),
                        Some(Arc::new(was.clone())),
                    ),
                };
                history.push(Arc::new(now.clone()));
                self.te.kept.layout = Some((l.key.clone(), history, from));
                l.set_plan(Some(now));
                let key = world_key_of(&l.like(), self.build_seed);
                if let Some(w) = &mut self.world {
                    w.1.clone_from(&key);
                }
                // (The editor stays on the same town: its key follows.)
                e.attached = Some(key.clone());
                if let Some(w) = &mut self.te.kept.world {
                    w.0.clone_from(&key);
                }
                if let Some(b) = &mut self.te.kept.built {
                    b.0 = key;
                }
                self.keep(e);
            }
        }
    }

    /// A settled town put on screen and kept as the town the next steps read: step 2's layout at once (no stage there),
    /// step 3's on the stage (a game of it made again, the town before drawn till then).
    fn show_settled(
        &mut self,
        e: &mut Edit,
        run: u64,
        settled: Arc<NeighbourhoodDraft>,
        plan: Arc<NeighbourhoodDraft>,
        marks: Option<Vec<String>>,
    ) {
        let Some(key) = e.attached.clone() else {
            return;
        };
        match e.step {
            Step::Streets => {
                let preview = e.preview.take().filter(|p| p.0 == run);
                let mut showing = None;
                if let Some(l) = &mut self.layout {
                    l.draft = (*settled).clone();
                    l.set_plan(Some((*plan).clone()));
                    // (Its preview laid on the land stage: the town before stays drawn till then.)
                    if let Some((_, world)) = preview {
                        l.preview = Some(*world);
                        l.shown += 1;
                        showing = Some(l.stage_key());
                    }
                }
                self.keep(e);
                match showing {
                    Some(key) => e.showing = Some((run, Some(key))),
                    None => e.ed.shown(run, Ok(())),
                }
            }
            _ => {
                if let Some(w) = &mut self.world {
                    w.0 = (*settled).clone();
                }
                // (Its figures, summary and tags from the edited town, as the TS's `app.world`.)
                self.te.refill = true;
                let history = e.ed.history().cloned();
                if let Some(h) = history {
                    self.te.kept.world = Some((key, h, Some(plan), marks));
                }
                self.te.kept.world_edited = e.ed.edits() > 0;
                if self.te.kept.on_stage.is_none() {
                    self.te.kept.on_stage = e.ed.shown_town().map(|(s, _)| s);
                }
                // (Another town: its households made again and a game of it on the stage, once the stage is free.)
                e.showing = Some((run, None));
            }
        }
    }

    /// The key the stage's town is made under: the built town's, and how many times it was edited and shown.
    pub(super) fn stage_key(&self) -> Option<String> {
        let (_, key) = self.world.as_ref()?;
        Some(if self.te.kept.shown == 0 {
            key.clone()
        } else {
            format!("{key}#{}", self.te.kept.shown)
        })
    }

    /// The town shown (step 3: its game made again on the stage), or it could not be.
    fn editor_showing(&mut self, e: &mut Edit) {
        if let (Step::Streets, Some((run, Some(key)))) = (e.step, e.showing.clone()) {
            // (Step 2: once the layout's preview is on the land stage.)
            let view = &self.land_stage.view;
            if view.shown() == Some(key.as_str()) && !view.busy() {
                e.showing = None;
                self.lend(e, |ed| ed.shown(run, Ok(())));
            }
        } else if let Some((run, key)) = e.showing.clone() {
            // (Answered once the edited town is up on the stage: the town before stays drawn till then, the edits over
            // it as ghosts. One game is made at a time: a town edited again while the last is made waits for it.)
            let done = match key {
                None if self.stage.shown || !self.stage.making_any() => {
                    self.te.kept.shown += 1;
                    self.lived = None;
                    match self.stage_remake() {
                        Some(k) => {
                            if let Some((_, world)) = e.preview.take().filter(|p| p.0 == run) {
                                self.stage.draft(&k, *world);
                            }
                            e.showing = Some((run, Some(k)));
                            None
                        }
                        None => Some(Err(Failed::Broke(
                            "no household to show the town with".into(),
                        ))),
                    }
                }
                None => None,
                Some(key) if self.stage.is(&key) && self.stage.shown => Some(Ok(())),
                Some(key) if !self.stage.is(&key) || !self.stage.making_any() => {
                    Some(Err(Failed::Broke("the town could not be shown".into())))
                }
                Some(_) => None,
            };
            if let Some(result) = done {
                e.showing = None;
                self.lend(e, |ed| ed.shown(run, result));
            }
        }
    }

    /// The town edited put on the stage: its neighbours made again and a game of it asked for, the town before drawn
    /// till it is up. Its key.
    fn stage_remake(&mut self) -> Option<String> {
        let key = self.stage_key()?;
        let seed = people_seed_of(&self.code.code());
        if self.lived.as_ref().map(|l| &l.1)
            != Some(&client_logic::new_game::people_key(&key, seed))
        {
            self.populate(None);
            if let Some(l) = &mut self.lived {
                l.1 = client_logic::new_game::people_key(&key, seed);
            }
        }
        // (A household living on the lot in view, if one does still, so that lot stays and the town is taken on in
        // place: `LotView::stage_restart`. The people drawn again living elsewhere (a lot moved): the household that
        // lived there put back while it is still a home nobody lives in, so its things are as they were. Else the
        // first offered.)
        let was = self.te.kept.stage_home;
        let (town, _) = self.lived.as_ref()?;
        let lived = was.and_then(|r| {
            (town.households.iter())
                .map(|h| client_logic::homes::HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                })
                .find(|h| self.home_rect(*h) == Some(r))
        });
        let back = lived
            .is_none()
            .then(|| {
                self.te
                    .kept
                    .stage_household
                    .clone()
                    .zip(self.empty_home_on(was))
            })
            .flatten();
        let (mut request, home) = match (lived, back) {
            (Some(h), _) => (self.request_for(h)?, h),
            (None, Some((household, h))) => (self.request_back(household, h)?, h),
            _ => {
                let h = self.offer.first().copied()?;
                (self.request_for(h)?, h)
            }
        };
        request.fill = false;
        self.te.kept.stage_home = self.home_rect(home);
        self.te.kept.stage_household = Some(request.household.clone());
        if let Some((d, _)) = &self.world {
            self.te.kept.asked.push((key.clone(), Arc::new(d.clone())));
        }
        self.stage.remaking(&key);
        self.stage_ask = Some((key.clone(), request));
        Some(key)
    }

    /// The stage's game with `household` living in `home`, as if drawn there (`request_for`: staying).
    fn request_back(
        &self,
        household: client_base::household_types::HouseholdDraft,
        home: client_logic::homes::HomeRef,
    ) -> Option<client_logic::new_game::NewGameRequest> {
        let (town, _) = self.lived.as_ref()?;
        let mut town = (**town).clone();
        town.households
            .push(client_worldgen::town_types::DraftHousehold {
                household: household.clone(),
                slot: home.slot as f64,
                flat: home.flat.map(|f| f as f64),
            });
        Some(client_logic::new_game::move_in_request(
            &client_logic::new_game::MoveIn {
                town: Arc::new(town),
                home,
                household,
                from: Some(home),
                empty_lot: false,
                mode: self.mode,
                lifespan: self.lifespan,
                people_seed: Some(people_seed_of(&self.code.code())),
            },
        ))
    }

    /// A home nobody lives in on lot `rect` (x, z, w, d) of the town's people.
    fn empty_home_on(&self, rect: Option<[f64; 4]>) -> Option<client_logic::homes::HomeRef> {
        let ((town, _), data) = (self.lived.as_ref()?, self.data.as_ref()?);
        client_logic::homes::home_offers(&data.0.content, &data.0.templates, town)
            .into_iter()
            .map(|o| o.home)
            .find(|&h| {
                rect.is_some()
                    && self.home_rect(h) == rect
                    && !client_logic::homes::lived_in(town, h)
            })
    }

    /// The lot (x, z, w, d) of home `h` in the built town.
    pub(super) fn home_rect(&self, h: client_logic::homes::HomeRef) -> Option<[f64; 4]> {
        let (draft, _) = self.world.as_ref()?;
        let t = &self.data.as_ref()?.0.templates;
        let r = client_game::editor::ghosts::lot_box(t, draft.slots.get(h.slot)?);
        Some([r.x, r.z, r.w, r.d])
    }

    /// The stage's box in CSS px.
    fn stage_css_box(&self) -> [f64; 4] {
        let s = f64::from(self.te.scale);
        client_ui::screens::setup::stage_box(
            [(self.te.canvas.0 / s) as f32, (self.te.canvas.1 / s) as f32],
            self.ui.step,
        )
        .map(|v| f64::from(v) * s)
    }

    /// The town's name as the step shows it.
    fn town_shown_name(&self) -> String {
        self.town_name
            .clone()
            .unwrap_or_else(|| self.ui.name.clone())
    }

    /// Step 2's zones would build fewer than two homes.
    pub(super) fn few_homes(&self) -> bool {
        if self.ui.step != Step::Streets {
            return false;
        }
        let Some(l) = &self.layout else { return false };
        let plan = layout_plan(&l.like());
        let z = l.summary();
        let lots = plan
            .slots
            .iter()
            .filter(|s| s.kind == client_worldgen::town_types::SlotKind::House)
            .count();
        z.homes + (lots as f64) < 2.0
    }

    /// The way on of steps 2 and 3: once the town is settled and checked, unless a problem blocks it (the TS's `next`
    /// awaiting `editor.settled()`). Whether it goes on now.
    pub(super) fn editor_may_go_on(&mut self) -> bool {
        let Some(e) = self.te.edit.as_mut() else {
            return true;
        };
        if e.ed.is_ready_to_go_on() || !e.ed.ready() {
            return e.ed.issues().blocking.is_empty() && !self.few_homes();
        }
        e.leaving = true;
        self.with_editor(|ed, _| ed.ready_up());
        false
    }

    /// The panel's asks done on the editor.
    pub(super) fn editor_act(&mut self) {
        let Some(panel) = self.ui.editor.as_mut() else {
            return;
        };
        let asks = std::mem::take(&mut panel.asks);
        let (typed, revealed) = (panel.typed.clone(), panel.revealed.clone());
        if let Some(e) = self.te.edit.as_mut() {
            (e.typed, e.revealed) = (typed, revealed);
        }
        for ask in asks {
            let out = match ask {
                EditAsk::ClearAll => self.with_editor(|ed, _| {
                    let e = client_game::editor::layout_api::clear_all(&ed.draft());
                    if ed.apply(e, false)
                        && ed.tool_id() != Some(client_game::editor::tools::ToolId::Street)
                    {
                        ed.take(Some(client_game::editor::tools::ToolId::Street));
                    }
                    None
                }),
                EditAsk::ClearZones => self.with_editor(|ed, _| {
                    let e = client_game::editor::layout_api::clear_zones(&ed.draft());
                    ed.apply(e, false);
                    None
                }),
                ask => self.with_editor(|ed, cards| ed.act(cards, ask)),
            };
            if let Some(Some(Outcome::TownName(name))) = out {
                self.town_name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
                self.ui.name = name;
            }
        }
        if let Some(mut e) = self.te.edit.take() {
            e.filled = None;
            self.te.edit = Some(e);
        }
    }

    /// Input the screens did not take, while the stage is up: the tool in hand's (the left button, its keys), the
    /// editor's keys (Escape, undo and redo), else the stage's camera. Whether it was taken.
    pub fn stage_input(&mut self, event: &Input) -> bool {
        if self.te.edit.as_ref().is_none_or(|e| !e.ed.ready()) {
            return self.camera_event(event);
        }
        match *event {
            Input::Key {
                down: true,
                ref key,
                mods,
                editable: false,
                ..
            } => {
                let key = key.clone();
                let took = self
                    .with_editor(|ed, cards| {
                        let plain = mods & (CTRL | META | ALT) == 0;
                        if plain && ed.stage_key(&key) {
                            return true;
                        }
                        if key == "Escape" {
                            if ed.tool_id().is_none() && ed.selected().is_none() {
                                return false;
                            }
                            ed.take(None);
                            ed.select(None);
                            return true;
                        }
                        if mods & (CTRL | META) == 0 || mods & ALT != 0 {
                            return false;
                        }
                        match key.to_lowercase().as_str() {
                            "z" if mods & SHIFT != 0 => ed.act(cards, EditAsk::Redo).is_none(),
                            "z" => ed.act(cards, EditAsk::Undo).is_none(),
                            "y" if mods & CTRL != 0 => ed.act(cards, EditAsk::Redo).is_none(),
                            _ => false,
                        }
                    })
                    .unwrap_or(false);
                took || self.camera_event(event)
            }
            Input::Pointer {
                kind,
                x,
                y,
                button,
                mods,
                ..
            } if self.te.edit.as_ref().is_some_and(|e| e.tool_in_hand()) => {
                let e = self.te.edit.as_mut().expect("an editor");
                match kind {
                    PointerKind::Down if button == 2 && e.stroke => {
                        e.stroke = false;
                        self.with_editor(|ed, _| ed.stage_cancel());
                        true
                    }
                    PointerKind::Down if button == 0 && mods & CTRL == 0 && !e.stroke => {
                        let took = self
                            .with_editor(|ed, _| ed.stage_down(x, y))
                            .unwrap_or(false);
                        if let Some(e) = self.te.edit.as_mut() {
                            e.stroke = took;
                        }
                        took || self.camera_event(event)
                    }
                    PointerKind::Move if e.stroke => {
                        self.with_editor(|ed, _| ed.stage_move(x, y));
                        true
                    }
                    PointerKind::Up | PointerKind::Cancel if e.stroke => {
                        e.stroke = false;
                        if kind == PointerKind::Up {
                            self.with_editor(|ed, _| ed.stage_up());
                        } else {
                            self.with_editor(|ed, _| ed.stage_cancel());
                        }
                        true
                    }
                    PointerKind::Move => {
                        let camera = self.camera_event(event);
                        if !camera {
                            self.with_editor(|ed, _| ed.stage_hover(x, y));
                        }
                        true
                    }
                    PointerKind::Leave => {
                        self.with_editor(|ed, _| ed.stage_leave());
                        self.camera_event(event)
                    }
                    _ => self.camera_event(event),
                }
            }
            _ => self.camera_event(event),
        }
    }

    /// Input to the step's stage itself (its camera): the land stage's in step 2, else the town stage's.
    fn camera_event(&mut self, event: &Input) -> bool {
        if self.ui.step == Step::Streets {
            self.land_stage.event(event)
        } else {
            self.stage.event(event)
        }
    }

    /// Step 3: a lot of the town on screen clicked with no tool in hand, picked in the editor.
    pub(super) fn editor_clicked(&mut self, plot: Option<usize>) {
        self.with_editor(|ed, _| ed.select_shown(plot));
    }
}
