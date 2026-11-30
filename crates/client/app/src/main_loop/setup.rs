//! New game's five steps in the page (U-07; today's `app.svelte.ts` New game state and the screens' scripts): the
//! world's code as chosen, step 1's land, step 2's layout, step 3's town (each made in the town worker, G-09), step
//! 4's people (`populate`) and offer, step 5's home, and Move in's request. The screens (`client_ui::screens::setup`)
//! show `NewGame::ui` and ask; `act` does what they asked, `tick` takes the town worker's answers in.
//!
//! A step keeps what it made with the key of what it was made from (`client_logic::new_game`): going back and on
//! again with nothing changed keeps it; a changed step before makes it again.

mod faces;

use client_base::content_index::Content;
use client_base::noise::{Mulberry32, mulberry32};
use client_base::protocol_town::{RoadKind, TownSize, Villages};
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_game::host::GameData;
use client_game::jobs::{LayAsk, TownJob, TownJobs, TownResult};
use client_logic::homes::{HomeRef, home_key, home_offers};
use client_logic::new_game::{
    Chosen, LayoutLike, MoveIn, NewGameRequest, code_from, first_code, fitted, land_key,
    land_stats, layout_plan, move_in_request, offer_page, options_of, people_key, people_seed_of,
    start_code, town_key, with_seed, world_key_of,
};
use client_render::frame::{Frame, Renderer};
use client_render::pipelines::{Layouts, Set};
use client_ui::screens::setup::{Ask, Choices, Home, Making, Member, Offer, Setup, Step};
use client_worldgen::people::{
    NEIGHBOUR_CAP, People, households_at_most, people_streams, populate,
};
use client_worldgen::proposal::{Proposal, uses_summary};
use client_worldgen::town::{flats_id_of, homes_on};
use client_worldgen::town_types::{NeighbourhoodDraft, SlotKind};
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

/// What New game's towns are made with and the town worker they are made in.
pub type Data = Rc<(GameData, TownJobs)>;

/// What came back off the frame.
enum Made {
    Data(Result<Data, String>),
    Step(u32, WorldStep),
    Job(u32, Box<Result<TownResult, String>>),
}

/// Step 2's layout: its town (the proposal's streets, settled), the proposal, its key, its plan.
struct Layout {
    draft: NeighbourhoodDraft,
    proposal: Proposal,
    key: String,
    plan: Option<NeighbourhoodDraft>,
}

