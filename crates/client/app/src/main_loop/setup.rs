//! New game's five steps in the page (U-07; today's `app.svelte.ts` New game state and the screens' scripts): the
//! world's code as chosen, step 1's land, step 2's layout, step 3's town (each made in the town worker, G-09), step
//! 4's people (`populate`) and offer, step 5's home, and Move in's request. The screens (`client_ui::screens::setup`)
//! show `NewGame::ui` and ask; `act` does what they asked, `tick` takes the town worker's answers in.
//!
//! A step keeps what it made with the key of what it was made from (`client_logic::new_game`): going back and on
//! again with nothing changed keeps it; a changed step before makes it again.

mod editor;
mod faces;
mod home;
#[cfg(feature = "bench")]
pub(crate) mod land_hooks;
mod land_stage;
mod land_view;
mod move_town;
mod stage;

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
#[cfg(feature = "bench")]
pub use land_stage::HOOKS as LAND_HOOKS;
pub use land_stage::LandStage;
#[cfg(feature = "bench")]
pub use land_stage::tool_named as land_tool_named;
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
    key: String,
    plan: Option<NeighbourhoodDraft>,
    preview: Option<client_base::protocol_world::WorldStructure>,
    /// How many times an edited layout was settled and its preview shown (U-07G).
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
/// Step 3's, as the TS's `CreateTown` lists them: the town worker's, then the town on the stage (its game's first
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
/// The making panel stays at least this long (ms): a land made at once does not flash it (the TS's stays while the land
/// is built in 3D, which takes longer).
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

