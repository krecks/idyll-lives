//! New game's five steps in the page: the
//! world's code as chosen, step 1's land, step 2's layout, step 3's town (each made in the town worker), step
//! 4's people (`populate`) and offer, step 5's home, and Move in's request. The screens (`client_ui::screens::setup`)
//! show `NewGame::ui` and ask; `act` does what they asked, `tick` takes the town worker's answers in.
//!
//! A step keeps what it made with the key of what it was made from (`client_logic::new_game`): going back and on
//! again with nothing changed keeps it; a changed step before makes it again.

mod act;
mod creator;
mod editor;
mod faces;
mod home;
mod homes;
mod jobs;
mod land_stage;
mod land_view;
mod move_town;
mod panels;
mod stage;
mod staging;
mod steps;

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;
use client_base::noise::{Mulberry32, mulberry32};
use client_base::protocol_town::{RoadKind, TownSize, Villages};
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_game::host::GameData;
use client_game::jobs::{LayAsk, TownJob, TownJobs, TownResult};
use client_logic::creator::Creation;
use client_logic::homes::{HomeRef, home_key, home_offers};
use client_logic::new_game::{
    Chosen, LayoutLike, MoveIn, NewGameRequest, code_from, first_code, fitted, land_key,
    land_stats, layout_plan, move_in_request, offer_page, options_of, people_key, people_seed_of,
    start_code, town_key, with_seed, world_key_of,
};
use client_render::frame::{Frame, Renderer};
use client_render::pipelines::{Layouts, Set};
use client_render::preview::stage::CreatorStage;
use client_scene::overview_camera::{OVERVIEW_CLOSE, OVERVIEW_NEAREST};
use client_ui::screens::setup::{Ask, Choices, Creator, Making, Member, Offer, Setup, Step};
use client_worldgen::people::{
    NEIGHBOUR_CAP, People, households_at_most, people_streams, populate,
};
use client_worldgen::proposal::{Proposal, uses_summary};
use client_worldgen::town::{flats_id_of, homes_on};
use client_worldgen::town_types::{NeighbourhoodDraft, PlotSlot, SlotKind};
use client_worldgen::world::{WorldStep, place, spec_of, town_fits, world_name};
use client_worldgen::world_code::{WORLD_KINDS, write_code};
use client_worldgen::world_options::{
    OPTION_FIELDS, PartialWorldOptions, SIZE_FIELD, WorldLineInput, world_line,
};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Poll, Waker};

pub use faces::Faces;
pub use land_stage::LandStage;
pub use land_view::copy_rect;
pub use stage::Stage;

/// What New game's towns are made with and the town worker they are made in.
pub type Data = Rc<(GameData, TownJobs)>;

/// Step 5's lots laid alone, by slot, template and spot (`Setup::stage_lots`).
type Laid =
    std::collections::HashMap<(usize, String, u64, u64, bool), super::lot_view::overview::StageLot>;

/// What came back off the frame.
enum Made {
    Data(Result<Data, String>),
    Step(u32, WorldStep),
    Job(u32, Box<Result<TownResult, String>>),
}

/// Step 2's layout: its town (the proposal's streets, settled), the proposal, its key, its plan, the world it is
/// drawn as (the town worker's preview: the land stage's).
struct Layout {
    draft: NeighbourhoodDraft,
    proposal: Proposal,
    pub(super) key: String,
    plan: Option<NeighbourhoodDraft>,
    preview: Option<client_base::protocol_world::WorldStructure>,
    /// How many times an edited layout was settled and its preview shown.
    shown: u32,
    /// What its plan would build (`uses_summary`), worked out once a plan: `set_plan` forgets it.
    summary: std::cell::OnceCell<client_worldgen::proposal::UsesSummary>,
}

impl Layout {
    /// What the plan would build, as the panel says it (worked out once a plan: a pointer move must not).
    fn summary(&self) -> client_worldgen::proposal::UsesSummary {
        *self
            .summary
            .get_or_init(|| uses_summary(layout_plan(&self.like()), Some(&self.proposal)))
    }

    fn set_plan(&mut self, plan: Option<NeighbourhoodDraft>) {
        self.plan = plan;
        self.summary = std::cell::OnceCell::new();
    }