impl Layout {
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
const LAND_STEPS: [(&str, &str); 1] = [("land", "Shaping the land")];
const TOWN_STEPS: [(&str, &str); 3] = [
    ("roads", "Laying the roads"),
    ("homes", "Placing the homes"),
    ("houses", "Building the houses"),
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

/// The steps' state and the work under way.
pub struct NewGame {
    pub ui: Setup,
    code: Chosen,
    land: Option<(NeighbourhoodDraft, String)>,
    layout: Option<Layout>,
    world: Option<(NeighbourhoodDraft, String)>,
    build_seed: f64,
    town_name: Option<String>,
    /// Step 4's town lived in, and the key it was lived in from (`people_key`).
    lived: Option<(Arc<NeighbourhoodDraft>, String)>,
    offer: Vec<HomeRef>,
    offer_page: usize,
    play: Option<HomeRef>,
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
            let got = data.await;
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
            layout: None,
            world: None,
            build_seed: 0.0,
            town_name: None,
            lived: None,
            offer: Vec::new(),
            offer_page: 0,
            play: None,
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
            wake,
            data: None,
            content: None,
            faces: Faces::default(),
            faces_shown: false,
        };
        me.ui.making = Some(Making {
            title: "A new land".into(),
            steps: LAND_STEPS.to_vec(),
            done: Vec::new(),
        });
        me.fill();
        me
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
        wasm_bindgen_futures::spawn_local(async move {
            let (noted, woken) = (made.clone(), wake.clone());
            let on_step = Box::new(move |s: WorldStep| {
                noted.borrow_mut().push(Made::Step(serial, s));
                woken();
            });
            let answer =
                unless_stale(data.1.ask(&job, Some(on_step)), serial, newest, running).await;
            if let Some(answer) = answer {
                made.borrow_mut()
                    .push(Made::Job(serial, Box::new(answer.map_err(|e| e.to_string()))));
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
        self.ask(job, title, &LAND_STEPS);
    }

    /// Step 2's layout proposed on the land for the code as it is now.
    fn propose(&mut self) {
        let Some((land, land_key)) = &self.land else {
            return;
        };
        let job = TownJob::Layout(LayAsk {
            land: land.clone(),
            seed: self.code.town_seed.unwrap_or(self.code.seed),
            name: self.town_name.clone(),
            options: PartialWorldOptions::from(&options_of(&self.code)),
            site: None,
            water_kept: true,
        });
        let key = town_key(land_key, &self.code, None);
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
        self.ask(job, title, &TOWN_STEPS);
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

    /// What the player asked for, done.
    pub fn act(&mut self, now: f64, link: &client_web::worker::Link) -> Option<NewGameRequest> {
        let mut request = None;
        for ask in std::mem::take(&mut self.ui.asks) {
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
                Ask::ProposeAgain => {
                    self.code.town_seed = Some(roll());
                    self.propose();
                }
                Ask::BuildAgain => {
                    self.build_seed = roll();
                    self.build();
                }
                Ask::Next => self.next(),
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
                    if self.play.is_some() {
                        self.ui.step = Step::Home;
                    }
                }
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
            }
        }
        self.fill();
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
        match self.ui.step {
            Step::Land => {
                self.ui.step = Step::Streets;
                let key = self
                    .land
                    .as_ref()
                    .map(|(_, k)| town_key(k, &self.code, None));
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

    fn back(&mut self) {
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
        let (town, _) = self.lived.as_ref()?;
        let home = self.play?;
        let household = town
            .households
            .iter()
            .find(|h| h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat)?;
        Some(move_in_request(&MoveIn {
            town: town.clone(),
            home,
            household: household.household.clone(),
            from: Some(home),
            empty_lot: false,
            mode: self.mode,
            lifespan: self.lifespan,
            people_seed: Some(people_seed_of(&self.code.code())),
        }))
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
        for m in made {
            match m {
                Made::Data(Ok(data)) => {
                    self.content = Some(Rc::new(data.0.content.clone()));
                    self.data = Some(data);
                    if self.land.is_none() {
                        self.make_land();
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
        if self.made_all && self.making_from.is_none_or(|from| now >= from + MAKING_MS) {
            (self.ui.making, self.making_from, self.made_all) = (None, None, false);
        }
        if self.remake_at.is_some_and(|at| now >= at) {
            match self.ui.step {
                Step::Land => self.make_land(),
                Step::Streets => self.propose(),
                _ => {}
            }
        }
        let more = match &self.content {
            Some(content) => self
                .faces
                .tick(renderer, pipelines, assets, content, &self.wake),
            None => false,
        };
        self.fill();
        more || self.remake_at.is_some() || self.made_all
    }

    /// The steps as `window.__shell.setup` says them (bench builds): the step, the card looked at, the making panel's
    /// title, the asks heard so far.
    #[cfg(feature = "bench")]
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "step": format!("{:?}", self.ui.step), "focus": self.ui.focus, "ready": self.ui.ready,
            "making": self.ui.making.as_ref().map(|m| m.title.clone()), "heard": self.heard,
            "offers": self.ui.offers.len(), "faces": self.faces.answered,
        })
    }

    /// In the frame, before the screens: the faces the budgeter gave a slot.
    pub fn draw(&mut self, frame: &mut Frame) {
        self.faces.draw(frame);
    }

    /// The newest job's answer, kept as its step's world.
    fn answered(&mut self, answer: Result<TownResult, String>) {
        self.made_all = true;
        if let Some(m) = &mut self.ui.making {
            m.done = m.steps.iter().map(|(k, _)| *k).collect();
        }
        let key = std::mem::take(&mut self.pending_key);
        match answer {
            Ok(TownResult::Land { draft, .. }) => {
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
                });
                self.build_seed = 0.0;
            }
            Ok(TownResult::Build(town)) => self.world = Some((town.draft, key)),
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

    /// The screens' state from the steps': what each shows, in words.
    fn fill(&mut self) {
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
                if let Some((d, _)) = &self.land {
                    let s = land_stats(d, None);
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
                    let z = uses_summary(plan, Some(&l.proposal));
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
                if let Some((d, _)) = &self.world {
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
                self.fill_people();
            }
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
                face: faces.uv(look),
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
        if u.step == Step::Home
            && let Some(home) = self.play
            && let Some(h) = town
                .households
                .iter()
                .find(|h| h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat)
        {
            let (street, place, _) = where_of(home);
            let price = client_logic::format::money(price_of(home), currency);
            u.home = Home {
                family: h.household.name.clone(),
                members: h
                    .household
                    .members
                    .iter()
                    .map(|m| member(m, faces))
                    .collect(),
                living: format!("Living at {street}"),
                area: place,
                house: street,
                price: format!("Worth {price}"),
            };
        }
    }
}