/// A number 0..1 as the TS's `Math.random` gives it: from `?random=`'s seed as the tools seed the TS page (`seeded`:
/// `mulberry32(n ^ 0x9e3779b9)`), else the browser's.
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
    /// The household made in Creation (played when `play` is None), and Creation while it is open (U-07F).
    own: Option<HouseholdDraft>,
    creation: Option<Creation>,
    /// Creation's stage (R-20's, row 0 of the faces' studio): the look on it (its key), whether it draws this frame,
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
    /// The town editor of steps 2 and 3 (U-07D).
    pub te: editor::Part,
    /// Step 2's "Move the town" (U-07K).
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
        // (Bench builds: `?household=` the household made in Creation already, as the tools set the TS's
        // `app.household`, so both clients' Creation open on the same one.)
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
        // (The TS's `MadeLand` and `Layout`, as its `newgame.json` has them: either client opens the other's.)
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
                    // (The TS's edits not yet settled into its plan, `pending`, are the plan as it stands.)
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

    /// A job for the town worker, the one before it dropped: `title` and `steps` on the making panel meanwhile.
    fn ask(&mut self, job: TownJob, title: &str, steps: &[(&'static str, &'static str)]) {
        let Some(data) = self.data.clone() else {
            return;
        };
        let serial = self.newest.get() + 1;
        self.newest.set(serial);
        if let Some(w) = self.running.borrow_mut().take() {
            w.wake();
        }
        self.remake_at = None;
        self.ui.waiting = false;
        self.ui.ready = false;
        self.ui.making = Some(Making {
            title: title.into(),
            steps: steps.to_vec(),
            done: Vec::new(),
        });
        (self.making_from, self.made_all) = (None, false);
        let (made, wake, newest, running) = (
            self.made.clone(),
            self.wake.clone(),
            self.newest.clone(),
            self.running.clone(),
        );
        let title = title.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            let began = client_web::worker::now();
            let (noted, woken) = (made.clone(), wake.clone());
            let on_step = Box::new(move |s: WorldStep| {
                noted.borrow_mut().push(Made::Step(serial, s));
                woken();
            });
            let answer =
                unless_stale(data.1.ask(&job, Some(on_step)), serial, newest, running).await;
            if let Some(answer) = answer {
                // (The step's world made, from the ask to the answer: the town worker's job and its wait.)
                crate::debug::span("new game: make", began, || Some(title));
                made.borrow_mut().push(Made::Job(
                    serial,
                    Box::new(answer.map_err(|e| e.to_string())),
                ));
                wake();
            }
        });
    }

    /// Step 1's land for the code as it is now.
    fn make_land(&mut self) {
        let title = if self.land.is_some() {
            "Another land"
        } else {
            "A new land"
        };
        let job = TownJob::Land {
            world: word(self.code.kind),
            seed: self.code.seed,
            options: PartialWorldOptions::from(&options_of(&self.code)),
        };
        self.land = None;
        self.land_stage.drop_editor();
        self.ask(job, title, &LAND_STEPS);
    }

    /// Step 2's layout proposed on the land for the code as it is now.
    fn propose(&mut self) {
        let Some((land, land_key, water_kept)) = self.taken() else {
            return;
        };
        let site = self.site_on(&land_key);
        let job = TownJob::Layout(LayAsk {
            land,
            seed: self.code.town_seed.unwrap_or(self.code.seed),
            name: self.town_name.clone(),
            options: PartialWorldOptions::from(&options_of(&self.code)),
            site,
            water_kept,
        });
        let key = town_key(&land_key, &self.code, site);
        let title = if self.layout.is_some() {
            "Another layout"
        } else {
            "Laying out the streets"
        };
        self.layout = None;
        self.world = None;
        self.ask(job, title, &TOWN_STEPS);
        self.ui.name = self.town_name.clone().unwrap_or_default();
        // (The land's and the code's key as asked: kept with the answer.)
        self.pending_key = key;
    }

    /// Step 3's town built from the layout with the build seed.
    fn build(&mut self) {
        let Some(layout) = &self.layout else { return };
        let job = TownJob::Build {
            plan: layout_plan(&layout.like()).clone(),
            proposal: layout.proposal.clone(),
            seed: self.build_seed,
        };
        self.pending_key = world_key_of(&layout.like(), self.build_seed);
        let title = if self.world.is_some() {
            "Building it again"
        } else {
            "Building the town"
        };
        self.world = None;
        self.ask(job, title, &BUILD_STEPS);
    }

    /// Step 4's town lived in from the people's seed (`count` households, else as many as the first wave takes).
    fn populate(&mut self, count: Option<f64>) {
        let (Some(data), Some((world, key))) = (&self.data, &self.world) else {
            return;
        };
        let seed = people_seed_of(&self.code.code());
        let streams = people_streams(f64::from(seed));
        let mut bare = world.clone();
        bare.households.clear();
        if let Some(name) = &self.town_name {
            bare.name.clone_from(name);
        }
        let d = &data.0;
        let town = populate(
            &d.content,
            &d.palettes,
            &d.templates,
            &bare,
            count,
            People::Streams(&streams),
        );
        self.offer_page = 0;
        self.offer = offer_page(&town, &streams, 0);
        self.ui.focus = None;
        self.lived = Some((Arc::new(town), people_key(key, seed)));
    }

    /// Step 3's town on the stage: its game's town file asked for (the same town keeps the stage it has). Step 4's
    /// neighbours come in now, as the town file plays a household: the first offered, staying in its home, no homes
    /// filled (only the houses are seen).
    fn stage_town(&mut self) {
        let Some(key) = self.stage_key() else { return };
        if self.stage.is(&key) {
            return;
        }
        let seed = people_seed_of(&self.code.code());
        if self.lived.as_ref().map(|l| &l.1) != Some(&people_key(&key, seed)) {
            self.populate(None);
        }
        let Some(mut request) = self
            .offer
            .first()
            .copied()
            .and_then(|h| self.request_for(h))
        else {
            return;
        };
        request.fill = false;
        self.te.kept.stage_home = self.offer.first().and_then(|h| self.home_rect(*h));
        self.te.kept.stage_household = Some(request.household.clone());
        self.stage.making(&key);
        self.stage_ask = Some((key, request));
        self.stage_due = true;
        self.made_all = false;
        if let Some(m) = &mut self.ui.making {
            m.done.retain(|k| *k != "town");
        }
    }

    /// The stage's town file could not be made: no town on the stage (the steps go on without it).
    pub fn stage_failed(&mut self, key: &str, why: &str) {
        if self.stage.is(key) {
            web_sys::console::error_1(&format!("[setup] the stage's town: {why}").into());
            self.stage.clear();
        }
    }

    /// The stage is drawn: a town on it, in steps 3 to 5; the land, in steps 1 and 2.
    pub fn stage_up(&self) -> bool {
        self.town_up() || self.land_up()
    }

    fn town_up(&self) -> bool {
        // (While an edited town is made, the one before stays drawn: U-07D.)
        self.stage.drawn().is_some()
            && matches!(self.ui.step, Step::Town | Step::Household | Step::Home)
    }

    fn land_up(&self) -> bool {
        // (Step 3's town still being made: the layout's land stays drawn under the making panel, as the TS's overview
        // keeps step 2's picture till the town is built.)
        let making = self.ui.step == Step::Town && self.stage.drawn().is_none();
        (making || matches!(self.ui.step, Step::Land | Step::Streets)) && self.land_stage.up()
    }

    /// Input the screens did not take, to the stage up. Whether it took it.
    pub fn stage_event(&mut self, event: &client_web::events::Input) -> bool {
        if self.land_up() {
            // (Step 2's: "Move the town" in hand first, U-07K; else the town editor's tool in hand, U-07G.)
            if self.ui.step == Step::Streets {
                let now = client_web::worker::now();
                return self
                    .move_input(event, now)
                    .unwrap_or_else(|| self.stage_input(event));
            }
            self.land_stage.event(event)
        } else {
            // (The town editor's tool in hand first, U-07D.)
            self.town_up() && self.stage_input(event)
        }
    }

    /// The stage up drawn under the interface (`top`); false when none is.
    pub fn draw_stage(
        &mut self,
        frame: &mut Frame,
        top: Option<&mut dyn client_render::post::Top>,
    ) -> bool {
        if self.land_up() {
            return self.land_stage.draw_top(frame, top);
        }
        self.stage_view().is_some_and(|v| v.draw_top(frame, top))
    }

    /// A `__land` hook called (bench builds): answered by the land stage. Whether it was one.
    #[cfg(feature = "bench")]
    pub fn land_hook(
        &mut self,
        id: u32,
        name: &str,
        args: &str,
        link: &client_web::worker::Link,
    ) -> bool {
        self.land_stage.hook(id, name, args, link)
    }

    /// The land stage's share of the frame (steps 1 and 2): the step's land asked for (step 1's, else step 2's layout
    /// on it), Shape's editor surveyed, framed whole into the view beside the side panel.
    #[allow(clippy::too_many_arguments)]
    fn land_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        canvas: (f64, f64),
        frame: client_base::render_types::ShotFrame,
        reduced: bool,
        back: bool,
        link: &client_web::worker::Link,
    ) -> bool {
        let shown = match self.ui.step {
            Step::Land => self
                .land
                .as_ref()
                .zip(self.land_preview.as_ref())
                .map(|((_, k), w)| (k.clone(), w)),
            _ => self
                .layout
                .as_ref()
                .and_then(|l| Some((l.stage_key(), l.preview.as_ref()?))),
        };
        if let Some((key, world)) = shown {
            self.land_stage.view.show(&key, world);
        }
        let shaping = self.ui.step == Step::Land && self.ui.shape.on;
        if self.ui.step == Step::Land {
            // (The brush put down: its cursor goes with it. No town editor's zones on step 1's land.)
            if !shaping {
                self.land_stage.view.cursor(None);
            }
            self.land_stage.view.clear_editor();
        }
        self.land_stage.shaping = shaping;
        // (Under step 3's town being made, the layout's land without step 2's zones and ghosts, kept for a way back.)
        self.land_stage.view.hide_editor(self.ui.step == Step::Town);
        if shaping
            && self.ui.making.is_none()
            && let Some((draft, key)) = &self.land
        {
            self.land_stage.survey(key, draft);
        }
        let shading = self.faces.shading;
        let town = self.stage.rig().filter(|_| back).map(|r| &*r);
        let more = self.land_stage.frame(
            now, renderer, pipelines, canvas, frame, reduced, shading, town,
        );
        #[cfg(feature = "bench")]
        {
            self.land_stage.answer_waiting(link);
            self.stage_said = serde_json::json!({ "up": self.land_up(), "land": self.land_stage.view.shown(),
                "distance": self.land_stage.distance(), "busy": self.land_stage.view.busy() });
        }
        #[cfg(not(feature = "bench"))]
        let _ = link;
        more
    }

    /// The stage's game, while it is drawn.
    pub fn stage_view(&mut self) -> Option<&mut super::lot_view::LotView> {
        if self.town_up() {
            self.stage.view()
        } else {
            None
        }
    }

    /// The stage's share of the frame: its town's game made and framed (the household looked at in step 4 in the
    /// shot, else the whole land), into the view beside the side panel; a lot clicked in step 4 looks at its
    /// household's card. The canvas (CSS px and the interface's scale) and the picture's size; reduced motion, and the
    /// interface's text (the tags measured). Whether another frame is wanted.
    pub fn stage_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        link: &client_web::worker::Link,
        ((width, height, scale), render): ((f64, f64, f32), (u32, u32)),
        (reduced, text): (bool, &mut client_ui::text::Text),
    ) -> bool {
        if self.stage.failed() {
            web_sys::console::error_1(&"[setup] the stage's town could not start".into());
            self.stage.clear();
        }
        let s = f64::from(scale);
        (self.te.canvas, self.te.scale) = ((width, height), scale);
        let [l, t, r, b] = client_ui::screens::setup::stage_box(
            [(width / s) as f32, (height / s) as f32],
            self.ui.step,
        );
        // (In the picture's pixels, as the menus' rig frames its shots: the canvas may be drawn smaller, `Resolution`.)
        let k = f64::from(render.0) / width.max(1.0);
        let frame = client_base::render_types::ShotFrame {
            left: f64::from(l) * s * k,
            top: f64::from(t) * s * k,
            right: f64::from(r) * s * k,
            bottom: f64::from(b) * s * k,
        };
        let focus = match self.ui.step {
            Step::Household => self
                .ui
                .focus
                .as_ref()
                .and_then(|k| self.offer.iter().find(|h| home_key(**h) == *k))
                .map(|h| h.slot),
            // (A home chosen on the map or the list: the camera goes to it; a chip takes it back out.)
            Step::Home => self
                .chosen
                .or(self.play)
                .map(|h| h.slot)
                .filter(|_| self.home_close),
            // (A problem pressed in the editor's list: its lot.)
            Step::Town => self.te.glide,
            _ => None,
        };
        // (One camera across the steps, as the TS's one `menuScene` rig: the town's takes the land's pose and the
        // player's moves while the land is up and as the town comes up, step 3's town framed where step 2 left it.)
        let land_up = self.land_up();
        let (back, carry) =
            camera_carry(std::mem::replace(&mut self.land_was_up, land_up), land_up);
        // (How near the zoom comes in: `OVERVIEW_CLOSE` in steps 1 to 3, else `OVERVIEW_NEAREST`, as each step's
        // `TownStage` claims it. At a step's change the TS's last stage lets go of its claim before the next one claims
        // its own: a zoom nearer than `OVERVIEW_NEAREST` is pulled back out to it, here too.)
        let step = self.ui.step;
        let changed = self.camera_step.replace(step) != Some(step);
        let nearest = if matches!(step, Step::Land | Step::Streets | Step::Town) {
            OVERVIEW_CLOSE
        } else {
            OVERVIEW_NEAREST
        };
        let rig = if land_up {
            self.land_stage.view.rig.as_mut()
        } else {
            self.stage.view().and_then(|v| v.stage_rig())
        };
        if let Some(rig) = rig {
            if changed {
                rig.set_nearest(OVERVIEW_NEAREST);
            }
            if rig.nearest() != nearest {
                rig.set_nearest(nearest);
            }
        }
        if matches!(self.ui.step, Step::Land | Step::Streets) {
            if !self.ui.tags.is_empty() {
                self.ui.tags.clear();
                self.shown += 1;
            }
            return self.land_frame(
                now,
                renderer,
                pipelines,
                (width, height),
                frame,
                reduced,
                back,
                link,
            );
        }
        // (The layout's land under the town being made: `land_up`.)
        let mut more = self.ui.step == Step::Town
            && self.stage.drawn().is_none()
            && self.land_frame(
                now,
                renderer,
                pipelines,
                (width, height),
                frame.clone(),
                reduced,
                back,
                link,
            );
        #[cfg(feature = "bench")]
        let shot_box = [frame.left, frame.top, frame.right, frame.bottom].map(|v| v / k);
        let area = self.home_area.filter(|_| self.ui.step == Step::Home);
        let carry = self.land_stage.view.rig.as_ref().filter(|_| carry);
        more |= self
            .stage
            .frame(now, (width, height), frame, (focus, area), reduced, carry);
        #[cfg(feature = "bench")]
        {
            let centre = self.centre_target().and_then(|[x, z]| {
                let y = self.stage.game().map_or(0.0, |v| v.land_height(x, z));
                self.stage.project([x, y, z])
            });
            self.stage_said = serde_json::json!({
                "up": self.stage_up(), "box": shot_box, "distance": self.stage.distance(),
                "camera": self.stage.camera(),
                "centre": centre, "hover": self.stage.hover,
                "remade": self.stage.drawn().map(|v| v.remade()),
                "handed": self.stage.drawn().map(|v| v.lot_handed()),
                "drawn": self.stage.drawn().map(|v| v.stage_drawn().0),
                "drawnAt": self.stage.drawn().map(|v| v.stage_drawn().1),
            });
        }
        let lots = self.stage_lots();
        if let Some(view) = self.stage.view() {
            view.stage_lots(lots);
        }
        if let Some(view) = self.stage.game() {
            more |= view.frame(now, renderer, pipelines, (None, None), link);
        }
        // The tags laid out over the town as now framed (in interface px for the screens).
        let tags = if self.stage_up() {
            let order = |kind: &str| TAG_ORDER.iter().position(|k| *k == kind).unwrap_or(3) as f64;
            // (None while a tool of the editor's is in hand, as `TownStage`'s.)
            let hand = self.te.tool_in_hand();
            let selected = match self.ui.step {
                Step::Home => self.chosen.or(self.play).map(|h| h.slot),
                _ => focus,
            };
            // (The step's own tags, and the hovered and chosen lots' if they have one of their own.)
            let hover = self.stage.hover;
            let mut shown: Vec<&Label> = self.labels.iter().collect();
            for plot in [selected, hover].into_iter().flatten() {
                if !shown.iter().any(|l| l.plot == plot)
                    && let Some(l) = self.lot_labels.get(&plot)
                {
                    shown.push(l);
                }
            }
            let labels: Vec<(usize, f64, bool, &str, &str)> = shown
                .iter()
                .filter(|_| !hand)
                .map(|l| {
                    let (title, sub) = (l.title.as_str(), l.sub.as_str());
                    (l.plot, order(l.kind), l.kind == "home", title, sub)
                })
                .collect();
            let blocks: Vec<[f64; 4]> = self
                .ui
                .blocks
                .iter()
                .map(|b| b.map(|v| f64::from(v) * s))
                .collect();
            // (Measured in interface px; the scene lays out in CSS px times `k`.)
            let mut measure = |title: &str, sub: &str| {
                client_ui::screens::setup::tag_size(text, title, sub).map(|v| f64::from(v) * s)
            };
            self.stage
                .tags(&labels, selected, &blocks, k, &mut measure)
                .into_iter()
                .filter_map(|(plot, at, edge)| {
                    let l = shown.iter().find(|l| l.plot == plot)?;
                    Some(client_ui::screens::setup::StageTag {
                        plot,
                        title: l.title.clone(),
                        sub: l.sub.clone(),
                        kind: l.kind,
                        at: [(at[0] / s) as f32, (at[1] / s) as f32],
                        selected: Some(plot) == selected,
                        hover: Some(plot) == hover,
                        edge,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        if tags != self.ui.tags {
            self.ui.tags = tags;
            self.shown += 1;
            more = true;
        }
        if let Some(clicked) = self.stage.clicked.take() {
            match self.ui.step {
                Step::Household => {
                    let offered = |p: usize| {
                        self.offer
                            .iter()
                            .find(|h| h.slot == p)
                            .map(|h| home_key(*h))
                    };
                    self.ui.focus = clicked.and_then(offered);
                }
                // (A home on the lot chosen and the camera in to it; empty ground, or a lot with none: back out.)
                Step::Home => {
                    let was = self.chosen;
                    self.home_close = match clicked {
                        Some(slot) => {
                            self.click_home(slot);
                            self.chosen.or(self.play).is_some_and(|h| h.slot == slot)
                                || self.chosen != was
                        }
                        None => false,
                    };
                }
                Step::Town => {
                    self.te.glide = None;
                    self.editor_clicked(clicked);
                }
                _ => {}
            }
            self.fill();
            more = true;
        }
        more
    }

    /// What the player asked for, done.
    pub fn act(&mut self, now: f64, link: &client_web::worker::Link) -> Option<NewGameRequest> {
        // (Bench builds: `window.__townEditor`, answered by `editor_hook`.)
        #[cfg(feature = "bench")]
        if !std::mem::replace(&mut self.te.hooked, true) {
            link.to_shell(&client_web::worker::ToShell::Hooks(
                [
                    "draft",
                    "settling",
                    "state",
                    "bench",
                    "hover",
                    "startFrames",
                    "stopFrames",
                ]
                .map(|m| format!("__townEditor.{m}"))
                .to_vec(),
            ));
        }
        self.editor_act();
        // (An editor tool taken up puts "Move the town" down.)
        if self.ui.moving && self.te.tool_in_hand() {
            self.put_down();
        }
        let mut request = None;
        let asks = std::mem::take(&mut self.ui.asks);
        if asks.is_empty() {
            return None;
        }
        // (A tag or a row of step 5's list under the pointer changes only the stage's hover: nothing to fill.)
        let fill = asks
            .iter()
            .any(|a| !matches!(a, Ask::TagHover(_) | Ask::HomeHover(_)));
        for ask in asks {
            #[cfg(feature = "bench")]
            self.heard.push(format!("{ask:?}"));
            match ask {
                Ask::Menu => {}
                Ask::Place(i) => {
                    if let Some(kind) = WORLD_KINDS.get(i) {
                        self.code = start_code(*kind, roll(), &PartialWorldOptions::default());
                        self.make_land();
                    }
                }
                Ask::Choose(key @ ("town" | "villages"), i) if self.ui.step == Step::Streets => {
                    self.choose_town(key, i, now)
                }
                Ask::Choose(key, i) => self.choose(key, i, now),
                Ask::Code(text) => match code_from(text.trim(), self.code) {
                    Some(next) if write_code(&next.code()) != write_code(&self.code.code()) => {
                        let same_land =
                            land_key(&next.code(), None) == land_key(&self.code.code(), None);
                        self.code = next;
                        if !same_land {
                            self.make_land();
                        }
                    }
                    Some(_) => {}
                    None => self.ui.bad = !text.trim().is_empty(),
                },
                Ask::Another => {
                    self.code = with_seed(self.code, roll());
                    self.make_land();
                }
                Ask::Copy => link.to_shell(&client_web::worker::ToShell::ClipboardWrite(
                    write_code(&self.code.code()),
                )),
                Ask::TownName(name) => {
                    self.town_name = Some(name.trim().to_string()).filter(|n| !n.is_empty())
                }
                Ask::RollName => {
                    if let Some(content) = &self.content {
                        let spec = spec_of(
                            self.code.kind,
                            &PartialWorldOptions::from(&options_of(&self.code)),
                        );
                        let name = world_name(content, &spec.names, &mut random);
                        self.ui.name.clone_from(&name);
                        self.town_name = Some(name);
                    }
                }
                Ask::ProposeAgain => self.unless_edited(
                    "Another layout",
                    "Propose again",
                    move_town::Pending::ProposeAgain,
                    now,
                ),
                Ask::MoveTown => self.toggle_move(),
                Ask::Answer(yes) => self.answer(yes, now),
                Ask::BuildAgain => {
                    self.build_seed = roll();
                    self.build();
                }
                Ask::Next => {
                    if !matches!(self.ui.step, Step::Streets | Step::Town)
                        || self.editor_may_go_on()
                    {
                        self.next();
                    }
                }
                // (Back from a household made in Creation's home: Creation again.)
                Ask::Back if self.ui.step == Step::Home && self.play.is_none() => {
                    self.ui.step = Step::Household;
                    self.create();
                }
                Ask::Back => self.back(),
                Ask::ShowOthers => {
                    if let Some((town, _)) = &self.lived {
                        self.offer_page += 1;
                        let streams = people_streams(f64::from(people_seed_of(&self.code.code())));
                        self.offer = offer_page(town, &streams, self.offer_page);
                        self.ui.focus = None;
                    }
                }
                Ask::NewNeighbours => {
                    self.code.people_seed = Some(roll());
                    self.populate(None);
                }
                Ask::Neighbours(n) => self.populate(Some(n as f64)),
                Ask::Look(key) => {
                    self.ui.focus = if self.ui.focus.as_ref() == Some(&key) {
                        None
                    } else {
                        Some(key)
                    }
                }
                Ask::Play(key) => {
                    self.play = self.offer.iter().copied().find(|h| home_key(*h) == key);
                    self.chosen = None;
                    self.empty_lot = false;
                    if self.play.is_some() {
                        self.open_home();
                    }
                }
                Ask::Home(key) => {
                    self.choose_home(&key);
                    self.home_close = true;
                }
                Ask::Shot(area) => {
                    (self.home_area, self.home_close) = (area, false);
                    self.stage.reframe();
                }
                Ask::LitAll(all) => self.lit_all = all,
                Ask::EmptyLot(empty) => self.empty_lot = empty,
                Ask::Garden(i) => self.garden(i),
                Ask::HomesOpen(open) => self.ui.homes_open = Some(open),
                Ask::HomeHover(plot) => self.stage.tag_hover(plot),
                Ask::Tag(plot) => self.stage.clicked = Some(Some(plot)),
                Ask::TagHover(plot) => self.stage.tag_hover(plot),
                Ask::Mode(i) => {
                    self.mode = if i == 1 {
                        GameKind::Creative
                    } else {
                        GameKind::Living
                    }
                }
                Ask::Lifespan(i) => {
                    self.lifespan = [
                        Lifespan::Off,
                        Lifespan::Short,
                        Lifespan::Normal,
                        Lifespan::Long,
                    ][i.min(3)];
                }
                Ask::MoveIn => request = self.request(),
                Ask::Shape(on) => {
                    self.ui.shape.on = on;
                    if !on {
                        self.land_stage.cancel();
                        self.land_stage.view.cursor(None);
                    }
                }
                Ask::Brush(brush) => self.land_stage.brush = brush,
                Ask::LandUndo => self.land_stage.undo(),
                Ask::LandRedo => self.land_stage.redo(),
                Ask::LandReset => self.land_stage.reset(),
                Ask::Create => self.create(),
                Ask::ChooseOwn => self.choose_own(),
                Ask::Edit(edit) => {
                    if let (Some(c), Some(data)) = (&mut self.creation, &self.data) {
                        let said = c.apply(edit, &data.0.content, &data.0.palettes, &mut random);
                        if said.face {
                            self.creator.zoom_to(1.0);
                        }
                        if said.hear {
                            self.hear_sample();
                        }
                    }
                }
                Ask::CreatorBack => {
                    if let Some(c) = self.creation.take() {
                        self.own = Some(c.household);
                    }
                    self.stage.create = false;
                }
                Ask::CreatorNext => {
                    if let (Some(c), Some(data)) = (&mut self.creation, &self.data)
                        && c.next(&data.0.content)
                    {
                        self.own = self.creation.take().map(|c| c.household);
                        self.stage.create = false;
                        self.choose_own();
                    }
                }
                Ask::Zoom(z) => self.creator.zoom_to(z),
                Ask::Hear => self.hear_sample(),
            }
        }
        if fill {
            self.fill();
        }
        request
    }

    /// An option of the land's (size, hills, woods) or the town's (town, villages): its world made again once the
    /// options have stood a moment.
    fn choose(&mut self, key: &str, i: usize, now: f64) {
        let field = |k: &str| {
            OPTION_FIELDS
                .iter()
                .find(|f| f.key.name() == k)
                .map(|f| f.choices)
        };
        let choices = if key == "size" {
            Some(SIZE_FIELD.choices)
        } else {
            field(key)
        };
        let Some(v) = choices.and_then(|c| c.get(i)).map(|c| c.value) else {
            return;
        };
        let c = &mut self.code;
        match key {
            "size" => {
                c.size = value(v).unwrap_or(c.size);
                *c = fitted(*c);
            }
            "hills" => c.hills = value(v).unwrap_or(c.hills),
            "woods" => c.woods = value(v).unwrap_or(c.woods),
            "town" => {
                c.town = value(v).unwrap_or(c.town);
                *c = fitted(*c);
            }
            "villages" => {
                c.villages = value(v).unwrap_or(c.villages);
                *c = fitted(*c);
            }
            _ => return,
        }
        self.remake_at = Some(now + SETTLE_MS);
        self.ui.waiting = true;
    }

    /// The way on: the next step, its world made unless the one made for it is still the one (its key).
    fn next(&mut self) {
        self.leave_step();
        match self.ui.step {
            Step::Land => {
                self.land_stage.cancel();
                self.ui.step = Step::Streets;
                let key = self
                    .taken()
                    .map(|(_, k, _)| town_key(&k, &self.code, self.site_on(&k)));
                if self.layout.as_ref().map(|l| &l.key) != key.as_ref() {
                    self.propose();
                }
            }
            Step::Streets => {
                self.ui.step = Step::Town;
                let key = self
                    .layout
                    .as_ref()
                    .map(|l| world_key_of(&l.like(), self.build_seed));
                if self.world.as_ref().map(|w| &w.1) != key.as_ref() {
                    self.build();
                } else {
                    self.stage_town();
                }
            }
            Step::Town => {
                self.ui.step = Step::Household;
                let seed = people_seed_of(&self.code.code());
                let key = self.world.as_ref().map(|(_, k)| people_key(k, seed));
                if self.lived.as_ref().map(|l| &l.1) != key.as_ref() {
                    self.populate(None);
                }
            }
            Step::Household | Step::Home => {}
        }
    }

    /// Step 2's question and "Move the town" let go (another step).
    fn leave_step(&mut self) {
        self.answer(false, 0.0);
        self.put_down();
    }

    fn back(&mut self) {
        self.leave_step();
        self.ui.step = match self.ui.step {
            Step::Land | Step::Streets => Step::Land,
            Step::Town => Step::Streets,
            Step::Household => Step::Town,
            Step::Home => Step::Household,
        };
    }

    /// Move in's request: the household played staying in its home (`host::default_request`'s choice, with the
    /// player's game mode and lifespan).
    fn request(&self) -> Option<NewGameRequest> {
        let Some(own) = self.play else {
            // (A household made in Creation: into the home chosen for it.)
            let (town, _) = self.lived.as_ref()?;
            return Some(move_in_request(&MoveIn {
                town: town.clone(),
                home: self.chosen?,
                household: self.own.clone()?,
                from: None,
                empty_lot: self.empty_lot,
                mode: self.mode,
                lifespan: self.lifespan,
                people_seed: Some(people_seed_of(&self.code.code())),
            }));
        };
        self.request_to(own, self.chosen.unwrap_or(own))
    }

    /// Creation opened on the household made there before (else a new one of two), named unlike the town's.
    fn create(&mut self) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let avoid = town
            .households
            .iter()
            .map(|h| h.household.name.clone())
            .collect();
        let (content, palettes) = (&data.0.content, &data.0.palettes);
        let c = Creation::new(
            content,
            palettes,
            self.own.clone(),
            avoid,
            true,
            &mut random,
        );
        self.creation = Some(c);
        self.ui.focus = None;
        self.stage.create = true;
        self.creator = CreatorStage::default();
        self.creator_look.clear();
        self.creator_built = false;
        // (The icons the editor shows: traits, perks, the genders', the stage's and the voice's.)
        self.icons = content
            .traits
            .iter()
            .map(|t| t.icon.clone())
            .chain(content.perks.iter().map(|p| p.icon.clone()))
            .chain(
                content
                    .genders
                    .iter()
                    .map(|g| format!("icon.gender.{}", g.id)),
            )
            .chain(["icon.ui.body", "icon.ui.face", "icon.ui.undo"].map(String::from))
            .collect();
    }

    /// The household made in Creation, on to step 5: the home chosen last time if it is still for sale, else the one it
    /// can afford nearest the main town's middle (`ChooseHome`'s `onMount`).
    fn choose_own(&mut self) {
        let (Some(own), Some(data), Some((town, _))) = (&self.own, &self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let vacant: Vec<_> = home_offers(content, t, town)
            .into_iter()
            .filter(|o| !client_logic::homes::lived_in(town, o.home))
            .collect();
        let jobs: Vec<client_worldgen::wealth::Member> = own
            .members
            .iter()
            .map(|m| client_worldgen::wealth::Member {
                age: m.age,
                job: m.job.as_ref(),
            })
            .collect();
        let savings = client_worldgen::wealth::savings_of(content, &jobs);
        let creative = self.mode == GameKind::Creative;
        if !self
            .chosen
            .is_some_and(|c| vacant.iter().any(|o| o.home == c))
        {
            let (cx, cz) = match town.open.as_ref().and_then(|o| o.areas.first()) {
                Some(a) => (a.x + a.w / 2.0, a.z + a.d / 2.0),
                None => (town.width / 2.0, town.depth / 2.0),
            };
            let near = |o: &client_logic::homes::HomeOffer| {
                (if o.lot.area.unwrap_or(0.0) == 0.0 {
                    0.0
                } else {
                    1e6
                }) + (o.lot.x - cx).hypot(o.lot.z - cz)
            };
            self.chosen = vacant
                .iter()
                .filter(|o| creative || o.price <= savings)
                .min_by(|p, q| {
                    near(p)
                        .total_cmp(&near(q))
                        .then(p.price.total_cmp(&q.price))
                })
                .map(|o| o.home);
        }
        self.play = None;
        self.ui.focus = None;
        self.open_home();
    }

    /// Step 5 opened (`ChooseHome` mounted): on the whole world, the homes within their savings lit.
    fn open_home(&mut self) {
        self.ui.step = Step::Home;
        (self.home_area, self.home_close, self.lit_all) = (None, false, false);
        self.ui.homes_open = None;
    }

    /// Step 5: the chosen house's garden made size `i` (`GARDEN_SIZES`; `withGarden`: its lot cut again round the same
    /// house, the lots along the street moved), unless it does not fit.
    fn garden(&mut self, i: usize) {
        let (Some(data), Some((town, key)), Some(home)) = (&self.data, &self.lived, self.chosen)
        else {
            return;
        };
        let Some(&size) = client_worldgen::housegen_types::GARDEN_SIZES.get(i) else {
            return;
        };
        let next = client_worldgen::town::with_garden(&data.0.templates, town, home.slot, size);
        if next != **town {
            self.lived = Some((Arc::new(next), key.clone()));
        }
    }

    /// The stage's lots laid otherwise than the town it was made of (U-07R; `ChooseHome`'s `homeTown` and `withGarden`
    /// shown, `menuScene.show`): in steps 4 and 5 a garden cut to another size, and in step 5 the chosen house's lot
    /// left empty to build on, or laid as the player's (their car in its drive: U-07S, lived in or not: U-08B). Each laid
    /// alone (`preview_world` of that lot) once.
    fn stage_lots(&mut self) -> Vec<super::lot_view::overview::StageLot> {
        use client_worldgen::town::EMPTY_LOT;
        let (Some(data), Some((base, _)), Some((town, key))) =
            (&self.data, &self.world, &self.lived)
        else {
            return Vec::new();
        };
        if !matches!(self.ui.step, Step::Household | Step::Home) {
            return Vec::new();
        }
        if self.laid.0 != *key {
            self.laid = (key.clone(), Default::default());
        }
        let empty = self
            .chosen
            .filter(|h| self.ui.step == Step::Home && self.empty_lot && h.flat.is_none());
        // (Step 5's home, as `ChooseHome` shows its town with the home's slot the player's: the player's car always
        // parked in its drive, an empty house's (which the simulation's town has not) and a lived-in one's alike.)
        let player = match self.ui.step {
            Step::Home => self.chosen.or(self.play).filter(|h| h.flat.is_none()),
            _ => None,
        }
        .map(|h| h.slot);
        let mut out = Vec::new();
        for (i, s) in town.slots.iter().enumerate() {
            let template = match empty {
                Some(h) if h.slot == i => EMPTY_LOT,
                _ => s.template.as_str(),
            };
            let mine = player == Some(i);
            if !mine
                && base
                    .slots
                    .get(i)
                    .is_some_and(|b| b.template == template && b.x == s.x && b.z == s.z)
            {
                continue;
            }
            let lot = self
                .laid
                .1
                .entry((i, template.to_string(), s.x.to_bits(), s.z.to_bits(), mine))
                .or_insert_with(|| {
                    let mut alone = NeighbourhoodDraft {
                        slots: vec![PlotSlot {
                            template: template.to_string(),
                            ..s.clone()
                        }],
                        households: Vec::new(),
                        ..(**town).clone()
                    };
                    alone.households.extend(
                        town.households
                            .iter()
                            .filter(|h| h.slot as usize == i)
                            .cloned(),
                    );
                    let laid = client_worldgen::town_preview::preview_world(
                        &data.0.content,
                        &data.0.templates,
                        &alone,
                        // (The layout keys a slot by its own `index`, kept by the lot laid alone.)
                        mine.then_some(s.index as usize),
                    );
                    (i, Rc::new(laid))
                });
            out.push(lot.clone());
        }
        out
    }

    /// A sample line in the member's own voice at their age (a baby's as the child they'll be): asked of the shell.
    fn hear_sample(&mut self) {
        let Some(c) = &self.creation else { return };
        let (Some(data), sim) = (&self.data, c.sim()) else {
            return;
        };
        let stage = client_logic::creator::voice_stage(&data.0.content, sim.age);
        let params = client_base::voices::voice_for(
            0.0,
            Some(&sim.gender),
            stage.as_deref(),
            sim.appearance.voice.as_ref(),
        );
        let name = sim.name.trim();
        let text = if name.is_empty() {
            "Hi! This is how I sound.".to_string()
        } else {
            format!("Hi, I'm {name}! This is how I sound.")
        };
        self.hear = Some((text, params));
    }

    /// Move in's request for the household of `home` staying in it.
    fn request_for(&self, home: HomeRef) -> Option<NewGameRequest> {
        self.request_to(home, home)
    }

    /// Step 5's home chosen by its key (`HomeRow::key`; their own: they stay).
    fn choose_home(&mut self, key: &str) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let own = self.play;
        let homes = home_offers(&data.0.content, &data.0.templates, town);
        if let Some(h) = homes.iter().find(|h| h.key == key)
            && (Some(h.home) == own || !client_logic::homes::lived_in(town, h.home))
        {
            self.chosen = (Some(h.home) != own).then_some(h.home);
        }
    }

    /// Step 5: a click on lot `slot` of the stage chooses a home there (`home_on_lot`: the one chosen, their own, else
    /// the cheapest they can afford, else the cheapest).
    fn click_home(&mut self, slot: usize) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let from = self.play;
        let household = match from {
            Some(own) => town
                .households
                .iter()
                .find(|h| h.slot as usize == own.slot && h.flat.map(|f| f as usize) == own.flat)
                .map(|h| &h.household),
            None => self.own.as_ref(),
        };
        let Some(household) = household else { return };
        let jobs: Vec<client_worldgen::wealth::Member> = household
            .members
            .iter()
            .map(|m| client_worldgen::wealth::Member {
                age: m.age,
                job: m.job.as_ref(),
            })
            .collect();
        let savings = client_worldgen::wealth::savings_of(content, &jobs);
        let creative = self.mode == GameKind::Creative;
        let choosable: Vec<_> = home_offers(content, t, town)
            .into_iter()
            .filter(|o| Some(o.home) == from || !client_logic::homes::lived_in(town, o.home))
            .collect();
        let dear = |o: &client_logic::homes::HomeOffer| {
            !creative && Some(o.home) != from && o.price > savings
        };
        let chosen = self.chosen.or(from);
        if let Some(o) = client_logic::homes::home_on_lot(&choosable, slot, chosen, from, &dear) {
            self.chosen = (Some(o.home) != from).then_some(o.home);
        }
    }

    /// Move in's request for the household of `from` moving to `home` (the same: staying in it).
    fn request_to(&self, from: HomeRef, home: HomeRef) -> Option<NewGameRequest> {
        let (town, _) = self.lived.as_ref()?;
        let household = town
            .households
            .iter()
            .find(|h| h.slot as usize == from.slot && h.flat.map(|f| f as usize) == from.flat)?;
        Some(move_in_request(&MoveIn {
            town: town.clone(),
            home,
            household: household.household.clone(),
            from: Some(from),
            // (Staying in their own home, as it is; a flat is never an empty lot: `move_in_request`.)
            empty_lot: self.empty_lot && home != from,
            mode: self.mode,
            lifespan: self.lifespan,
            people_seed: Some(people_seed_of(&self.code.code())),
        }))
    }

    /// Step 1's land as Next takes it on (`taken`): as shaped (`apply_land`: in its town file, the water walked round,
    /// the zones) with its key, and whether the water is as generated (else the town laid on it finds its own bridges).
    fn taken(&self) -> Option<(NeighbourhoodDraft, String, bool)> {
        let (draft, key) = self.land.as_ref()?;
        let shaping = &self.land_stage;
        let Some(e) = shaping
            .editor
            .as_ref()
            .filter(|e| e.land.edited && shaping.editor_of.as_deref() == Some(key))
        else {
            return Some((draft.clone(), key.clone(), true));
        };
        let chosen = client_worldgen::land_edit::apply_land(draft, e);
        let key = land_key(
            &self.code.code(),
            chosen
                .open
                .as_ref()
                .and_then(|o| o.land.as_ref())
                .filter(|l| l.edited),
        );
        Some((chosen, key, !e.changed().water))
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

    /// The main town's high street (`create.mjs` `closeTo('centre')`): the middle of the compact shop with flats over it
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

    /// Creation as the screen shows it, and the household made there as step 4's own card shows it.
    fn fill_creator(&mut self) {
        let Some(data) = &self.data else { return };
        let (content, palettes) = (&data.0.content, &data.0.palettes);
        let faces = &mut self.faces;
        let mut face_of = |m: &client_base::household_types::SimDraft| {
            let appearance =
                client_worldgen::household::look_at_age(content, palettes, &m.appearance, m.age);
            faces.uv(client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            })
        };
        self.ui.own = self.own.as_ref().map(|h| Offer {
            key: "own".into(),
            name: h.name.clone(),
            members: h
                .members
                .iter()
                .map(|m| Member {
                    name: m.name.clone(),
                    who: format!("{}, {}", m.name, m.age),
                    face: face_of(m),
                    ..Member::default()
                })
                .collect(),
            ..Offer::default()
        });
        let Some(c) = &self.creation else {
            self.ui.creator = None;
            return;
        };
        let sim = c.sim();
        let wardrobe = self.faces.wardrobe(&sim.gender);
        let (bottoms, shoes) = (
            self.faces.palette("palette.bottoms"),
            self.faces.palette("palette.shoes"),
        );
        let view = c.view(
            content,
            palettes,
            wardrobe.as_ref(),
            [&bottoms, &shoes],
            &content.economy.currency,
        );
        let mut face_of = |m: &client_base::household_types::SimDraft| {
            let appearance =
                client_worldgen::household::look_at_age(content, palettes, &m.appearance, m.age);
            self.faces.uv(client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            })
        };
        let faces = c.household.members.iter().map(&mut face_of).collect();
        let (hearing, state, progress, error) = super::lot_view::saying();
        let name = sim.name.trim();
        let voices_on = self.voices_on;
        let kept = self.ui.creator.take().unwrap_or_default();
        self.ui.creator = Some(Creator {
            hear: if hearing {
                if state == "ready" {
                    "One moment…".into()
                } else {
                    "Loading the voice…".into()
                }
            } else {
                format!("Hear {}", if name.is_empty() { "it" } else { name })
            },
            hearing,
            voice_note: client_logic::creator::voice_note(
                state,
                progress,
                &error,
                voices_on,
                super::lot_view::voice_download_mb(),
                view.grown_voice,
            ),
            view,
            faces,
            staged: self.creator_made > 0,
            face_framed: self.creator.zoom_target() >= 0.5,
            ..kept
        });
    }

    /// Creation's stage before the frame: the member edited on row 0 of the faces' studio, the drag across the stage
    /// turning them, framed for the box the screen laid out (interface px times `scale`, `ratio` device px each).
    /// Whether another frame is wanted.
    pub fn creator_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        scale: f64,
        ratio: f64,
    ) -> bool {
        let Some(c) = &self.creation else {
            self.faces.keep = false;
            return false;
        };
        self.faces.keep = true;
        let Some(data) = &self.data else { return false };
        let sim = c.sim();
        let appearance = client_worldgen::household::look_at_age(
            &data.0.content,
            &data.0.palettes,
            &sim.appearance,
            sim.age,
        );
        let look = client_render::preview::portraits::Look {
            gender: sim.gender.clone(),
            appearance,
            id: None,
        };
        let key = client_render::preview::portraits::look_key(&look, self.faces.shading);
        let ui = self.ui.creator.as_ref();
        let (rect, drag, double) = (
            ui.and_then(|u| u.stage),
            ui.and_then(|u| u.drag),
            ui.is_some_and(|u| u.double),
        );
        let Some(studio) = self.faces.studio() else {
            return true;
        };
        use client_render::preview::portraits::{Row, Stand};
        if key != self.creator_look {
            self.creator_look = key;
            studio.set_rows(vec![(
                CreatorStage::ROW,
                Some(Row {
                    close_up: true,
                    ..Row::standing(look, 0.0)
                }),
            )]);
            self.creator.touch();
        }
        let stage = &mut self.creator;
        // (The screen's drag, as the stage's pointer: down, moves, up.)
        match (self.creator_drag, drag) {
            (None, Some(d)) => {
                stage.pointer_down(1, 0.0, now);
                stage.pointer_move(1, f64::from(d[0]), now);
            }
            (Some(_), Some(d)) => stage.pointer_move(1, f64::from(d[0]), now),
            (Some(_), None) => stage.pointer_up(1, now),
            (None, None) => {}
        }
        self.creator_drag = drag;
        if double {
            stage.double();
        }
        if let Some([_, _, w, h]) = rect {
            stage.resize(f64::from(w) * scale, f64::from(h) * scale, ratio);
        }
        // (The member built on the row and posed once: drawn again, framed for their height.)
        let built = studio.head_top(CreatorStage::ROW).is_some();
        if built != self.creator_built {
            self.creator_built = built;
            stage.touch();
        }
        let (yaw, draws) = stage.direct(now, studio.head_top(CreatorStage::ROW));
        studio.viewer = Some(stage.viewer());
        if let Some(Some(r)) = studio.rows.get_mut(CreatorStage::ROW) {
            r.yaw = yaw;
        }
        // (Posed while the row is built, so it stands there; drawn only once it does.)
        if !built {
            self.creator_draws = true;
            return true;
        }
        if draws && rect.is_some() {
            let made = stage.picture.as_ref().map(|p| p.texture.size());
            client_render::preview::stage::Target::sized(
                &mut stage.picture,
                &renderer.gpu,
                stage.size,
            );
            if stage.picture.as_ref().map(|p| p.texture.size()) != made {
                self.creator_made += 1;
                self.fill();
            }
            self.creator_draws = true;
            renderer.gate.interface_changed();
        }
        // (The stage's hint fading: the screens built again each frame until it is gone.)
        let hint = self
            .ui
            .creator
            .as_ref()
            .and_then(|c| c.shown_at)
            .is_some_and(|at| now - at < 5100.0);
        if hint {
            self.shown += 1;
        }
        draws || hint
    }

    /// The stage's picture (the painter's `CREATOR_IMAGE`), once made.
    pub fn creator_view(&self) -> Option<&client_render::device::wgpu::TextureView> {
        self.creator.picture.as_ref().map(|p| &p.view)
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

    /// The newest job's answer, kept as its step's world.
    fn answered(&mut self, answer: Result<TownResult, String>) {
        self.made_all = true;
        if let Some(m) = &mut self.ui.making {
            // (The land's own parts tick off once it is on the stage.)
            m.done = m
                .steps
                .iter()
                .map(|(k, _)| *k)
                .filter(|k| !DRAWN_STEPS.contains(k))
                .collect();
        }
        let key = std::mem::take(&mut self.pending_key);
        match answer {
            Ok(TownResult::Land { draft, preview }) => {
                // (Another land: surveyed again for the brushes; the panel stays until it is on the stage.)
                self.land_stage.drop_editor();
                self.land_preview = Some(preview);
                (self.land_due, self.made_all) = (true, false);
                let k = land_key(
                    &self.code.code(),
                    draft
                        .open
                        .as_ref()
                        .and_then(|o| o.land.as_ref())
                        .filter(|l| l.edited),
                );
                self.land = Some((draft, k));
            }
            Ok(TownResult::Layout { proposal, town }) => {
                if self.town_name.is_none() {
                    self.ui.name.clone_from(&town.draft.name);
                }
                self.layout = Some(Layout {
                    draft: town.draft,
                    proposal,
                    key,
                    plan: town.plan,
                    preview: Some(town.preview),
                    shown: 0,
                    summary: Default::default(),
                });
                (self.land_due, self.made_all) = (true, false);
                self.build_seed = 0.0;
            }
            Ok(TownResult::Build(town)) => {
                (self.te.kept.built, self.te.kept.shown) =
                    (Some((key.clone(), town.plan, town.marks)), 0);
                self.world = Some((town.draft, key));
                self.stage_town();
            }
            Ok(_) => {
                web_sys::console::warn_1(&"[setup] the town worker made something else".into())
            }
            Err(why) => {
                web_sys::console::error_1(
                    &format!("[setup] making the world failed: {why}").into(),
                );
                // (Said where the world was being made, as the TS's toast: until another is asked for.)
                self.made_all = false;
                let words = if self.ui.step == Step::Land {
                    "That land could not be made. Try another."
                } else {
                    "The town could not be made. Try another layout."
                };
                self.ui.making = Some(Making {
                    title: words.into(),
                    ..Making::default()
                });
            }
        }
    }

    /// The screens' state from the steps': what each shows, in words. (Called when something it reads changed, not
    /// every frame: step 5 reads every home's offer.)
    fn fill(&mut self) {
        #[cfg(feature = "bench")]
        let began = client_web::worker::now();
        self.fill_now();
        self.fill_creator();
        self.shown += 1;
        self.faces_filled = (self.faces.answered, self.faces.shading);
        #[cfg(feature = "bench")]
        {
            self.fills.0 += 1;
            self.fills.1 += client_web::worker::now() - began;
        }
    }

    fn fill_now(&mut self) {
        let u = &mut self.ui;
        let c = self.code;
        u.code = write_code(&c.code());
        u.place = WORLD_KINDS.iter().position(|k| *k == c.kind).unwrap_or(0);
        let row = |key: &'static str,
                   label: &'static str,
                   choices: &[client_worldgen::world_options::Choice],
                   now: String,
                   out: &dyn Fn(&str) -> bool| Choices {
            key,
            label,
            options: choices.iter().map(|o| (o.label, out(o.value))).collect(),
            chosen: choices.iter().position(|o| o.value == now).unwrap_or(0),
        };
        let field = |i: usize| &OPTION_FIELDS[i];
        u.land = vec![
            row(
                "size",
                SIZE_FIELD.label,
                SIZE_FIELD.choices,
                word(c.size),
                &|_| false,
            ),
            row(
                "hills",
                field(2).label,
                field(2).choices,
                word(c.hills),
                &|_| false,
            ),
            row(
                "woods",
                field(3).label,
                field(3).choices,
                word(c.woods),
                &|_| false,
            ),
        ];
        let fits_town =
            |v: &str| value::<TownSize>(v).is_some_and(|t| !town_fits(c.size, t, Villages::None));
        let fits_villages =
            |v: &str| value::<Villages>(v).is_some_and(|vs| !town_fits(c.size, c.town, vs));
        u.town = vec![
            row(
                "town",
                field(0).label,
                field(0).choices,
                word(c.town),
                &fits_town,
            ),
            row(
                "villages",
                field(1).label,
                field(1).choices,
                word(c.villages),
                &fits_villages,
            ),
        ];
        let ruled: Vec<String> = field(0)
            .choices
            .iter()
            .filter(|o| fits_town(o.value))
            .map(|o| format!("a {}", o.label.to_lowercase()))
            .chain(
                field(1)
                    .choices
                    .iter()
                    .filter(|o| fits_villages(o.value))
                    .map(|o| format!("{} villages", o.label.to_lowercase())),
            )
            .collect();
        let size_label = SIZE_FIELD
            .choices
            .iter()
            .find(|o| o.value == word(c.size))
            .map_or("", |o| o.label);
        u.ruled_out = if ruled.is_empty() {
            String::new()
        } else {
            format!(
                "A {} land has no room for {}: choose a larger one in step 1.",
                size_label.to_lowercase(),
                ruled.join(" or ")
            )
        };
        let bold = |n: f64, one: &str, many: &str| {
            (
                client_base::js::number_to_string(n),
                if n == 1.0 { one } else { many }.to_string(),
            )
        };
        let roads = |d: &NeighbourhoodDraft| {
            d.roads
                .iter()
                .filter(|r| r.kind != Some(RoadKind::Trail))
                .count() as f64
        };
        let villages = |d: &NeighbourhoodDraft| {
            d.open
                .as_ref()
                .map_or(0.0, |o| o.areas.len().saturating_sub(1) as f64)
        };
        let tagline = |d: &NeighbourhoodDraft| {
            d.world
                .as_ref()
                .map(|w| w.tagline.clone())
                .unwrap_or_default()
        };
        u.figures.clear();
        u.summary.clear();
        match u.step {
            Step::Land => {
                u.ready = self.land.is_some() && u.making.is_none();
                u.tagline = self
                    .land
                    .as_ref()
                    .map(|(d, _)| tagline(d))
                    .unwrap_or_default();
                let shaping = &self.land_stage;
                let editor = shaping
                    .editor
                    .as_ref()
                    .filter(|_| self.land.as_ref().map(|l| &l.1) == shaping.editor_of.as_ref());
                let sh = &mut u.shape;
                sh.ready = editor.is_some() && u.making.is_none();
                sh.brush = shaping.brush;
                if let Some(e) = editor {
                    let c = e.changed();
                    (sh.can_undo, sh.can_redo) = (e.can_undo(), e.can_redo());
                    sh.can_reset = c.heights || c.water || c.cover;
                    sh.hint.clone_from(&e.hint);
                }
                self.land_tick = shaping.tick;
                if let Some((d, _)) = &self.land {
                    let s = land_stats(d, editor.map(|e| &e.land));
                    let pct = |share: f64| {
                        if share > 0.0 && share < 0.005 {
                            "<1%".to_string()
                        } else {
                            format!("{}%", (share * 100.0).round())
                        }
                    };
                    u.figures = vec![
                        (format!("{} × {}", s.width, s.depth), "m".into()),
                        (pct(s.water), "water".into()),
                        (pct(s.woods), "woods".into()),
                    ];
                }
            }
            Step::Streets => {
                u.ready = self.layout.is_some() && u.making.is_none();
                if let Some(l) = &self.layout {
                    let plan = layout_plan(&l.like());
                    let z = l.summary();
                    u.summary = client_game::editor::layout_api::summary_line(&z);
                    u.tagline = tagline(&l.draft);
                    u.figures = vec![
                        bold(roads(plan), "road", "roads"),
                        (
                            format!("≈ {}", client_base::js::number_to_string(z.homes)),
                            "homes".into(),
                        ),
                        (
                            format!("≈ {}", client_base::js::number_to_string(z.shops)),
                            if z.shops == 1.0 { "shop" } else { "shops" }.into(),
                        ),
                        bold(z.parks, "park", "parks"),
                        (client_base::js::number_to_string(z.public), "public".into()),
                    ];
                    let v = villages(plan);
                    if v > 0.0 {
                        u.figures.push(bold(v, "village", "villages"));
                    }
                }
            }
            Step::Town => {
                u.ready = self.world.is_some() && u.making.is_none();
                self.labels.clear();
                if let Some((d, _)) = &self.world {
                    // Public places and farms have their names on them (plain houses none); a name a village repeats
                    // says which village.
                    let shown: Vec<_> = d
                        .slots
                        .iter()
                        .filter(|s| {
                            s.kind != SlotKind::House
                                || s.lot == Some(client_worldgen::town_types::LotSize::Farm)
                        })
                        .collect();
                    for s in &shown {
                        let area = s.area.unwrap_or(0.0) as usize;
                        let twice = shown.iter().filter(|o| o.name == s.name).count() > 1;
                        let sub = (area > 0 && twice)
                            .then(|| {
                                d.open
                                    .as_ref()
                                    .and_then(|o| o.areas.get(area))
                                    .map(|a| a.name.clone())
                            })
                            .flatten()
                            .unwrap_or_default();
                        self.labels.push(Label {
                            plot: s.index as usize,
                            title: s.name.clone(),
                            sub,
                            kind: if s.kind == SlotKind::House {
                                "sale"
                            } else {
                                "park"
                            },
                        });
                    }
                    let homes: f64 = d.slots.iter().map(|s| homes_on(s, false)).sum();
                    let count = |f: &dyn Fn(&client_worldgen::town_types::PlotSlot) -> bool| {
                        d.slots.iter().filter(|s| f(s)).count() as f64
                    };
                    let farms =
                        count(&|s| s.lot == Some(client_worldgen::town_types::LotSize::Farm));
                    let flats = count(&|s| s.kind == SlotKind::Flats);
                    let places = count(&|s| s.kind != SlotKind::House && s.kind != SlotKind::Flats);
                    let car_parks = d
                        .open
                        .as_ref()
                        .and_then(|o| o.car_parks.as_ref())
                        .map_or(0.0, |c| c.len() as f64);
                    u.tagline = tagline(d);
                    u.figures = vec![
                        bold(roads(d), "road", "roads"),
                        bold(homes, "homes", "homes"),
                    ];
                    if flats > 0.0 {
                        u.figures
                            .push(bold(flats, "building of flats", "buildings of flats"));
                    }
                    if farms > 0.0 {
                        u.figures.push(bold(farms, "farm", "farms"));
                    }
                    u.figures.push(bold(places, "place to go", "places to go"));
                    if car_parks > 0.0 {
                        u.figures.push(bold(car_parks, "car park", "car parks"));
                    }
                    if villages(d) > 0.0 {
                        u.figures.push(bold(villages(d), "village", "villages"));
                    }
                    u.summary = world_line(&WorldLineInput {
                        homes,
                        villages: villages(d),
                        width: d.width,
                        depth: d.depth,
                        town: Some(c.town),
                        cap: NEIGHBOUR_CAP,
                    });
                }
            }
            Step::Household | Step::Home => {
                u.ready = self.lived.is_some();
            }
        }
        // (Lots lit and the tags of a lot looked at only in steps 4 and 5: `fill_people` sets them.)
        self.stage.marked.clear();
        self.stage.dear.clear();
        self.stage.outlines = false;
        self.lot_labels.clear();
        if matches!(self.ui.step, Step::Household | Step::Home) {
            self.fill_people();
        }
    }

    /// Steps 4 and 5: the cards, the figures, the household played.
    fn fill_people(&mut self) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let u = &mut self.ui;
        let faces = &mut self.faces;
        let homes = home_offers(content, t, town);
        let currency = &content.economy.currency;
        // Each lived-in home's price band among those lived in: the cheapest third one coin, the dearest three.
        let price_of = |h: HomeRef| match h.flat {
            None => client_worldgen::price::home_price(content, t, &town.slots[h.slot], false),
            Some(f) => {
                client_worldgen::price::flat_price(content, t, flats_id_of(&town.slots[h.slot]), f)
            }
        };
        let lived: Vec<(HomeRef, f64)> = town
            .households
            .iter()
            .filter(|h| (h.slot as usize) < town.slots.len())
            .map(|h| {
                let r = HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                };
                (r, price_of(r))
            })
            .collect();
        let mut sorted: Vec<f64> = lived.iter().map(|p| p.1).collect();
        sorted.sort_by(f64::total_cmp);
        let at = |q: f64| {
            sorted
                .get(((sorted.len() as f64 * q) as usize).min(sorted.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.0)
        };
        let (low, high) = (at(1.0 / 3.0), at(2.0 / 3.0));
        let band_label = ["", "Modest home", "Family home", "Fine home"];
        let member = |m: &client_base::household_types::SimDraft, faces: &mut Faces| {
            let traits: Vec<&str> = m
                .traits
                .iter()
                .filter_map(|id| content.trait_(id).map(|t| t.label.as_str()))
                .collect();
            let appearance = client_worldgen::household::look_at_age(
                content,
                &data.0.palettes,
                &m.appearance,
                m.age,
            );
            let look = client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            };
            Member {
                name: m.name.clone(),
                who: format!("{}, {}", m.name, m.age),
                traits: traits
                    .iter()
                    .take(2)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", "),
                skin: u32::from_str_radix(m.appearance.skin.trim_start_matches('#'), 16).ok(),
                face: faces.uv(look),
                ..Member::default()
            }
        };
        let where_of = |h: HomeRef| {
            let s = &town.slots[h.slot];
            let area = s.area.unwrap_or(0.0) as usize;
            let place = if area == 0 {
                town.name.clone()
            } else {
                town.open
                    .as_ref()
                    .and_then(|o| o.areas.get(area))
                    .map(|a| a.name.clone())
                    .unwrap_or_default()
            };
            let street = match h.flat {
                None => s.name.clone(),
                Some(f) => client_worldgen::flats::flat_name(&s.name, f),
            };
            (street, place, area != 0)
        };
        u.name.clone_from(&town.name);
        u.offers = self
            .offer
            .iter()
            .filter_map(|home| {
                let h = town.households.iter().find(|h| {
                    h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat
                })?;
                let (street, place, village) = where_of(*home);
                let price = lived.iter().find(|p| p.0 == *home).map(|p| p.1);
                Some(Offer {
                    key: home_key(*home),
                    name: h.household.name.clone(),
                    street,
                    place,
                    village,
                    band: price.map(|p| {
                        let band = if p < low {
                            1
                        } else if p < high {
                            2
                        } else {
                            3
                        };
                        (
                            band,
                            format!(
                                "{}, {}",
                                band_label[band as usize],
                                client_logic::format::money(p, currency)
                            ),
                        )
                    }),
                    members: h
                        .household
                        .members
                        .iter()
                        .map(|m| member(m, faces))
                        .collect(),
                })
            })
            .collect();
        // The tags (step 4): a lot of each household offered (the one looked at, else the first, and how many more),
        // and the main town's public places.
        let labels = &mut self.labels;
        labels.clear();
        if u.step == Step::Household {
            let focus = u.focus.clone();
            for s in &town.slots {
                let slot = s.index as usize;
                let here: Vec<&HomeRef> = self.offer.iter().filter(|h| h.slot == slot).collect();
                if let Some(first) = here.first() {
                    let h = here
                        .iter()
                        .find(|h| Some(home_key(***h)) == focus)
                        .unwrap_or(first);
                    let Some(d) = town.households.iter().find(|x| {
                        x.slot as usize == h.slot && x.flat.map(|f| f as usize) == h.flat
                    }) else {
                        continue;
                    };
                    let more = if here.len() > 1 {
                        format!(" · and {} more", here.len() - 1)
                    } else {
                        String::new()
                    };
                    labels.push(Label {
                        plot: slot,
                        title: format!("The {}s", d.household.name),
                        sub: format!("{}{more}", where_of(**h).0),
                        kind: "home",
                    });
                } else if s.kind != SlotKind::House && s.area.unwrap_or(0.0) == 0.0 {
                    labels.push(Label {
                        plot: slot,
                        title: s.name.clone(),
                        sub: String::new(),
                        kind: "park",
                    });
                } else if s.kind != SlotKind::House {
                    // (A village's place: tagged only while it is looked at.)
                    let place = where_of(HomeRef::house(slot)).1;
                    self.lot_labels.insert(
                        slot,
                        Label {
                            plot: slot,
                            title: s.name.clone(),
                            sub: place,
                            kind: "park",
                        },
                    );
                }
            }
            // The households offered lit, every lot outlined (`ChooseHousehold`'s highlight).
            self.stage.marked = self.offer.iter().map(|h| h.slot).collect();
            self.stage.outlines = true;
        }
        u.all_shown = town.households.len() <= self.offer.len();
        u.mode = usize::from(self.mode == GameKind::Creative);
        u.lifespan = match self.lifespan {
            Lifespan::Off => 0,
            Lifespan::Short => 1,
            Lifespan::Normal => 2,
            Lifespan::Long => 3,
        };
        u.lifespan_hint = client_logic::format::lifespan_hint(&word(self.lifespan)).into();
        u.households = (
            town.households.len(),
            households_at_most(homes.len() as f64) as usize,
        );
        u.residents = town
            .households
            .iter()
            .map(|h| h.household.members.len())
            .sum();
        let mut held: Vec<String> = town
            .households
            .iter()
            .map(|h| {
                home_key(HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                })
            })
            .collect();
        held.sort();
        held.dedup();
        let farms = homes
            .iter()
            .filter(|h| h.lot.lot == Some(client_worldgen::town_types::LotSize::Farm))
            .count();
        u.figures = vec![
            (
                client_base::js::number_to_string((homes.len() - farms) as f64),
                "homes".into(),
            ),
            (town.households.len().to_string(), "households".into()),
            (u.residents.to_string(), "residents".into()),
            (
                (homes.len().saturating_sub(held.len())).to_string(),
                "for sale".into(),
            ),
        ];
        // (Who moves: the household of the town played, from its home; or the one made in Creation, from nowhere.)
        let mover = match self.play {
            Some(home) => town
                .households
                .iter()
                .find(|h| h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat)
                .map(|h| (Some(home), &h.household)),
            None => self.own.as_ref().map(|o| (None, o)),
        };
        if u.step == Step::Home
            && let Some((from, household)) = mover
        {
            let home = home::step_five(
                (content, t),
                town,
                (from, household),
                (self.chosen, self.empty_lot, self.lit_all, self.mode),
                (&homes[..], &held[..]),
                &mut |m| member(m, faces),
            );
            u.figures = home.figures;
            (self.stage.marked, self.stage.dear) = (home.lit, home.dear);
            labels.extend(home.labels);
            self.lot_labels = home.lot_labels;
            // ("Not enough beds" stays asked while the home chosen is the same.)
            let asking =
                u.home.asking_beds && u.home.chosen == home.ui.chosen && home.ui.beds.is_some();
            u.home = home.ui;
            u.home.asking_beds = asking;
            u.home.chip = if self.home_close {
                None
            } else {
                Some(self.home_area.map_or(0, |a| a + 1))
            };
        }
    }
}

/// The one camera across New game's steps (the TS's one `menuScene` rig), from whether the land stage was up last frame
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