    /// The key the land stage shows its preview under: another for each edited layout shown.
    fn stage_key(&self) -> String {
        if self.shown == 0 {
            self.key.clone()
        } else {
            format!("{}#{}", self.key, self.shown)
        }
    }

    fn like(&self) -> LayoutLike<'_> {
        LayoutLike {
            key: &self.key,
            proposal_plan: &self.proposal.plan,
            plan: self.plan.as_ref(),
            history_draft: None,
        }
    }
}

/// The parts of a step's making the panel lists: in the town worker, as its notes tick them off.
const LAND_STEPS: [(&str, &str); 4] = [
    ("land", "Shaping the land"),
    ("hills", "Raising the hills"),
    ("woods", "Planting the woods"),
    ("grass", "Sowing the grass"),
];
/// The parts of step 1's and 2's making ticked off once its land is on the stage.
const DRAWN_STEPS: [&str; 3] = ["hills", "woods", "grass"];
const TOWN_STEPS: [(&str, &str); 3] = [
    ("roads", "Laying the roads"),
    ("homes", "Placing the homes"),
    ("houses", "Building the houses"),
];
/// Step 3's: the town worker's, then the town on the stage (its game's first
/// picture: its land, woods and grass come with it).
const BUILD_STEPS: [(&str, &str); 7] = [
    ("roads", "Laying the roads"),
    ("homes", "Placing the homes"),
    ("houses", "Building the houses"),
    ("hills", "Settling the land"),
    ("woods", "Planting the woods"),
    ("town", "Building the town"),
    ("grass", "Sowing the grass"),
];
/// An option changed: its world is made again once the options have stood this long (ms).
const SETTLE_MS: f64 = 300.0;
/// The making panel stays at least this long (ms): a land made at once does not flash it.
const MAKING_MS: f64 = 500.0;

fn step_key(s: WorldStep) -> &'static str {
    match s {
        WorldStep::Land => "land",
        WorldStep::Roads => "roads",
        WorldStep::Homes => "homes",
        WorldStep::Houses => "houses",
        WorldStep::Grade => "grade",
    }
}

/// An option's value as its choices name it (`"rolling"`).
fn word<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn value<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.into())).ok()
}

thread_local! {
    /// New game's dice from the page's `?random=` (`bench_flags::random_flag`), None: the browser's.
    static DICE: RefCell<Option<Mulberry32>> = const { RefCell::new(None) };
}

/// A number 0..1: from `?random=`'s seed as the tools seed it (`seeded`: `mulberry32(n ^ 0x9e3779b9)`), else the
/// browser's.
fn random() -> f64 {
    DICE.with_borrow_mut(|d| {
        d.as_mut()
            .map_or_else(js_sys::Math::random, Mulberry32::next)
    })
}

/// A new seed: a different world every time (the same ones in turn under `?random=`).
fn roll() -> f64 {
    (random() * 2147483648.0).floor()
}

/// A tag over a lot of the stage's town (`LotLabel`): its plot, words and kind (`mine`, `home`, `sale`, `park`).
struct Label {
    plot: usize,
    title: String,
    sub: String,
    kind: &'static str,
}

/// Which kinds' tags win room first (`TAG_ORDER`).
const TAG_ORDER: [&str; 4] = ["mine", "home", "sale", "park"];

/// The steps' state and the work under way.
pub struct NewGame {
    pub ui: Setup,
    code: Chosen,
    land: Option<(NeighbourhoodDraft, String)>,
    /// Step 1's land as the town worker drew it (the land stage's world).
    land_preview: Option<client_base::protocol_world::WorldStructure>,
    layout: Option<Layout>,
    world: Option<(NeighbourhoodDraft, String)>,
    build_seed: f64,
    town_name: Option<String>,
    /// Step 4's town lived in, and the key it was lived in from (`people_key`).
    lived: Option<(Arc<NeighbourhoodDraft>, String)>,
    offer: Vec<HomeRef>,
    offer_page: usize,
    play: Option<HomeRef>,
    /// Step 5's home chosen for the household played (None: its own).
    chosen: Option<HomeRef>,
    /// The household made in Creation (played when `play` is None), and Creation while it is open.
    own: Option<HouseholdDraft>,
    creation: Option<Creation>,
    /// Creation's stage (row 0 of the faces' studio): the look on it (its key), whether it draws this frame,
    /// the drag across it, how often its picture was made (the painter takes the new one).
    creator: CreatorStage,
    creator_look: String,
    creator_draws: bool,
    creator_drag: Option<[f32; 2]>,
    creator_built: bool,
    pub creator_made: u32,
    /// A sample of the member's voice asked (the shell plays it), and icons Creation shows (the shell fetches them).
    pub hear: Option<(String, client_base::voices::VoiceParams)>,
    pub icons: Vec<String>,
    /// Residents' voices are on (Settings; Creation's voice note says so).
    pub voices_on: bool,
    mode: GameKind,
    lifespan: Lifespan,
    /// The newest job (an older one's answer is dropped, its ask cancelled), and the waker of the one running.
    newest: Rc<Cell<u32>>,
    running: Rc<RefCell<Option<Waker>>>,
    /// An option changed: the step's world is made again then (ms).
    remake_at: Option<f64>,
    /// When the making panel came up, and whether its world is made (it goes once `MAKING_MS` passed).
    making_from: Option<f64>,
    made_all: bool,
    /// The key the job asked makes its world under (`town_key`, `world_key_of`).
    pending_key: String,
    /// The asks heard (bench builds: `__shell.setup.heard`).
    #[cfg(feature = "bench")]
    heard: Vec<String>,
    made: Rc<RefCell<Vec<Made>>>,
    wake: Rc<dyn Fn()>,
    data: Option<Data>,
    content: Option<Rc<Content>>,
    pub faces: Faces,
    /// The faces' atlas given to the painter.
    pub faces_shown: bool,
    /// The town on the stage (steps 3 to 5), the town file it asks for (its key and Move in's request for it, taken by
    /// the shell), and whether the making panel waits for its first picture.
    pub stage: Stage,
    pub stage_ask: Option<(String, NewGameRequest)>,
    stage_due: bool,
    /// Steps 1 and 2's stage (the land, and step 2's layout on it), and whether the making panel waits for it.
    pub land_stage: LandStage,
    land_due: bool,
    /// The land stage was up last frame: the town's camera takes its pose as it comes up (`stage_frame`).
    land_was_up: bool,
    /// The step the stage's camera was last framed in (its nearest zoom set for it).
    camera_step: Option<Step>,
    /// The land stage's changes counted when last filled.
    land_tick: u64,
    /// The tags the step puts over the stage's town, and those it puts only over the lot hovered or chosen (by plot).
    labels: Vec<Label>,
    lot_labels: std::collections::BTreeMap<usize, Label>,
    /// Step 5 (`ChooseHome`): the camera's shot with no home in focus (None the whole world, else an area), on the
    /// home chosen instead (`close`), every home for sale lit (else only those within their savings), the house
    /// cleared ("Start with: An empty lot").
    home_area: Option<usize>,
    home_close: bool,
    lit_all: bool,
    empty_lot: bool,
    /// The stage's lots laid otherwise than the town it was made of, each laid alone once (`stage_lots`), for the town
    /// lived in of the key kept.
    laid: (String, Laid),
    /// What the stage shows for the tools (`__shell.setup.stage`, bench builds).
    #[cfg(feature = "bench")]
    stage_said: serde_json::Value,
    /// Counts each time `ui` changed (filled again, the tags moved): the shell builds the screens again then.
    pub shown: u64,
    /// The faces answered and their shading as last filled: another face drawn (or the shading changed) fills again.
    faces_filled: (u32, client_base::render_types::Shading),
    /// How often `fill` ran and how long it took in all (ms; `__shell.setup.fills`, bench builds).
    #[cfg(feature = "bench")]
    fills: (u32, f64),
    /// The town editor of steps 2 and 3.
    pub te: editor::Part,
    /// Step 2's "Move the town".
    mv: move_town::Mover,
}

/// `fut`, unless a newer job is asked meanwhile: then it is dropped (the town worker's ask cancelled) and None.
async fn unless_stale<F: Future>(
    fut: F,
    serial: u32,
    newest: Rc<Cell<u32>>,
    running: Rc<RefCell<Option<Waker>>>,
) -> Option<F::Output> {
    let mut fut = std::pin::pin!(fut);
    std::future::poll_fn(|cx| {
        if newest.get() != serial {
            return Poll::Ready(None);
        }
        *running.borrow_mut() = Some(cx.waker().clone());
        fut.as_mut().poll(cx).map(Some)
    })
    .await
}

impl NewGame {
    /// Step 1 opens: the code from the page's `?code=`, `?world=`, `?options=` (else the countryside's, a new seed),
    /// the game data loading (`data`), then the land made.
    pub fn open(
        url: &str,
        data: impl Future<Output = Result<Data, String>> + 'static,
        wake: Rc<dyn Fn()>,
    ) -> NewGame {
        let search = url.split_once('?').map_or("", |(_, q)| q);
        let search = format!("?{}", search.split('#').next().unwrap_or(""));
        let world = client_logic::bench_flags::world_flag(&search);
        let code_text = client_logic::bench_flags::code_flag(&search);
        DICE.set(
            client_logic::bench_flags::random_flag(&search)
                .map(|n| mulberry32(f64::from(n ^ 0x9e37_79b9))),
        );
        let code = first_code(
            code_text.as_deref(),
            world.as_ref().map(|w| (w.kind.as_str(), w.options)),
            roll(),
        );
        let made: Rc<RefCell<Vec<Made>>> = Rc::default();
        let (into, woken) = (made.clone(), wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let began = client_web::worker::now();
            let got = data.await;
            crate::debug::span("new game: data", began, || None);
            into.borrow_mut().push(Made::Data(got));
            woken();
        });
        let mut me = NewGame {
            ui: Setup {
                places: WORLD_KINDS
                    .iter()
                    .map(|k| (place(*k).label, place(*k).blurb))
                    .collect(),
                ..Setup::default()
            },
            code,
            land: None,
            land_preview: None,
            layout: None,
            world: None,
            build_seed: 0.0,
            town_name: None,
            lived: None,
            offer: Vec::new(),
            offer_page: 0,
            play: None,
            chosen: None,
            own: None,
            creation: None,
            creator: CreatorStage::default(),
            creator_look: String::new(),
            creator_draws: false,
            creator_drag: None,
            creator_built: false,
            creator_made: 0,
            hear: None,
            icons: Vec::new(),
            voices_on: false,
            mode: GameKind::Living,
            lifespan: Lifespan::Normal,
            newest: Rc::default(),
            running: Rc::default(),
            remake_at: None,
            making_from: None,
            made_all: false,
            pending_key: String::new(),
            #[cfg(feature = "bench")]
            heard: Vec::new(),
            made,
            wake: wake.clone(),
            data: None,
            content: None,
            faces: Faces::default(),
            faces_shown: false,
            stage: Stage::default(),
            stage_ask: None,
            stage_due: false,
            land_stage: LandStage::new(url, wake.clone()),
            land_due: false,
            land_was_up: false,
            camera_step: None,
            land_tick: 0,
            labels: Vec::new(),
            lot_labels: Default::default(),
            home_area: None,
            home_close: false,
            lit_all: false,
            empty_lot: false,
            laid: Default::default(),
            #[cfg(feature = "bench")]
            stage_said: serde_json::Value::Null,
            shown: 0,
            faces_filled: Default::default(),
            #[cfg(feature = "bench")]
            fills: (0, 0.0),
            te: editor::Part::default(),
            mv: move_town::Mover::default(),
        };
        // (Bench builds: `?household=` the household made in Creation already.)
        #[cfg(feature = "bench")]
        {
            me.own = search
                .trim_start_matches('?')
                .split('&')
                .find_map(|p| p.strip_prefix("household="))
                .and_then(|v| js_sys::decode_uri_component(v).ok())
                .and_then(|v| serde_json::from_str(&String::from(v)).ok());
        }
        me.ui.making = Some(Making {
            title: "A new land".into(),
            steps: LAND_STEPS.to_vec(),
            done: Vec::new(),
        });
        me.fill();
        me
    }

    /// New game's state for a debug report (F8 on a step; the dev server writes it as `newgame.json`): the code, step
    /// 1's land and step 2's layout with their keys, their height fields packed once (`debug::report::pack_lands`).
    #[inline(never)]
    pub fn report_part(&self) -> Option<String> {
        use client_logic::new_game_report::{Blobs, NewGameState, Part, Screen, new_game_report};
        let mut blobs = Blobs::default();
        let mut part = |key: &str, v: Result<serde_json::Value, serde_json::Error>| {
            let mut value = v
                .map_err(|e| {
                    web_sys::console::warn_1(&format!("[debug] new game part: {e}").into())
                })
                .ok()?;
            crate::debug::report::pack_lands(&mut value, &mut blobs);
            Some(Part {
                key: key.into(),
                value,
            })
        };
        // (The made land and the layout, as `newgame.json` has them.)
        let made = |d: &NeighbourhoodDraft, kept: bool| {
            serde_json::to_value(d).map(|d| serde_json::json!({ "draft": d, "waterKept": kept }))
        };
        let land = self.land.as_ref().and_then(|(d, k)| part(k, made(d, true)));
        // (Step 1's land as on screen, where shaping made it another.)
        let shown = (self.ui.step == Step::Land)
            .then(|| self.taken())
            .flatten()
            .filter(|(_, k, _)| self.land.as_ref().is_none_or(|l| &l.1 != k))
            .and_then(|(d, k, kept)| part(&k, made(&d, kept)));
        let layout = self.layout.as_ref().and_then(|l| {
            let v = (|| Ok(serde_json::json!({ "draft": serde_json::to_value(&l.draft)?,
                "proposal": serde_json::to_value(&l.proposal)?, "plan": serde_json::to_value(&l.plan)?,
                "edited": l.plan.is_some() })))();
            part(&l.key, v)
        });
        let screen = match self.ui.step {
            Step::Land => Screen::Land,
            Step::Streets => Screen::Streets,
            Step::Town => Screen::Town,
            Step::Household => Screen::Household,
            Step::Home => Screen::Home,
        };
        let state = NewGameState {
            screen,
            code: Some(self.code),
            land,
            site: self.site(),
            town_name: self.town_name.clone(),
            build_seed: self.build_seed,
            layout,
        };
        new_game_report(&state, blobs, shown)
    }

    /// New game, just opened, set as a report's `newgame.json` had it (`?debugReport=<name>`): at step 1 with its land,
    /// else at step 2 with its land and layout; nothing made again that came with it (later steps are made again from
    /// the keys). In place: a `NewGame` is large for the client's stack.
    #[inline(never)]
    pub fn restore(&mut self, text: &str) -> Result<(), String> {
        use client_logic::new_game_report::{Screen, read_new_game_report};
        fn read<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> Result<T, String> {
            serde_json::from_value(v).map_err(|e| e.to_string())
        }
        let (r, blobs) = read_new_game_report(text)?;
        let unpack = |v: &serde_json::Value| -> Result<serde_json::Value, String> {
            let mut v = v.clone();
            crate::debug::report::unpack_lands(&mut v, &blobs)?;
            Ok(v)
        };
        let land = match r.land {
            Some(p) => Some((read(unpack(&p.value)?["draft"].take())?, p.key)),
            None => None,
        };
        let layout = match r.layout {
            Some(p) => {
                let mut v = unpack(&p.value)?;
                Some(Layout {
                    draft: read(v["draft"].take())?,
                    proposal: read(v["proposal"].take())?,
                    // (Edits not yet settled into the plan, `pending`, are the plan as it stands.)
                    plan: match v["pending"].take() {
                        serde_json::Value::Null => read(v["plan"].take())?,
                        pending => Some(read(pending)?),
                    },
                    key: p.key,
                    preview: None,
                    shown: 0,
                    summary: Default::default(),
                })
            }
            None => None,
        };
        if let Some(code) = r.code {
            self.code = code;
        }
        self.build_seed = r.build_seed;
        self.ui.name = r
            .town_name
            .clone()
            .or_else(|| layout.as_ref().map(|l| l.draft.name.clone()))
            .unwrap_or_default();
        self.town_name = r.town_name;
        self.ui.step = if r.step == Screen::Land {
            Step::Land
        } else {
            Step::Streets
        };
        // (Its world came with it: no making panel, unless step 2's layout is still to be proposed.)
        if land.is_some() && (self.ui.step == Step::Land || layout.is_some()) {
            self.ui.making = None;
        }
        (self.land, self.layout) = (land, layout);
        self.set_site(r.site);
        self.fill();
        Ok(())
    }

    /// The town worker's answers and notes taken in; an option settled; the faces drawn. Whether another frame is
    /// wanted.
    pub fn tick(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        assets: &str,
    ) -> bool {
        let made = std::mem::take(&mut *self.made.borrow_mut());
        // (Filled again only when something it shows changed: a step's world made, the making panel, a face drawn.)
        let mut changed =
            !made.is_empty() || self.faces_filled != (self.faces.answered, self.faces.shading);
        for m in made {
            match m {
                Made::Data(Ok(data)) => {
                    self.content = Some(Rc::new(data.0.content.clone()));
                    self.data = Some(data);
                    if self.land.is_none() {
                        self.make_land();
                    } else if self.ui.step == Step::Streets && self.layout.is_none() {
                        // (A report's New game opened at step 2 before its layout was made.)
                        self.propose();
                    }
                }
                Made::Data(Err(why)) => {
                    web_sys::console::error_1(&format!("[setup] the game's data: {why}").into());
                    self.ui.making = Some(Making {
                        title: "The game's data could not be loaded".into(),
                        ..Making::default()
                    });
                }
                Made::Step(serial, s) if serial == self.newest.get() => {
                    if let Some(m) = &mut self.ui.making {
                        m.done.push(step_key(s));
                    }
                }
                Made::Step(..) => {}
                Made::Job(serial, answer) if serial == self.newest.get() => self.answered(*answer),
                Made::Job(..) => {}
            }
        }
        if self.ui.making.is_some() && self.making_from.is_none() {
            self.making_from = Some(now);
        }
        // (Steps 1 and 2's panel stays until the land is on the stage.)
        let wanted = match self.ui.step {
            Step::Land => self.land.as_ref().map(|l| l.1.clone()),
            Step::Streets => self.layout.as_ref().map(|l| l.stage_key()),
            _ => None,
        };
        if self.land_due && (wanted.is_none() || self.land_stage.view.shown() == wanted.as_deref())
        {
            self.land_due = false;
            self.made_all = true;
            if let Some(m) = &mut self.ui.making {
                m.done.extend(DRAWN_STEPS);
            }
            changed = true;
        }
        if self.land_stage.tick != self.land_tick {
            changed = true;
        }
        // (The mountain's ghost moves each step of a drag: taken alone, not with a whole fill.)
        if self.ui.shape.ghost != self.land_stage.ghost {
            self.ui.shape.ghost.clone_from(&self.land_stage.ghost);
            self.shown += 1;
        }
        // (Step 3's panel stays until the town is on the stage, or it could not be.)
        if self.stage_due
            && (self.stage.shown || self.stage_ask.is_none() && !self.stage.making_any())
        {
            self.stage_due = false;
            self.made_all = true;
            if let Some(m) = &mut self.ui.making {
                m.done.extend(DRAWN_STEPS);
                m.done.push("town");
            }
            changed = true;
        }
        if self.made_all && self.making_from.is_none_or(|from| now >= from + MAKING_MS) {
            (self.ui.making, self.making_from, self.made_all) = (None, None, false);
            changed = true;
        }
        if self.remake_at.is_some_and(|at| now >= at) {
            changed = true;
            match self.ui.step {
                Step::Land => self.make_land(),
                Step::Streets => self.propose(),
                _ => {}
            }
        }
        self.faces.warm = self.ui.step != Step::Land;
        let more = match &self.content {
            Some(content) => self
                .faces
                .tick(renderer, pipelines, assets, content, &self.wake),
            None => false,
        };
        if changed || self.faces_filled != (self.faces.answered, self.faces.shading) {
            self.fill();
        }
        let editing = self.editor_tick(now);
        more || editing || self.remake_at.is_some() || self.made_all
    }

    /// The steps as `window.__shell.setup` says them (bench builds): the step, the card looked at, the making panel's
    /// title, the asks heard so far.
    #[cfg(feature = "bench")]
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "step": format!("{:?}", self.ui.step), "focus": self.ui.focus, "ready": self.ui.ready,
            "making": self.ui.making.as_ref().map(|m| m.title.clone()), "heard": self.heard,
            "offers": self.ui.offers.len(), "faces": self.faces.answered, "stage": self.stage_said,
            "fills": { "count": self.fills.0, "ms": self.fills.1 },
            "creator": self.creation.as_ref().map(|c| serde_json::json!({ "household": c.household, "active": c.active,
                "tab": c.tab, "made": self.creator_made, "zoom": self.creator.zoom_target() })),
            "own": self.own.as_ref().map(|h| h.name.clone()), "chosen": self.chosen.map(home_key),
        })
    }

    /// The main town's high street (`__shell.setup.stage.centre`): the middle of the compact shop with flats over it
    /// with the most others within 50 m, else the middle of the main town's centre; ground x, z.
    #[cfg(feature = "bench")]
    fn centre_target(&mut self) -> Option<[f64; 2]> {
        let (draft, _) = self.world.as_ref()?;
        let world = self.stage.game()?.stage_world()?.clone();
        let over: Vec<[f64; 2]> = draft
            .slots
            .iter()
            .filter(|s| s.area.unwrap_or(0.0) == 0.0)
            .filter(|s| {
                matches!(
                    s.template.as_str(),
                    "shopTiny" | "cafeTiny" | "restaurantSmall"
                )
            })
            .filter(|s| s.upper.as_deref().is_some_and(|u| u.starts_with("over:")))
            .filter_map(|s| world.plots.get(s.index as usize))
            .map(|p| [p.x + p.w / 2.0, p.z + p.d / 2.0])
            .collect();
        let round = |q: &[f64; 2]| {
            over.iter()
                .filter(|o| (o[0] - q[0]).hypot(o[1] - q[1]) < 50.0)
                .count()
        };
        // (The first of the most, as `reduce` keeps it.)
        let best = over.iter().fold(None, |a: Option<&[f64; 2]>, q| match a {
            Some(b) if round(b) >= round(q) => Some(b),
            _ => Some(q),
        });
        if let Some(best) = best {
            return Some(*best);
        }
        let c = draft
            .open
            .as_ref()?
            .centre
            .as_ref()?
            .iter()
            .find(|c| c.area == 0.0)?;
        let n = c.poly.len().max(1) as f64;
        Some([
            c.poly.iter().map(|p| p[0]).sum::<f64>() / n,
            c.poly.iter().map(|p| p[1]).sum::<f64>() / n,
        ])
    }

    /// In the frame, before the screens: the faces the budgeter gave a slot; Creation's stage when it moved.
    pub fn draw(&mut self, frame: &mut Frame) {
        use client_render::preview::portraits::Stand;
        if std::mem::take(&mut self.creator_draws)
            && let Some(studio) = self.faces.studio()
        {
            studio.pose(frame.gpu, frame.now);
            if studio.head_top(CreatorStage::ROW).is_some() && self.creator.picture.is_some() {
                self.creator.draw(frame, studio);
            }
        }
        self.faces.draw(frame);
    }

    /// Input the screens did not take: Creation's stage's wheel and keys while it is open (the town behind it stays as
    /// it is), else the town stage's. Whether it was taken.
    pub fn event(&mut self, event: &client_web::events::Input) -> bool {
        use client_web::events::Input;
        if self.creation.is_none() {
            return self.stage_event(event);
        }
        match event {
            Input::Wheel { dy, delta_mode, .. } => self.creator.wheel(*dy, u32::from(*delta_mode)),
            Input::Key {
                down: true,
                key,
                editable: false,
                ..
            } => {
                self.creator.key(key);
            }
            _ => return false,
        }
        true
    }
}

/// The one camera across New game's steps, from whether the land stage was up last frame
/// and is now: (the land takes the town's camera, coming back up: back from step 3; the town takes the land's, while
/// the land is up and on the frame it goes).
fn camera_carry(was_up: bool, land_up: bool) -> (bool, bool) {
    (land_up && !was_up, land_up || was_up)
}

#[cfg(test)]
mod camera_tests {
    use super::camera_carry;

    #[test]
    fn the_camera_goes_with_the_stage_up() {
        // (Step 2, step 3 drawn, back to step 2, step 3 again: the land up, up, down, down, up, up, down.)
        let ups = [true, true, false, false, true, true, false];
        let mut was = false;
        let got: Vec<_> = ups
            .iter()
            .map(|&up| camera_carry(std::mem::replace(&mut was, up), up))
            .collect();
        let want = [
            (true, true),
            (false, true),
            (false, true),
            (false, false),
            (true, true),
            (false, true),
            (false, true),
        ];
        assert_eq!(got, want);
    }
}
