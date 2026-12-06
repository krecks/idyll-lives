//! The shell's screens in the game (U-06): `client_ui::screens::shell` driven by the client's loop. On the game's own
//! page (`/rs/` without a probe's or the bench's keys) the main menu shows first; Continue or Load opens a stored
//! save into the lot view (the session's stand-in until G-10), behind the loading screen; Escape pauses; the pause
//! menu saves, loads and quits; the game's autosave runs on the setting's timer. Pass 14 draws the interface over
//! the game's picture (`Lot::draw_top`), its glass from the composed picture; on the menu over the backdrop alone.
//!
//! Also here: how the kit meets the shell (`input`, `heard`, `encode`), and what the shell needs for the crash
//! screen's "Save and reload" (`ToShell::Playing`).

use super::Size;
use super::lot_view::{self, LotView};
use client_base::protocol_ui::SaveProblem;
use client_base::protocol_worker::FromWorker;
use client_base::saves_rules::{SaveMeta, SaveRecord, import_problem_text};
use client_game::bridge::Status;
use client_game::host::{self, Begin, GameData, Host, NewLot, StartRequest};
use client_game::jobs::TownJobs;
use client_game::persist::TAG_KINDS;
use client_game::persist::{self, Opened, Saves};
use client_logic::new_game::NewGameRequest;
use client_render::device::{Gpu, wgpu};
use client_render::frame::{Frame, Renderer};
use client_render::post::{Post, Top};
use client_ui::a11y::{Heard, Kind, Op};
use client_ui::kit::path::Drawing;
use client_ui::kit::{Canvas, Pointer, Ui};
use client_ui::paint::{GLASS_BLUR, Painter};
use client_ui::screens::build::{self as build_screens, BuildUi, PICTURES_IMAGE, STAGE_IMAGE};
use client_ui::screens::live::{self, Hud};
use client_ui::screens::planner::{self, Planner};
use client_ui::screens::shell::{self as screens, Ask, Screen, Shell, TOAST_MS};
use client_web::bundle;
use client_web::events::{Input, PointerKind};
use client_web::stream::Stream;
use client_web::worker::{self, Link, ToShell};
use js_sys::{Array, Function, Object, Promise, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// The icons the shell's screens show (their files in the manifest).
const ICONS: [&str; 19] = [
    "icon.ui.plus",
    "icon.ui.back",
    "icon.ui.dice",
    "icon.ui.load",
    "icon.ui.settings",
    "icon.ui.info",
    "icon.ui.save",
    "icon.ui.speed1",
    "icon.ui.close",
    "icon.ui.trash",
    // (New game's town editor's, U-07D.)
    "icon.ui.search",
    "icon.ui.blueprint",
    "icon.ui.floor",
    "icon.ui.home",
    "icon.ui.town",
    "icon.ui.undo",
    "icon.ui.rotate",
    "icon.ui.move",
    "icon.ui.eraser",
];
/// A new canvas size is held this long before the backdrop is drawn for it (ms).
const BACKDROP_SETTLE_MS: f64 = 200.0;
/// The thumbnails and the menu's still: painter images from this id on.
const FIRST_IMAGE: u32 = 16;
/// How often the crash save's details are brought up to date while playing (ms).
const PLAYING_MS: f64 = 5000.0;
/// The menu stands this long before the latest save's game is prepared behind it.
const PREPARE_AFTER_MS: f64 = host::PREPARE_AFTER_MS;

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query
        .split(['&', '#'])
        .filter_map(|p| p.split_once('=').or(Some((p, ""))))
        .find_map(|(k, v)| (k == key).then_some(v))
}

/// The game's own page: the main menu first. A probe's page, the bench's scenes and the dev pages (`gallery`,
/// `build`), and `?lot=1` (the village save's lot at once, M0's page) go straight to what they show.
pub fn asked(url: &str) -> bool {
    ["probe", "bench", "gallery", "dev", "build", "lot"]
        .iter()
        .all(|k| param(url, k).is_none())
}

/// A bench page asked to keep the game's interface (`?bench=…&hud=1` or `hud=game`: `render.mjs --hud 1`): the HUD
/// over the bench's game, no menu. The TS's bench page shows it unless `hud=0`; here only when asked for, so the
/// other tools' bench pages stay as they were.
pub fn over_bench(url: &str) -> bool {
    param(url, "bench").is_some() && matches!(param(url, "hud"), Some("1" | "game"))
}

/// An input event from the shell given to the interface. Whether the interface took it (else it is the game's).
pub fn input(ui: &mut Ui, event: &Input) -> bool {
    match event {
        Input::Pointer {
            kind,
            x,
            y,
            button,
            clicks,
            ..
        } => {
            let kind = match kind {
                PointerKind::Down => Pointer::Down,
                // (The canvas is left for a widget's mirror element too, which lies on it: the place says which.)
                PointerKind::Move | PointerKind::Leave => Pointer::Move,
                PointerKind::Up => Pointer::Up,
                PointerKind::Cancel => Pointer::Cancel,
                PointerKind::Click => Pointer::Click(*clicks),
            };
            ui.pointer(kind, *x as f32, *y as f32, *button)
        }
        Input::Wheel {
            x,
            y,
            dy,
            delta_mode,
            ..
        } => ui.wheel(*x as f32, *y as f32, *dy as f32, *delta_mode),
        Input::Key {
            down: true,
            key,
            editable,
            mods,
            ..
        } => {
            // (Shift with an arrow key goes on as "Shift+ArrowUp": a planner block resizes by it.)
            if mods & client_web::events::SHIFT != 0 && key.starts_with("Arrow") {
                ui.key(&format!("Shift+{key}"), *editable)
            } else {
                ui.key(key, *editable)
            }
        }
        Input::Focus(false) => {
            ui.blur();
            false
        }
        _ => false,
    }
}

/// "5 Mar": a saved date as the browser writes it (`{ day: 'numeric', month: 'short' }`).
fn short_date(iso: &str) -> String {
    let options = Object::new();
    let _ = js_sys::Reflect::set(&options, &"day".into(), &"numeric".into());
    let _ = js_sys::Reflect::set(&options, &"month".into(), &"short".into());
    js_sys::Date::new(&iso.into())
        .to_locale_date_string("default", &options)
        .into()
}

/// The planner over the game (`Planner.svelte`): the player's household's residents who plan their days (no
/// babies), the household's routines, what is worn out at home (`brokenAtHome`).
fn planner_view(
    b: &mut client_ui::kit::Build,
    planner: &mut Planner,
    session: &client_game::session::Session,
    clock24h: bool,
    missing: &mut Vec<String>,
    portrait: &dyn Fn(f64) -> Option<[f32; 4]>,
) {
    let g = &session.game;
    let content = session.content();
    let baby = |stage: &Option<Option<String>>| {
        let stage = stage.as_ref().and_then(|s| s.as_deref());
        content
            .life_stages
            .iter()
            .any(|st| Some(st.id.as_str()) == stage && st.baby == Some(true))
    };
    let sims: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| {
            g.people
                .households
                .get(s.household as usize)
                .is_some_and(|h| h.player)
                && !baby(&s.stage)
        })
        .map(|s| (**s).clone())
        .collect();
    let broken: Vec<_> = g
        .place
        .home_area
        .as_ref()
        .map(|home| {
            g.place
                .objects
                .iter()
                .filter(|o| {
                    o.wear.unwrap_or(0.0) >= 1.0
                        && o.x >= home.x
                        && o.z >= home.z
                        && o.x < home.x + home.w
                        && o.z < home.z + home.d
                })
                .map(|o| planner::Broken {
                    id: o.id,
                    def: o.def.clone(),
                    repair_cost: o.repair_cost,
                })
                .collect()
        })
        .unwrap_or_default();
    // (Its icons, asked for as they are first needed: the activities', the goals', the wishes'.)
    let plans = sims.iter().filter_map(|s| s.plan.as_ref());
    let icons = content
        .activities
        .iter()
        .map(|a| a.icon.clone())
        .chain(
            plans
                .clone()
                .flat_map(|p| p.goals.iter().chain(&p.suggestions))
                .map(|g| g.icon.clone()),
        )
        .chain(
            plans
                .clone()
                .flat_map(|p| &p.home_wishes)
                .map(|w| planner::describe_home_wish(content, w).icon),
        )
        .chain(plans.filter_map(|p| content.object(&p.purchase.as_ref()?.object)?.icon.clone()));
    missing.extend(icons.filter(|i| !i.is_empty() && b.ui.drawings.named(i).is_none()));
    planner.view(
        b,
        &planner::Data {
            content,
            sims: &sims,
            household: &g.people.household_routines,
            day: g.clock.day,
            clock24h,
            creative: g.place.creative,
            broken: &broken,
            portrait,
        },
    );
}

/// What the planner asked, done on the game (`services.controls`, `actOnWish`).
fn planner_do(session: &mut client_game::session::Session, cmd: planner::Cmd) {
    use client_game::state::{BuildTab, BuyFilter, GameControls};
    use planner::Cmd;
    match cmd {
        Cmd::SetRoutines(who, list) => session.set_routines(who, list),
        Cmd::SkipHousehold { sim, routine, skip } => {
            session.skip_household_routine(sim, routine, skip)
        }
        Cmd::AddGoal(sim, goal) => session.add_goal(sim, goal),
        Cmd::RemoveGoal(sim, at) => session.remove_goal(sim, at as f64),
        Cmd::MoveGoal(sim, from, to) => session.move_goal(sim, from as f64, to as f64),
        Cmd::AcceptSuggestion(sim, at) => session.accept_suggestion(sim, at as f64),
        Cmd::DismissSuggestion(sim, at) => session.dismiss_suggestion(sim, at as f64),
        Cmd::AcceptPurchase(sim) => session.accept_purchase(sim),
        Cmd::DeclinePurchase(sim) => session.decline_purchase(sim),
        Cmd::OpenCatalog {
            label,
            activity,
            defs,
        } => {
            let (activity, skill) = match activity {
                Some((activity, skill)) => (Some(activity), Some(skill)),
                None => (None, None),
            };
            session.open_catalog(BuyFilter {
                label,
                activity,
                skill,
                defs: (!defs.is_empty()).then(|| defs.into_iter().collect()),
            });
        }
        Cmd::Build => {
            session.game.live.planner_open = false;
            session.set_build_tab(BuildTab::Build);
        }
        Cmd::Repair(id) => session.repair(id),
        Cmd::Close => session.game.live.planner_open = false,
    }
}

/// The blueprints kept in this browser, as Build mode's screens list them.
fn blueprints_of(prefs: &client_game::persist::Prefs) -> Vec<build_screens::Blueprint> {
    prefs
        .blueprints()
        .into_iter()
        .map(|b| build_screens::Blueprint {
            date: short_date(&b.date),
            id: b.id,
            name: b.name,
            w: b.w,
            d: b.d,
            walls: b.walls,
            things: b.things,
        })
        .collect()
}

/// What happened on a mirror element: `[kind, id, value]` as the shell's `mirror.rs` numbers them.
pub fn heard(event: &Array) -> Option<Heard> {
    let id = event.get(1).as_f64()? as u32;
    let value = event.get(2);
    Some(match event.get(0).as_f64()? as u32 {
        0 => Heard::Activate(id),
        1 => Heard::Value(id, value.as_string()?),
        2 => Heard::Focus(id, value.as_bool()?),
        3 => Heard::Composing(id, value.as_bool()?),
        _ => return None,
    })
}

/// The mirror's ops as the shell's `mirror.rs` reads them.
pub fn encode(ops: &[Op]) -> Array {
    ops.iter()
        .map(|op| match op {
            Op::Remove(id) => Array::of2(&1.into(), &(*id).into()),
            Op::Order(parent, ids) => {
                let ids: Array = ids.iter().map(|id| JsValue::from(*id)).collect();
                Array::of3(&3.into(), &(*parent).into(), &ids)
            }
            Op::Focus(id) => Array::of2(&4.into(), &(*id).into()),
            Op::Set { node, value } => {
                let (kind, extra): (u32, [JsValue; 5]) = match node.kind {
                    // (A checkbox is an `<input type="checkbox">`, as the TS's: the tools look for one.)
                    Kind::Button
                        if node
                            .attrs
                            .iter()
                            .any(|(k, v)| *k == "role" && v == "checkbox") =>
                    {
                        (7, Default::default())
                    }
                    Kind::Button => (0, Default::default()),
                    Kind::Text {
                        size,
                        weight,
                        color,
                        pad,
                        live,
                    } => (
                        1,
                        [
                            size.into(),
                            weight.into(),
                            color.into(),
                            pad.into(),
                            live.into(),
                        ],
                    ),
                    Kind::Range { min, max, step } => (
                        2,
                        [
                            min.into(),
                            max.into(),
                            step.into(),
                            JsValue::NULL,
                            JsValue::NULL,
                        ],
                    ),
                    // (An image is an `<img>`: the tools look for one in a face.)
                    Kind::Box if node.attrs.iter().any(|(k, v)| *k == "role" && v == "img") => {
                        (5, Default::default())
                    }
                    Kind::Box => (3, Default::default()),
                    Kind::Select => (4, Default::default()),
                    Kind::Path => (6, Default::default()),
                };
                let set = Array::of5(
                    &0.into(),
                    &node.id.into(),
                    &node.parent.into(),
                    &kind.into(),
                    &node.name.as_str().into(),
                );
                // (Null: the element keeps the value it holds.)
                set.push(
                    &value
                        .then(|| JsValue::from(node.value.as_str()))
                        .unwrap_or(JsValue::NULL),
                );
                for v in node.rect {
                    set.push(&v.into());
                }
                for v in &extra {
                    set.push(v);
                }
                let attrs = Array::new();
                for (name, value) in &node.attrs {
                    attrs.push(&(*name).into());
                    attrs.push(&value.as_str().into());
                }
                set.push(&attrs);
                set
            }
        })
        .collect()
}

/// What an errand off the frame brought back.
enum Done {
    Saves(Result<Vec<SaveMeta>, String>),
    Opened(Result<Box<Opened>, String>),
    /// The latest save opened behind the menus, to prepare its game.
    Prepared(Result<Box<Opened>, String>),
    /// The autosave slot of the game opened: its id and name.
    Slot(String, String),
    Refused(String),
    Saved {
        ok: Result<(), String>,
        quit: bool,
        auto: bool,
    },
    Failed(String),
    Imported(Result<String, String>),
    Image(String, JsValue),
    Still(JsValue, String),
    Icon(String, Drawing),
    /// A New game on its way: the loading screen's step.
    NewStep(&'static str, f32),
    /// New game as the steps open: Move in's request (or why the world could not be made).
    NewRequest(Result<Box<NewGameRequest>, String>),
    /// The town file of a New game's request.
    NewLot(Box<NewGameRequest>, Result<NewLot, String>),
    /// The main menu's picture of a New game's town, taken and kept (or not).
    StillKept,
    /// The town file of New game's stage (its town's key; U-07B).
    StageLot(String, Result<NewLot, String>),
    /// A debug report off the game kept (where), or why not; `?debugReport=<name>` ready to open.
    Reported(Result<String, String>),
    Reopened(Result<crate::debug::report::Reopen, String>),
    /// Settings' game state: the pasted one kept (its slot), or why not; the game's copied, or why not.
    Pasted(Result<String, String>),
    Copied(Result<(), String>),
}

/// What New games' towns are made with and the town worker they are made in, once loaded: kept for the page (a
/// dropped `Jobs` leaves its idle timer to fire into a dropped closure).
type NewData = Rc<RefCell<Option<Rc<(GameData, TownJobs)>>>>;

/// How long the stream pill stays once the plan is in (ms; `StreamIndicator.svelte`).
const STREAM_HIDE_MS: f64 = 4000.0;

/// `streamGameData(gameDataUrls(content, assets))`: every game's files, as the lot downloads them (a model's compressed
/// copy, a map's GPU-ready one: `lot_view::Fetched`), streamed in the background.
async fn stream_game_data(stream: &Stream, url: &str, assets: &str) -> Result<(), String> {
    let content = client_base::content_index::Content::new(&lot_view::content(url).await?)
        .map_err(|e| e.to_string())?;
    let (registry, _) = bundle::load_registry(&format!("{assets}/manifest.json"), &[]).await?;
    let fetched = lot_view::Fetched::load(url).await?;
    let build = bundle::build();
    let none = client_base::assets_registry::Optimized::default();
    let files = client_logic::stream_plan::Files {
        build: &build,
        optimized: &none,
    };
    let urls: Vec<String> = client_logic::stream_plan::game_data_urls(files, &content, &registry)
        .iter()
        .map(|u| fetched.file(&build.without_build(u)).to_string())
        .collect();
    stream.stream_game_data(&urls);
    Ok(())
}

/// `new_game_data`, loaded once into `kept`.
pub(super) async fn kept_data(
    kept: &NewData,
    url: &str,
    files: &Object,
    assets: &str,
) -> Result<Rc<(GameData, TownJobs)>, String> {
    if let Some(d) = kept.borrow().clone() {
        return Ok(d);
    }
    let made = Rc::new(new_game_data(url, files, assets).await?);
    Ok(kept.borrow_mut().get_or_insert(made).clone())
}

/// What a New game's town is made with (`loadGameData`, `loadTemplates`), and the town worker it is made in.
async fn new_game_data(
    url: &str,
    files: &Object,
    assets: &str,
) -> Result<(GameData, TownJobs), String> {
    let json = lot_view::content(url).await?;
    let content = client_base::content_index::Content::new(&json).map_err(|e| e.to_string())?;
    let houses = lot_view::text(&lot_view::at(url, "../content/houses.json")?).await?;
    let housegen = lot_view::text(&lot_view::at(url, "../content/housegen.json")?).await?;
    let templates = client_game::jobs::templates_of(&content, &houses, &housegen)?;
    let manifest = lot_view::text(&format!("{assets}/manifest.json")).await?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest).map_err(|e| e.to_string())?;
    let script = worker::get(files, "job-worker.js")
        .as_string()
        .ok_or("no town worker")?;
    let jobs = client_web::jobs::Jobs::web(&script, Some(&json), client_web::jobs::IDLE_MS);
    let data = GameData {
        content,
        palettes: host::palettes_of(&manifest),
        templates,
    };
    Ok((data, TownJobs::new(jobs, &houses, &housegen)))
}

/// The global's `name` as a function.
fn global_fn(name: &str) -> Result<Function, JsValue> {
    Reflect::get(&js_sys::global(), &name.into())?.dyn_into()
}

/// `bytes` decoded by the browser (`createImageBitmap`).
async fn decode(blob: JsValue) -> Result<JsValue, JsValue> {
    let made: Promise = global_fn("createImageBitmap")?
        .call1(&JsValue::NULL, &blob)?
        .dyn_into()?;
    JsFuture::from(made).await
}

fn blob(bytes: &[u8]) -> Result<JsValue, JsValue> {
    let parts = Array::of1(&js_sys::Uint8Array::from(bytes));
    Reflect::construct(&global_fn("Blob")?, &Array::of1(&parts))
}

/// A data URL's picture (a save's thumbnail).
async fn decode_url(url: &str) -> Result<JsValue, JsValue> {
    let got: Promise = global_fn("fetch")?
        .call1(&JsValue::NULL, &url.into())?
        .dyn_into()?;
    let response = JsFuture::from(got).await?;
    let read: Function = Reflect::get(&response, &"blob".into())?.dyn_into()?;
    let blob = JsFuture::from(read.call0(&response)?.dyn_into::<Promise>()?).await?;
    decode(blob).await
}

/// A day as the page's locale writes it.
fn locale_date(at: f64) -> String {
    js_sys::Date::new(&at.into())
        .to_locale_date_string("default", &JsValue::UNDEFINED)
        .into()
}

/// Whether `content` opens `save`, asked of a sim worker of its own as the TS's `checkSave` does (the page's one
/// may be playing): the problem it finds, or None.
async fn check_save(
    files: &Object,
    content: &str,
    save: &str,
) -> Result<Option<SaveProblem>, String> {
    let file = |name: &str| {
        worker::get(files, name)
            .as_string()
            .ok_or(format!("no file {name}"))
    };
    let module = JsFuture::from(worker::compile(&file("sim.wasm")?))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let channel = web_sys::MessageChannel::new().map_err(|e| format!("{e:?}"))?;
    let start = Object::new();
    worker::set(&start, "module", &module);
    worker::set(&start, "client", &channel.port1());
    let sim = worker::spawn(
        &file("sim-worker.js")?,
        &start,
        &Array::of1(&channel.port1()),
    )
    .map_err(|e| format!("{e:?}"))?;
    let port = channel.port2();
    let answer = Promise::new(&mut |resolve, _| {
        let on = Closure::once_into_js(move |event: web_sys::MessageEvent| {
            let _ = resolve.call1(&JsValue::NULL, &event.data());
        });
        port.set_onmessage(Some(on.unchecked_ref()));
    });
    let message = client_base::protocol_worker::ToWorker::<serde_json::Value>::Check;
    let parts = [
        client_web::sab::bytes(content.as_bytes()).into(),
        client_web::sab::bytes(save.as_bytes()).into(),
    ];
    client_web::sab::post(
        &port,
        client_base::js::stringify(&message).as_bytes(),
        &parts,
    )
    .map_err(|e| format!("{e:?}"))?;
    let data = JsFuture::from(answer).await.map_err(|e| format!("{e:?}"));
    sim.terminate();
    let (json, _) = client_web::sab::open(&data?).ok_or("an answer of another kind")?;
    match serde_json::from_slice::<FromWorker>(&json).map_err(|e| e.to_string())? {
        FromWorker::Checked { problem, .. } => Ok(problem),
        FromWorker::Error { message, .. } => Err(message),
        _ => Err("an answer of another kind".into()),
    }
}

/// Pass 14's part of the interface over the game's picture: its glass from the composed picture on a scene frame,
/// its uploads, its quads.
struct Over<'a> {
    painter: &'a mut Painter,
    ui: &'a mut Ui,
    render: (u32, u32),
    blur: f32,
}

impl Top for Over<'_> {
    fn before(&mut self, frame: &mut Frame, post: &Post) {
        let wanted = self.ui.list.glass;
        self.painter
            .glass(frame, self.render, self.blur, wanted, |frame, target| {
                post.compose_into(frame, target);
            });
        self.painter
            .upload(frame, &self.ui.list, &mut self.ui.atlas);
    }

    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, canvas: (u32, u32)) -> u32 {
        self.painter.quads(pass, &self.ui.list, canvas)
    }
}

/// The site's manifest entries, once fetched (the icons are found in them).
type Manifest = Rc<RefCell<Option<Rc<serde_json::Map<String, serde_json::Value>>>>>;

/// The game opened: what its saves carry on.
struct Playing {
    opened: Opened,
    /// Its autosave slot (id, name), once known.
    slot: Option<(String, String)>,
}

/// The shell's screens: the interface, its painter, what they show, and the errands under way.
pub struct ShellUi {
    /// The system's `prefers-reduced-motion` (the main loop's), with the setting: Reduce motion (`reduced`).
    pub system_still: bool,
    ui: Ui,
    painter: Painter,
    pub shell: Shell,
    done: Rc<RefCell<Vec<Done>>>,
    wake: Rc<dyn Fn()>,
    saves: Saves,
    link: Link,
    url: String,
    files: Object,
    playing: Option<Playing>,
    /// The game prepared behind the menus (the lot view `hidden`) or started: `host`'s entry (the latest save's id and
    /// time, a New game's request), the prepared save's record once opened. A save that failed to prepare is not tried
    /// again (Continue says why).
    host: Host,
    prepared: Option<Box<Opened>>,
    new_data: NewData,
    /// New game's five steps while they are up (U-07), over the menu's backdrop.
    setup: Option<super::setup::NewGame>,
    /// The renderer's picture size and the pixel ratio as last framed (New game's stage draws with them).
    render_ratio: ((u32, u32), f64),
    /// A New game's town whose picture the main menu is to show (its name), and the picture being taken (G-14).
    still_wanted: Option<String>,
    still_taking: bool,
    /// A New game's stretches as they end (ms from New game or Move in): told on the console once it is up.
    new_marks: Vec<(&'static str, f64)>,
    prepare_failed: Option<(String, f64)>,
    /// When the menu was last shown (ms): the game is prepared a moment later, as the TS waits for the menu to settle.
    menu_since: f64,
    /// The game is held by a menu (told to the sim).
    held: bool,
    text_focused: bool,
    saves_seen: Option<u32>,
    /// The page's downloads (A-05): the game's data streamed from the menu, which the stream pill shows.
    stream: Stream,
    next_image: u32,
    /// A file pick waiting: its id.
    picking: Option<u32>,
    shown: bool,
    /// When the game's autosave is next due, and when the crash save's details were last told (ms).
    /// `autosaved_at`: when it last autosaved (the wall clock, ms; a hidden page has no frames to tell the time by).
    autosaved_at: f64,
    autosave_at: f64,
    told_at: f64,
    /// The lot's first picture: frames since (the loading screen goes after a couple).
    since_shown: u32,
    keys: Vec<String>,
    /// The HUD over the game (U-03): its state, what it was last built from (the game's groups' generations and the
    /// town's choice), whether its icons were asked for, the session's pause menu as last seen.
    hud: Hud,
    hud_from: u64,
    hud_icons: bool,
    pause_seen: bool,
    /// The newest of the session's toasts handed to the screens' (its id; a new game counts from 0 again).
    toast_seen: u32,
    /// The game's lot view was told the canvas' size (it is made after the page's resize came: its picks and the
    /// HUD's projections need it).
    lot_sized: bool,
    /// A game was opened since the client last asked (`take_opened`: the Graphics setting is taken then).
    opened: bool,
    /// The canvas the backdrop was drawn for, and the size it is waiting to settle at (with when it came).
    backdrop_for: (u32, u32),
    resized: ((u32, u32), f64),
    /// The last `__shell` told (bench builds), and when.
    /// The site's assets, the icons' list (the manifest's entries, once fetched), the icons asked for, and the
    /// generations of the bubbles and room tags last laid over the game (G-12).
    assets: String,
    manifest: Manifest,
    icons_asked: std::collections::HashSet<String>,
    /// Creation's stage picture the painter has (`NewGame::creator_made`).
    creator_seen: u32,
    overlays_seen: (u64, u64, usize),
    /// Build mode's screens (U-04): their state, whether the game is in Build mode and what they were last built
    /// from, their icons asked for, the pictures' textures as the painter last took them.
    build: BuildUi,
    /// The planner (U-05) over the HUD, and what the session last said of it (open in Live, whose).
    planner: Planner,
    planner_seen: (bool, Option<f64>),
    build_seen: (bool, bool, u64),
    build_icons: bool,
    build_images: (bool, u32),
    /// The portraits' atlas given to the painter, and the faces answered when the screens were last built.
    faces_seen: (bool, u32),
    #[cfg(feature = "bench")]
    reported: (String, f64),
    /// F8 off the game: a report asked for (taken in the frame, with the renderer), and one being kept; the camera a
    /// reopened report's game opens with.
    report_asked: bool,
    reporting: bool,
    pose_due: Option<client_base::render_types::CameraPose>,
    restore_due: Option<String>,
    /// `&measure=1` (bench builds): the GPU's passes, frames and the interface's work since the screens last
    /// changed, in `__shell.measure`.
    #[cfg(feature = "bench")]
    measure: Option<Measure>,
}

/// A measure since the screens last changed (bench builds).
#[cfg(feature = "bench")]
#[derive(Default)]
struct Measure {
    key: String,
    since: f64,
    frames: u64,
    held: u64,
    /// Frames the interface built, and its build, layout and paint (ms) summed.
    built: u32,
    work: [f64; 3],
}

impl ShellUi {
    /// Reduce motion: the setting or the system's (the TS's `reducedMotion || matchMedia(...)`).
    pub fn reduced(&self) -> bool {
        self.system_still || self.shell.settings.reduced_motion
    }

    /// The face fetched from the site's `assets`, the painter's pipelines made, the backdrop drawn; the icons,
    /// the saves and the menu's still start coming.
    #[allow(clippy::too_many_arguments)]
    pub async fn new(
        gpu: &Gpu,
        link: &Link,
        url: &str,
        files: &Object,
        settings: client_base::settings::Settings,
        saves: Saves,
        wake: Rc<dyn Fn()>,
        keys: Vec<String>,
    ) -> Result<ShellUi, String> {
        if let Some(script) = worker::get(files, "job-worker.js").as_string() {
            lot_view::land_jobs(&script);
        }
        let module = worker::get(files, "client.wasm").as_string();
        let assets = module
            .as_deref()
            .and_then(|m| m.rsplit_once('/'))
            .map_or("", |m| m.0)
            .to_string();
        let font_url = format!("{assets}/fonts/Inter.ttf");
        let font = client_web::fetch::fetch_bytes(&font_url)
            .await
            .map_err(|e| format!("the interface's font {font_url}: {e:?}"))?;
        let text = crate::browser_text::text(font).ok_or("the interface's font is not a font")?;
        let painter = Painter::new(gpu, false).await;
        link.to_shell(&ToShell::Aria(Array::of1(&Array::of3(
            &2.into(),
            &font_url.as_str().into(),
            &text.family().into(),
        ))));
        let mut ui = Ui::new(text);
        // (The top bar's storey arrows: today's turn a back arrow, which a drawing cannot.)
        for (name, d) in [
            ("hud.up", "M6 15l6-6 6 6"),
            ("hud.down", "M6 9l6 6 6-6"),
            ("setup.arrow", "M5 12h14M13 6l6 6-6 6"),
            ("setup.tick", "M5 12.5l4.5 4.5L19 7.5"),
        ] {
            let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
            drawing.stroke(d, [0.0, 0.0, 0.0, 1.0], 2.0);
            ui.drawings.name(name, drawing);
        }
        ui.set_scale(settings.ui_scale as f32);
        let mut shell = Shell::new(settings);
        shell.date = Some(locale_date);
        // (New game opens its five steps; `?newgame[=<seed>]` still plays what they open with at once.)
        shell.new_game = true;
        if over_bench(url) {
            // (The bench's game is started by the loop, as on any bench page: the screens only lie over it.)
            shell.screen = Screen::Game;
        }
        let stream = lot_view::stream();
        stream.on_change(wake.clone());
        let me = ShellUi {
            system_still: false,
            ui,
            painter,
            shell,
            done: Rc::default(),
            wake,
            saves,
            link: link.clone(),
            url: url.to_string(),
            files: files.clone(),
            playing: None,
            host: Host::default(),
            prepared: None,
            new_data: Rc::default(),
            setup: None,
            render_ratio: ((1, 1), 1.0),
            new_marks: Vec::new(),
            still_wanted: None,
            still_taking: false,
            prepare_failed: None,
            menu_since: f64::INFINITY,
            held: false,
            text_focused: false,
            saves_seen: None,
            stream,
            next_image: FIRST_IMAGE,
            picking: None,
            shown: false,
            autosaved_at: f64::NEG_INFINITY,
            autosave_at: f64::INFINITY,
            told_at: f64::NEG_INFINITY,
            since_shown: 0,
            keys,
            hud: Hud::default(),
            hud_from: 0,
            hud_icons: false,
            pause_seen: false,
            toast_seen: 0,
            lot_sized: false,
            opened: false,
            backdrop_for: (0, 0),
            resized: ((0, 0), 0.0),
            assets,
            manifest: Rc::default(),
            icons_asked: ICONS.iter().map(|i| i.to_string()).collect(),
            creator_seen: 0,
            overlays_seen: (0, 0, 0),
            build: BuildUi::default(),
            planner: Planner::default(),
            planner_seen: (false, None),
            build_seen: (false, false, 0),
            build_icons: false,
            build_images: (false, 0),
            faces_seen: (false, 0),
            #[cfg(feature = "bench")]
            reported: (String::new(), 0.0),
            report_asked: false,
            reporting: false,
            pose_due: None,
            restore_due: None,
            #[cfg(feature = "bench")]
            measure: param(url, "measure").is_some().then(Measure::default),
        };
        me.icons(ICONS.map(String::from).to_vec());
        me.still();
        // Every game's files streamed in the background from the menu (`streamGameData`), but not on a bench page.
        if client_logic::bench_flags::bench(url.split_once('?').map_or("", |(_, q)| q)).is_none() {
            let (stream, url, assets) = (me.stream.clone(), me.url.clone(), me.assets.clone());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(why) = stream_game_data(&stream, &url, &assets).await {
                    web_sys::console::warn_1(
                        &format!("[stream] the game's data not streamed: {why}").into(),
                    );
                }
            });
        }
        // `?debugReport=<name>` (the dev server): New game at the report's step, or the report's game.
        if let Some(name) = param(url, "debugReport")
            .map(|n| String::from(js_sys::decode_uri_component(n).unwrap_or_else(|_| n.into())))
        {
            let saves = me.saves.clone();
            me.errand(
                async move { Done::Reopened(crate::debug::report::reopen(&name, &saves).await) },
            );
        }
        Ok(me)
    }

    /// An errand off the frame: its answer comes back as `Done` and wakes the loop.
    fn errand(&self, work: impl std::future::Future<Output = Done> + 'static) {
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let d = work.await;
            done.borrow_mut().push(d);
            wake();
        });
    }

    /// The icons `names` fetched (the manifest's list once) and handed to the interface's drawings.
    fn icons(&self, names: Vec<String>) {
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let (assets, cache) = (self.assets.clone(), self.manifest.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let known = cache.borrow().clone();
            let entries = match known {
                Some(entries) => entries,
                None => {
                    let Ok(manifest) = bundle::text(&format!("{assets}/manifest.json")).await
                    else {
                        return;
                    };
                    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&manifest) else {
                        return;
                    };
                    let entries = manifest["entries"]
                        .as_object()
                        .or(manifest.as_object())
                        .cloned()
                        .unwrap_or_default();
                    let entries = Rc::new(entries);
                    *cache.borrow_mut() = Some(entries.clone());
                    entries
                }
            };
            for name in names {
                let Some(file) = entries.get(&name).and_then(|e| e["url"].as_str()) else {
                    continue;
                };
                let (assets, file, done, wake) =
                    (assets.clone(), file.to_string(), done.clone(), wake.clone());
                // (All at once: the menu's icons come in together.)
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(svg) = bundle::text(&format!("{assets}/{file}")).await
                        && let Some(drawing) = Drawing::svg(&svg)
                    {
                        done.borrow_mut().push(Done::Icon(name, drawing));
                        wake();
                    }
                });
            }
        });
    }

    fn still(&self) {
        let url = self.url.clone();
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            // None kept yet (a first visit, or only the Rust client played: it keeps none before New game): the one
            // shipped with the game, as the TS's `FIRST_STILL` (`menu/still.jpg` at the site's root, beside `rs/`).
            let kept = match persist::load_still(&url).await {
                Some(kept) => Some(kept),
                None => {
                    let page = url.split(['?', '#']).next().unwrap_or(&url);
                    let dir = page[..page.rfind('/').map_or(0, |i| i + 1)].trim_end_matches('/');
                    let first = format!("{}/menu/still.jpg", &dir[..dir.rfind('/').unwrap_or(0)]);
                    client_web::fetch::fetch_bytes(&first)
                        .await
                        .ok()
                        .map(|b| (b, "Elmview".to_string()))
                }
            };
            let Some((bytes, name)) = kept else {
                return;
            };
            match blob(&bytes) {
                Ok(b) => match decode(b).await {
                    Ok(bitmap) => {
                        done.borrow_mut().push(Done::Still(bitmap, name));
                        wake();
                    }
                    Err(e) => web_sys::console::warn_2(&"[menu] its picture".into(), &e),
                },
                Err(e) => web_sys::console::warn_2(&"[menu] its picture".into(), &e),
            }
        });
    }

    /// The saves listed again.
    fn list(&self) {
        let saves = self.saves.clone();
        self.errand(async move {
            let began = worker::now();
            let list = saves.list().await;
            crate::debug::span("menu: saves", began, || {
                list.as_ref().ok().map(|l| format!("{} saves", l.len()))
            });
            Done::Saves(list)
        });
    }

    /// A browser-decoded picture as painter image `id`: its size.
    fn upload(&mut self, gpu: &Gpu, id: u32, bitmap: &JsValue) -> (f32, f32) {
        let side = |name: &str| {
            Reflect::get(bitmap, &name.into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0)
        };
        let (w, h) = (
            (side("width") as u32).max(1),
            (side("height") as u32).max(1),
        );
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui picture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        #[cfg(target_arch = "wasm32")]
        gpu.queue.copy_external_image_to_texture(
            &wgpu::CopyExternalImageSourceInfo {
                source: wgpu::ExternalImageSource::ImageBitmap(bitmap.clone().unchecked_into()),
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::CopyExternalImageDestInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
                color_space: wgpu::PredefinedColorSpace::Srgb,
                premultiplied_alpha: true,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if let Ok(close) =
            Reflect::get(bitmap, &"close".into()).and_then(|c| c.dyn_into::<Function>())
        {
            let _ = close.call0(bitmap);
        }
        let view = texture.create_view(&Default::default());
        self.painter.set_image(gpu, id, &view);
        (w as f32, h as f32)
    }

    /// An input event. Whether the shell's screens took it (else it is the game's, if one is shown and nothing
    /// holds it).
    pub fn event(&mut self, event: &Input) -> bool {
        // (In Build mode the pointer's tag and the dock's folding follow the pointer.)
        if self.build_seen.0
            && matches!(
                event,
                Input::Pointer {
                    kind: PointerKind::Move,
                    ..
                }
            )
        {
            self.ui.invalidate();
        }
        if input(&mut self.ui, event) {
            // (The canvas left for the interface's mirror over it: the stage is told too, as the TS's `pointerleave`
            // fires whatever it went onto; a tag it went onto keeps its lot hovered, `Stage::tag_hover`.)
            if let (
                Input::Pointer {
                    kind: PointerKind::Leave,
                    ..
                },
                Some(ng),
            ) = (event, self.setup.as_mut())
            {
                ng.event(event);
            }
            return true;
        }
        if let Some(ng) = self.setup.as_mut()
            && ng.event(event)
        {
            return true;
        }
        let Input::Key {
            down: true,
            repeat: false,
            code,
            editable: false,
            ..
        } = event
        else {
            return self.shell.screen != Screen::Game || self.shell.holds_game();
        };
        match code.as_str() {
            "Escape"
                if !(self.shell.screen == Screen::Game
                    && self.shell.pause.is_none()
                    && self.shell.overlay.is_none())
                    && self.shell.escape() =>
            {
                self.ui.invalidate();
                true
            }
            // (In the game the session's keys have it.)
            "F8" if self.shell.screen != Screen::Game => {
                self.report_asked = true;
                (self.wake)();
                true
            }
            "F3" => {
                self.shell.settings.show_fps = !self.shell.settings.show_fps;
                self.shell.asks.push(Ask::Settings);
                self.ui.invalidate();
                true
            }
            _ => self.shell.screen != Screen::Game || self.shell.holds_game(),
        }
    }

    /// What happened on a mirror element.
    pub fn hear(&mut self, event: &Array) {
        if let Some(heard) = heard(event) {
            self.ui.heard(heard);
        }
    }

    /// A file the shell read for a pick (`ToClient::File`): an import's.
    pub fn file(&mut self, id: u32, name: &str, bytes: &js_sys::ArrayBuffer) {
        if self.picking != Some(id) {
            return;
        }
        self.picking = None;
        if name.is_empty() {
            self.shell.importing = false;
            self.ui.invalidate();
            return;
        }
        let text = String::from_utf8_lossy(&js_sys::Uint8Array::new(bytes).to_vec()).into_owned();
        let (saves, url, files) = (self.saves.clone(), self.url.clone(), self.files.clone());
        self.errand(async move {
            let Some(record) = saves.parse_file(&text) else {
                return Done::Imported(Err("That file isn't an Idyll Lives save.".into()));
            };
            let content = match lot_view::content(&url).await {
                Ok(c) => c,
                Err(e) => return Done::Imported(Err(format!("Importing failed: {e}"))),
            };
            match check_save(&files, &content, &record.data).await {
                Ok(Some(problem)) => {
                    Done::Imported(Err(import_problem_text(problem, Some(&record.meta.name))))
                }
                Ok(None) => Done::Imported(
                    saves
                        .write(&record)
                        .await
                        .map(|()| record.meta.name.clone()),
                ),
                Err(e) => Done::Imported(Err(format!("Importing failed: {e}"))),
            }
        });
    }

    /// The save of the game in play, as `name` (an autosave into the game's slot when `auto`).
    /// The game saved: into a new slot under `name`, or (`auto`) into its autosave slot. `picture`: the game's view as
    /// the save is written (`LotView::request_picture`); without one it keeps the picture it had.
    fn save(
        &mut self,
        lot: &LotView,
        picture: Option<Promise>,
        name: String,
        quit: bool,
        auto: bool,
    ) {
        let (Some(playing), Some(asked)) = (&self.playing, lot.request_save()) else {
            return;
        };
        if auto {
            self.autosaved_at = js_sys::Date::now();
        }
        let story = &lot.story;
        let opened = &playing.opened;
        let (id, name) = match (&playing.slot, auto) {
            (Some((id, slot)), true) => (id.clone(), slot.clone()),
            _ => (persist::uuid(), name),
        };
        let household = if story.household.is_empty() {
            opened.record.meta.household.clone()
        } else {
            story.household.clone()
        };
        let meta = SaveMeta {
            id,
            name,
            household,
            members: story.members(),
            day: story.day,
            minute: story.minute,
            saved_at: 0.0,
            thumbnail: opened.record.meta.thumbnail.clone(),
            autosave: auto,
            game: Some(opened.game.clone()),
            too_new_for: None,
            failed_in: None,
        };
        let saves = self.saves.clone();
        self.errand(async move {
            let taken = match picture {
                Some(p) => JsFuture::from(p).await.ok().and_then(|url| url.as_string()),
                None => None,
            };
            let ok = match asked.await {
                Ok(data) => {
                    let mut record = SaveRecord { meta, data };
                    if taken.is_some() {
                        record.meta.thumbnail = taken;
                    }
                    record.meta.saved_at = js_sys::Date::now();
                    saves.write(&record).await
                }
                Err(e) => Err(e),
            };
            Done::Saved { ok, quit, auto }
        });
    }

    /// The page went hidden (`onLeave`): the game autosaves, at most once a minute (`LEAVE_AUTOSAVE_MS`), with the
    /// picture it had (a hidden page draws no frame).
    pub fn left(&mut self, lot: &LotView) {
        let due = js_sys::Date::now() - self.autosaved_at >= 60_000.0;
        if self.shell.screen == Screen::Game
            && self.shell.settings.autosave_minutes > 0.0
            && due
            && self.playing.as_ref().is_some_and(|p| p.slot.is_some())
        {
            self.save(lot, None, String::new(), false, true);
        }
    }

    /// The crash save's details told to the shell: the game's autosave slot, as of now.
    fn tell_playing(&self, lot: Option<&LotView>) {
        let meta = match (&self.playing, lot) {
            (
                Some(Playing {
                    opened,
                    slot: Some((id, name)),
                }),
                Some(lot),
            ) => {
                let story = &lot.story;
                let meta = SaveMeta {
                    id: id.clone(),
                    name: name.clone(),
                    household: if story.household.is_empty() {
                        opened.record.meta.household.clone()
                    } else {
                        story.household.clone()
                    },
                    members: story.members(),
                    day: story.day,
                    minute: story.minute,
                    saved_at: 0.0,
                    thumbnail: opened.record.meta.thumbnail.clone(),
                    autosave: true,
                    game: Some(opened.game.clone()),
                    too_new_for: None,
                    failed_in: None,
                };
                serde_json::to_string(&meta).unwrap_or_default()
            }
            _ => String::new(),
        };
        self.link.to_shell(&ToShell::Playing(meta));
    }

    /// The lot view of a save opened: its game started (paused until the session shows it).
    fn lot_of(&mut self, opened: &Opened, sim: &web_sys::MessagePort) -> LotView {
        // (The screens autosave on their own timer, below: the session's is off here until the two are one. G-10's
        // notes.)
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        let from = super::lot_view::Opened {
            meta: opened.record.meta.clone(),
            game: opened.game.clone(),
        };
        self.lot_sized = false;
        LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((Begin::Save(opened.record.data.clone()), Some(from))),
        )
    }

    /// The bench's `load(state)`: `state` started as Continue starts a save (the loading screen, then the game), not
    /// one of the player's.
    #[cfg(feature = "bench")]
    pub fn start_state(
        &mut self,
        now: f64,
        lot: &mut Option<LotView>,
        sim: &web_sys::MessagePort,
        state: String,
    ) {
        self.host.release();
        self.prepared = None;
        self.playing = None;
        self.tell_playing(None);
        self.shell.start_loading(now);
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        self.lot_sized = false;
        self.toast_seen = 0;
        *lot = Some(LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((client_game::host::Begin::Save(state), None)),
        ));
    }

    /// The game is on screen (its loading screen gone).
    #[cfg(feature = "bench")]
    pub fn in_game(&self) -> bool {
        self.shell.screen == Screen::Game
    }

    /// The screen and the dialog over it (the dev play log's `screen` lines).
    #[cfg(feature = "dev")]
    pub fn screen(&self) -> (Screen, Option<screens::Overlay>) {
        (self.shell.screen, self.shell.overlay)
    }

    /// A menu holds the game (the pause menu, a dialog): its frames' gaps are not stalls.
    #[cfg(feature = "dev")]
    pub fn holds(&self) -> bool {
        self.shell.holds_game()
    }

    /// The game of `opened` is the one played: its autosave slot asked for.
    fn playing_from(&mut self, opened: Opened) {
        let (saves, game, household) = (
            self.saves.clone(),
            opened.game.clone(),
            opened.record.meta.household.clone(),
        );
        self.errand(async move {
            match saves.autosave_slot(&game, &household).await {
                Ok((id, name)) => Done::Slot(id, name),
                Err(e) => Done::Failed(e),
            }
        });
        self.shell.game.household = opened.record.meta.household.clone();
        self.playing = Some(Playing { opened, slot: None });
        self.opened = true;
        self.toast_seen = 0;
    }

    /// The game prepared behind the menus let go (its save changed, went, or the settings did).
    fn unprepare(&mut self, lot: &mut Option<LotView>) {
        self.prepared = None;
        if self.host.prepared().is_some()
            && self.host.release()
            && lot.as_ref().is_some_and(|l| l.hidden)
        {
            *lot = None;
        }
    }

    /// The save prepared behind the menus (its id and time), if one is.
    fn prepared_save(&self) -> Option<(String, f64)> {
        match self.host.prepared()? {
            StartRequest::Load { save_id, saved_at } => Some((save_id.clone(), *saved_at)),
            StartRequest::New(_) => None,
        }
    }

    /// On the menu: the latest save's game prepared behind it once the menu has stood a moment (`App.svelte`'s
    /// `host.prepare`), and let go when the latest save is another or newer. Continue then only shows it.
    fn prepare(&mut self, now: f64, lot: &mut Option<LotView>) {
        if self.shell.screen != Screen::Menu || self.setup.is_some() {
            self.menu_since = f64::INFINITY;
            return;
        }
        if self.menu_since == f64::INFINITY {
            self.menu_since = now;
        }
        let latest = self
            .shell
            .latest
            .as_ref()
            .map(|m| (m.id.clone(), m.saved_at));
        if let Some(prepared) = self.prepared_save()
            && latest.as_ref() != Some(&prepared)
        {
            self.unprepare(lot);
        }
        // A prepared game that failed to start is let go: Continue opens it afresh and says why.
        if lot.as_ref().is_some_and(|l| {
            l.hidden && matches!(l.status(), Some(Status::Refused { .. } | Status::Gone(_)))
        }) {
            self.prepare_failed = self.prepared_save();
            self.host.release();
            self.prepared = None;
            *lot = None;
        }
        let Some(latest) = latest else { return };
        if self.host.prepared().is_some()
            || lot.is_some()
            || now - self.menu_since < PREPARE_AFTER_MS
            || self.prepare_failed.as_ref() == Some(&latest)
        {
            return;
        }
        let id = latest.0.clone();
        self.host.prepare(
            &StartRequest::Load {
                save_id: latest.0,
                saved_at: latest.1,
            },
            true,
        );
        let saves = self.saves.clone();
        self.errand(async move { Done::Prepared(saves.open(&id).await.map(Box::new)) });
    }

    /// Leaves the game for the menu.
    fn quit(&mut self, lot: &mut Option<LotView>) {
        *lot = None;
        self.playing = None;
        self.host.release();
        self.prepared = None;
        self.still_wanted = None;
        self.still_taking = false;
        self.held = false;
        self.since_shown = 0;
        self.autosave_at = f64::INFINITY;
        self.shell.to_menu();
        self.tell_playing(None);
        self.list();
    }

    /// New game as its steps open (`?newgame[=<seed>]`, until U-07's five steps are in): the world step 1 opens with
    /// for the seed (a random one without), its first household offered staying in its home, moved in
    /// (`host::default_world`, `host::default_request`), then started as Move in starts it (`start_new`).
    fn new_game(&mut self, now: f64, lot: &mut Option<LotView>) {
        self.leave_for_new(now, lot);
        let seed = param(&self.url, "newgame")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_else(|| (js_sys::Math::random() * 2147483648.0).floor());
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let say = |d: Done| {
                done.borrow_mut().push(d);
                wake();
            };
            say(Done::NewStep("Making the world", 0.02));
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let (code, job) = host::default_world(seed);
                let town = match jobs.ask(&job, None).await.map_err(|e| e.to_string())? {
                    client_game::jobs::TownResult::World(laid) => laid.draft,
                    _ => return Err("the town worker made something else".to_string()),
                };
                say(Done::NewStep("Choosing a household", 0.04));
                host::default_request(data, &code, &town)
                    .ok_or_else(|| "no household to play".to_string())
            };
            say(Done::NewRequest(made.await.map(Box::new)));
        });
    }

    /// Move in (U-07's step 4 calls this with its request; `new_game` with the steps' defaults): the game prepared
    /// behind the menus let go, the town's homes still for sale filled and the town file assembled in the town
    /// worker (`host::new_lot`), then its game started behind the loading screen.
    pub fn start_new(&mut self, now: f64, lot: &mut Option<LotView>, request: NewGameRequest) {
        if self.shell.screen != Screen::Loading {
            self.leave_for_new(now, lot);
        }
        let request = Box::new(request);
        self.host.start(&StartRequest::New(request.clone()), false);
        let seed = param(&self.url, "seed").and_then(|s| s.parse::<f64>().ok());
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let say = |d: Done| {
                done.borrow_mut().push(d);
                wake();
            };
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let mut random = js_sys::Math::random;
                let mut step =
                    |label: &'static str, value: f64| say(Done::NewStep(label, value as f32));
                // (The machine's graphics preset picks the tier in the TS; every preset is the full town today.)
                let tier = client_worldgen::people::tier_for(None);
                host::new_lot(jobs, data, &request, tier, seed, &mut random, &mut step).await
            };
            let made = made.await;
            say(Done::NewLot(request, made));
        });
    }

    /// `window.__townEditor.*` (bench builds): New game's town editor answers (U-07D).
    #[cfg(feature = "bench")]
    pub fn editor_hook(&mut self, name: &str, args: &str) -> Result<serde_json::Value, String> {
        match &mut self.setup {
            Some(ng) => ng.editor_hook(name, args),
            None => Err("New game's steps are not up".into()),
        }
    }

    /// New game's stage: the town file of its town (`key`) assembled for `request` (no homes filled), as Move in's.
    fn stage_lot(&mut self, key: String, request: NewGameRequest) {
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        self.errand(async move {
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let mut random = js_sys::Math::random;
                let tier = client_worldgen::people::tier_for(None);
                host::new_lot(
                    jobs,
                    data,
                    &request,
                    tier,
                    None,
                    &mut random,
                    &mut |_, _| {},
                )
                .await
            };
            Done::StageLot(key, made.await)
        });
    }

    /// Off the menu (or a game) for a New game: the game prepared behind the menus let go, the loading screen up.
    fn leave_for_new(&mut self, now: f64, lot: &mut Option<LotView>) {
        self.still_wanted = None;
        self.still_taking = false;
        self.host.release();
        self.prepared = None;
        *lot = None;
        self.playing = None;
        self.tell_playing(None);
        self.shell.start_loading(now);
        self.new_marks = vec![("asked", now)];
    }

    /// The lot view of a New game's town file: its game started (paused until the session shows it), a new game's
    /// own (its saves carry a new game id, the household's name).
    fn new_lot_view(&mut self, made: NewLot, sim: &web_sys::MessagePort) -> LotView {
        let game = persist::uuid();
        let opened = Opened {
            record: SaveRecord {
                meta: SaveMeta {
                    id: String::new(),
                    name: String::new(),
                    household: made.household.clone(),
                    members: Vec::new(),
                    day: 0.0,
                    minute: 0.0,
                    saved_at: 0.0,
                    thumbnail: None,
                    autosave: false,
                    game: Some(game.clone()),
                    too_new_for: None,
                    failed_in: None,
                },
                data: String::new(),
            },
            game,
        };
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        let from = super::lot_view::Opened {
            meta: opened.record.meta.clone(),
            game: opened.game.clone(),
        };
        self.lot_sized = false;
        let view = LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((
                Begin::Lot {
                    lot: made.lot,
                    seed: made.seed,
                },
                Some(from),
            )),
        );
        self.playing_from(opened);
        view
    }

    /// The asks of the last build, done.
    fn act(
        &mut self,
        now: f64,
        lot: &mut Option<LotView>,
        renderer: &mut Renderer,
        prefs: &mut client_game::persist::Prefs,
    ) {
        for ask in std::mem::take(&mut self.shell.asks) {
            match ask {
                Ask::Open(id) => {
                    self.playing = None;
                    self.tell_playing(None);
                    self.shell.start_loading(now);
                    // The game prepared behind the menus, if it is this save's: shown as it is.
                    let ready = match (self.prepared_save(), self.prepared.take()) {
                        (Some((p, at)), Some(opened))
                            if p == id && lot.as_ref().is_some_and(|l| l.hidden) =>
                        {
                            Some((opened, at))
                        }
                        _ => None,
                    };
                    match ready {
                        Some((opened, at)) => {
                            self.host.start(
                                &StartRequest::Load {
                                    save_id: id,
                                    saved_at: at,
                                },
                                true,
                            );
                            if let Some(l) = lot.as_mut() {
                                l.hidden = false;
                            }
                            self.playing_from(*opened);
                        }
                        None => {
                            self.host.release();
                            *lot = None;
                            let saves = self.saves.clone();
                            self.errand(async move {
                                Done::Opened(saves.open(&id).await.map(Box::new))
                            });
                        }
                    }
                }
                Ask::Delete(id) => {
                    self.unprepare(lot);
                    let saves = self.saves.clone();
                    self.errand(async move {
                        match saves.delete(&id).await {
                            Ok(()) => Done::Saves(saves.list().await),
                            Err(e) => Done::Failed(format!("Deleting failed: {e}")),
                        }
                    });
                }
                Ask::Export(id) => {
                    let saves = self.saves.clone();
                    self.errand(async move {
                        match saves.export(&id).await {
                            Ok(()) => Done::Saves(saves.list().await),
                            Err(e) => Done::Failed(format!("Exporting failed: {e}")),
                        }
                    });
                }
                Ask::Import => {
                    let id = (now as u32) | 1;
                    self.picking = Some(id);
                    self.shell.importing = true;
                    self.link.to_shell(&ToShell::PickFile {
                        id,
                        accept: ".json,application/json".into(),
                    });
                }
                Ask::Save { name, quit } => match lot {
                    Some(l) => {
                        let picture = l.request_picture(renderer, now);
                        self.save(l, picture, name, quit, false)
                    }
                    None => self.shell.busy = false,
                },
                Ask::Quit | Ask::Back => self.quit(lot),
                Ask::NewGame if param(&self.url, "newgame").is_some() => self.new_game(now, lot),
                Ask::NewGame => {
                    // (The stage's town plays on the one simulation: the game prepared behind the menu goes.)
                    self.unprepare(lot);
                    let (url, files, assets, kept) = (
                        self.url.clone(),
                        self.files.clone(),
                        self.assets.clone(),
                        self.new_data.clone(),
                    );
                    let data = async move { kept_data(&kept, &url, &files, &assets).await };
                    self.creator_seen = 0;
                    self.setup = Some(super::setup::NewGame::open(
                        &self.url,
                        data,
                        self.wake.clone(),
                    ));
                    // (Step 1's `__land`: the game's Land tab puts up its own.)
                    #[cfg(feature = "bench")]
                    self.link.to_shell(&ToShell::Hooks(
                        super::setup::LAND_HOOKS.map(String::from).to_vec(),
                    ));
                    self.ui.invalidate();
                }
                Ask::VoiceSample => lot_view::hear_sample(&self.shell.settings, self.wake.clone()),
                Ask::VoiceSpeedTest => {
                    lot_view::speed_test(&self.shell.settings, self.wake.clone())
                }
                Ask::LlmTest => lot_view::test_devices(
                    &self.shell.settings,
                    true,
                    &self.url,
                    self.link.clone(),
                    self.wake.clone(),
                ),
                Ask::LlmStop => lot_view::stop_device_test(),
                Ask::Lifespan(l) => {
                    if let Some(lot) = lot.as_mut() {
                        lot.play_set_this_game(Some(l), None);
                    }
                }
                Ask::PlayerMoves(m) => {
                    if let Some(lot) = lot.as_mut() {
                        lot.play_set_this_game(None, Some(m));
                    }
                }
                Ask::LoadState(text) => {
                    let saves = self.saves.clone();
                    self.errand(async move {
                        let record = client_base::saves_rules::pasted_state(
                            &text,
                            "Pasted state",
                            js_sys::Date::now(),
                        );
                        Done::Pasted(match record {
                            Ok(r) => saves.write(&r).await.map(|()| r.meta.id),
                            Err(e) => Err(e),
                        })
                    });
                }
                Ask::CopyState => {
                    if let Some(answer) = lot.as_ref().and_then(LotView::request_save) {
                        let link = self.link.clone();
                        self.errand(async move {
                            Done::Copied(answer.await.map(|text| {
                                link.to_shell(&client_web::worker::ToShell::ClipboardWrite(text));
                            }))
                        });
                    }
                }
                Ask::LlmSample => {
                    lot_view::write_sample(&self.shell.settings, &self.url, self.wake.clone())
                }
                Ask::Settings => {
                    // (A game prepared with the settings before is prepared again with these.)
                    self.unprepare(lot);
                    self.apply(renderer, prefs);
                    // The game being played takes them too (`applySettings`): free will, super speed, the camera's
                    // watching; the sound, the voices and the HUD read the session's. (The screens autosave on their
                    // own timer: the session's stays off, as at the game's start.)
                    if let Some(l) = lot.as_mut()
                        && l.play_settings(client_base::settings::Settings {
                            autosave_minutes: 0.0,
                            ..self.shell.settings.clone()
                        })
                    {
                        renderer.gate.scene_changed();
                    }
                }
            }
        }
    }

    /// Whether a game was opened since this was last asked.
    pub fn take_opened(&mut self) -> bool {
        std::mem::take(&mut self.opened)
    }

    /// The settings as the screens left them: written, and what applies live applied.
    fn apply(&mut self, renderer: &mut Renderer, prefs: &mut client_game::persist::Prefs) {
        let s = self.shell.settings.clone();
        self.ui.set_scale(s.ui_scale as f32);
        renderer.set_resolution(s.resolution);
        renderer.set_fps_cap(s.fps_cap);
        crate::debug::report::standing("settings", serde_json::to_value(&s).unwrap_or_default());
        prefs.set_settings(s);
        self.ui.invalidate();
    }

    /// What came back from the errands, into the screens.
    fn take(&mut self, now: f64, gpu: &Gpu, lot: &mut Option<LotView>, sim: &web_sys::MessagePort) {
        let done = std::mem::take(&mut *self.done.borrow_mut());
        for d in done {
            self.ui.invalidate();
            match d {
                Done::Saves(Ok(list)) => {
                    let saves = self.saves.clone();
                    // Their pictures, each once.
                    for save in &list {
                        if let Some(url) = save.thumbnail.clone()
                            && !self.shell.thumbs.contains_key(&save.id)
                        {
                            self.shell.thumbs.insert(save.id.clone(), (0, 0.0, 0.0));
                            let id = save.id.clone();
                            self.errand(async move {
                                match decode_url(&url).await {
                                    Ok(bitmap) => Done::Image(id, bitmap),
                                    Err(_) => Done::Failed(String::new()),
                                }
                            });
                        }
                    }
                    self.shell.saves_error.clear();
                    self.shell.set_saves(list, |m| saves.playable(m));
                }
                Done::Saves(Err(e)) => {
                    self.shell.saves_error = e.clone();
                    self.shell.load_error = e;
                    self.shell.set_saves(Vec::new(), |_| false);
                }
                Done::Opened(Ok(opened)) => {
                    *lot = Some(self.lot_of(&opened, sim));
                    self.playing_from(*opened);
                }
                Done::Prepared(Ok(opened)) => {
                    let id = &opened.record.meta.id;
                    let wanted = self.prepared.is_none()
                        && self.prepared_save().is_some_and(|(p, _)| p == *id);
                    if wanted && lot.is_none() && self.shell.screen == Screen::Menu {
                        let mut prepared = self.lot_of(&opened, sim);
                        prepared.hidden = true;
                        *lot = Some(prepared);
                        self.prepared = Some(opened);
                    }
                }
                Done::Prepared(Err(_)) => {
                    self.prepare_failed = self.prepared_save();
                    self.host.release();
                }
                Done::NewStep(label, value) => {
                    if self.shell.screen == Screen::Loading && value > self.shell.progress {
                        self.shell.progress = value;
                        self.shell.progress_label = label.into();
                    }
                }
                Done::NewRequest(Ok(request)) => {
                    self.new_marks.push(("world and household", now));
                    // (Not if the player went back meanwhile, or another game was started.)
                    if self.shell.screen == Screen::Loading
                        && self.host.live().is_none()
                        && lot.is_none()
                    {
                        self.start_new(now, lot, *request);
                    }
                }
                Done::NewRequest(Err(e)) | Done::NewLot(_, Err(e)) => {
                    if self.shell.screen == Screen::Loading && self.shell.failed.is_none() {
                        self.shell.failed = Some(("Couldn't start the game".into(), e));
                    }
                }
                Done::NewLot(request, Ok(made)) => {
                    let town = request.town.name.clone();
                    let asked = StartRequest::New(request);
                    self.new_marks.push(("town file", now));
                    if self.host.live() == Some(&asked)
                        && lot.is_none()
                        && self.shell.screen == Screen::Loading
                    {
                        self.still_wanted = Some(town);
                        *lot = Some(self.new_lot_view(made, sim));
                    }
                }
                Done::StageLot(key, made) => {
                    // (A town file for a town no longer asked for, one edited again meanwhile, starts no game: its
                    // game would take the simulation from the one asked for, U-07D.)
                    if let Some(ng) = self.setup.as_mut().filter(|ng| ng.stage.is(&key)) {
                        match made {
                            // (An edited town: its game started in the place of the one on screen, U-07H.)
                            Ok(made) if ng.stage.in_place(&key) => {
                                ng.stage.restart(&key, sim, made.lot, made.seed);
                            }
                            Ok(made) => {
                                let view = Box::new(LotView::start_with(
                                    &self.url,
                                    sim,
                                    self.wake.clone(),
                                    (self.shell.settings.clone(), self.saves.clone()),
                                    &self.link,
                                    Some((
                                        Begin::Lot {
                                            lot: made.lot,
                                            seed: made.seed,
                                        },
                                        None,
                                    )),
                                ));
                                ng.stage.start(&key, view, now);
                            }
                            Err(why) => ng.stage_failed(&key, &why),
                        }
                    }
                }
                Done::Opened(Err(e)) => {
                    self.shell.failed = Some(("Couldn't open this save".into(), e));
                }
                Done::Slot(id, name) => {
                    if let Some(p) = &mut self.playing {
                        p.slot = Some((id, name));
                    }
                    self.told_at = f64::NEG_INFINITY;
                }
                Done::Refused(notice) => {
                    self.shell.failed = Some(("Couldn't open this save".into(), notice));
                }
                Done::Saved { ok, quit, auto } => {
                    self.shell.busy = false;
                    match ok {
                        Ok(()) if auto => {
                            // (The slot's picture is a new one: the list reads it again.)
                            if let Some(Playing {
                                slot: Some((id, _)),
                                ..
                            }) = &self.playing
                            {
                                self.shell.thumbs.remove(id);
                            }
                        }
                        Ok(()) => {
                            self.shell.toast("Game saved", now, TOAST_MS);
                            if quit {
                                self.quit(lot);
                            } else {
                                self.shell.pause = Some(screens::Pause::Main);
                            }
                        }
                        Err(e) => self
                            .shell
                            .toast(&format!("Saving failed: {e}"), now, TOAST_MS),
                    }
                    self.list();
                }
                Done::Failed(e) => {
                    if !e.is_empty() {
                        self.shell.load_error = e;
                    }
                }
                Done::Pasted(Ok(id)) => {
                    self.shell.pasted.clear();
                    self.shell.asks.push(Ask::Open(id));
                }
                Done::Pasted(Err(e)) => self.shell.state_error = e,
                Done::Copied(Ok(())) => self.shell.toast("Game state copied", now, TOAST_MS),
                Done::Copied(Err(e)) => {
                    self.shell
                        .toast(&format!("Couldn't copy the game state: {e}"), now, 6000.0)
                }
                Done::Imported(got) => {
                    self.shell.importing = false;
                    match got {
                        Ok(name) => {
                            self.shell.toast(
                                &format!("Imported \u{201c}{name}\u{201d}"),
                                now,
                                TOAST_MS,
                            );
                            self.list();
                        }
                        Err(e) => self.shell.load_error = e,
                    }
                }
                Done::Image(id, bitmap) => {
                    let image = self.next_image;
                    self.next_image += 1;
                    let (w, h) = self.upload(gpu, image, &bitmap);
                    self.shell.thumbs.insert(id, (image, w, h));
                }
                Done::StillKept => {
                    self.still_taking = false;
                    if !self.new_marks.is_empty() {
                        self.new_marks.push(("menu picture", now));
                    }
                    if let Some(l) = lot.as_mut() {
                        l.end_still();
                    }
                    // (The menu shows it from now on.)
                    self.still();
                }
                Done::Still(bitmap, name) => {
                    let image = self.next_image;
                    self.next_image += 1;
                    let (w, h) = self.upload(gpu, image, &bitmap);
                    self.shell.still = Some((image, w, h));
                    self.shell.still_name = name;
                }
                Done::Icon(name, drawing) => {
                    self.ui.drawings.name(&name, drawing);
                }
                Done::Reported(done) => {
                    self.reporting = false;
                    let said = match done {
                        Ok(path) => format!("Debug report saved: {path}"),
                        Err(why) => {
                            web_sys::console::error_1(
                                &format!("[debug] report failed: {why}").into(),
                            );
                            format!("Couldn't save the debug report: {why}")
                        }
                    };
                    self.shell.toast(&said, now, 6000.0);
                }
                // (Opened as New game opens, then set as the report had it: `act`, `restore_due`.)
                Done::Reopened(Ok(crate::debug::report::Reopen::NewGame(text))) => {
                    self.restore_due = Some(text);
                    self.shell.asks.push(Ask::NewGame);
                }
                Done::Reopened(Ok(crate::debug::report::Reopen::Save(id, camera))) => {
                    let f = |k: &str| camera[k].as_f64();
                    let t = |i: usize| camera["target"][i].as_f64();
                    self.pose_due = (|| {
                        Some(client_base::render_types::CameraPose {
                            alpha: f("alpha")?,
                            beta: f("beta")?,
                            radius: f("radius")?,
                            target: [t(0)?, t(1)?, t(2)?],
                        })
                    })();
                    self.shell.asks.push(Ask::Open(id));
                }
                Done::Reopened(Err(why)) => {
                    web_sys::console::error_1(&format!("[debug] {why}").into());
                    self.shell.toast(&why, now, 6000.0);
                }
            }
        }
    }

    /// The interface's frame at `now`, before the renderer's; the game's start, hold and saves. Whether another
    /// frame is wanted without waiting for a message.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        now: f64,
        size: &Size,
        renderer: &mut Renderer,
        lot: &mut Option<LotView>,
        sim: &web_sys::MessagePort,
        prefs: &mut client_game::persist::Prefs,
        pipelines: Option<&(
            client_render::pipelines::Layouts,
            client_render::pipelines::Set,
        )>,
    ) -> bool {
        let mut more = false;
        let (rw, rh, _) = renderer.render_size();
        self.render_ratio = ((rw, rh), size.pixel_ratio);
        // The saves: read again whenever they changed (and at first).
        let changed = self.saves.changed.get();
        if self.saves_seen != Some(changed) {
            self.saves_seen = Some(changed);
            self.list();
        }
        self.take(now, &renderer.gpu, lot, sim);
        self.act(now, lot, renderer, prefs);
        // `?debugReport=<name>` of a New game step's report: the steps just opened set as it had them (in place: a
        // `NewGame` is ~37 kB with its stage's `LotView` boxed, ~157 kB before; this frame's stack is the client's).
        if let (Some(text), Some(ng)) = (self.restore_due.as_deref(), self.setup.as_mut()) {
            if let Err(why) = ng.restore(text) {
                self.setup = None;
                self.shell
                    .toast(&format!("That debug report's New game: {why}"), now, 6000.0);
            }
            self.restore_due = None;
        }
        self.prepare(now, lot);
        // New game's steps: what they asked done (Move in starts the game), the town worker's answers taken in.
        if self.shell.screen != Screen::Menu {
            self.setup = None;
        }
        let mut setup_icons = Vec::new();
        if let Some(ng) = &mut self.setup {
            let before = ng.shown;
            let menu = ng.ui.asks.contains(&client_ui::screens::setup::Ask::Menu);
            let request = ng.act(now, &self.link);
            for t in std::mem::take(&mut ng.te.toasts) {
                self.shell.toast(&t, now, 4000.0);
            }
            ng.faces.shading = self.shell.settings.shading;
            more |= ng.tick(now, renderer, pipelines, &self.assets);
            let canvas = (size.width, size.height, self.ui.scale());
            let render = self.render_ratio.0;
            more |= ng.stage_frame(
                now,
                renderer,
                pipelines,
                &self.link,
                (canvas, render),
                (
                    self.system_still || self.shell.settings.reduced_motion,
                    &mut self.ui.text,
                ),
            );
            // Creation (U-07F): its stage, its picture to the painter, a voice's sample, its icons.
            more |= ng.creator_frame(
                now,
                renderer,
                f64::from(self.ui.scale()),
                f64::from(render.0) / size.width.max(1.0),
            );
            if ng.creator_made != self.creator_seen
                && let Some(view) = ng.creator_view()
            {
                self.painter.set_image(
                    &renderer.gpu,
                    client_ui::screens::setup::CREATOR_IMAGE,
                    view,
                );
                self.creator_seen = ng.creator_made;
            }
            ng.voices_on = self.shell.settings.voices;
            if let Some((text, voice)) = ng.hear.take() {
                super::lot_view::say(&self.shell.settings, text, voice, self.wake.clone());
            }
            setup_icons = std::mem::take(&mut ng.icons);
            if let (false, Some(view)) = (
                ng.faces_shown,
                ng.faces.work.as_ref().map(|w| &w.atlas.view),
            ) {
                self.painter
                    .set_image(&renderer.gpu, live::PORTRAITS_IMAGE, view);
                ng.faces_shown = true;
                self.faces_seen.0 = false;
            }
            if ng.shown != before || ng.faces.answered != self.faces_seen.1 {
                self.faces_seen.1 = ng.faces.answered;
                self.ui.invalidate();
            }
            if menu {
                self.setup = None;
                self.ui.invalidate();
            } else if let Some(request) = request {
                self.setup = None;
                self.start_new(now, lot, request);
            }
        }
        setup_icons.retain(|k| self.icons_asked.insert(k.clone()));
        if !setup_icons.is_empty() {
            self.icons(setup_icons);
        }
        // (The stage's town file the steps asked for.)
        if let Some((key, request)) = self.setup.as_mut().and_then(|ng| ng.stage_ask.take()) {
            self.stage_lot(key, request);
        }
        if std::mem::take(&mut self.report_asked)
            && !self.reporting
            && self.shell.screen != Screen::Game
        {
            self.basic_report(now, size, renderer);
        }
        // The game: its loading, the screen's step and the bar, then its state as the screens say it.
        if let (Some(l), false) = (lot.as_mut(), self.lot_sized) {
            self.lot_sized = true;
            l.event(&Input::Resize {
                width: size.width,
                height: size.height,
                device_width: size.device_width,
                device_height: size.device_height,
                pixel_ratio: size.pixel_ratio,
            });
        }
        // (A game prepared behind the menus is not the game's until Continue shows it.)
        if let Some(l) = lot.as_mut().filter(|l| !l.hidden) {
            match l.status() {
                Some(Status::Refused { problem, message }) if self.shell.failed.is_none() => {
                    self.shell.failed = Some(("Couldn't open this save".into(), message.clone()));
                    if let (Some(problem), Some(p)) = (problem, &self.playing) {
                        let (saves, meta) = (self.saves.clone(), p.opened.record.meta.clone());
                        self.errand(
                            async move { Done::Refused(saves.refuse(&meta, problem).await) },
                        );
                    }
                }
                Some(Status::Gone(why))
                    if self.shell.screen == Screen::Loading && self.shell.failed.is_none() =>
                {
                    self.shell.failed = Some(("Couldn't start the game".into(), why));
                }
                _ => {}
            }
            if self.shell.screen == Screen::Loading && self.shell.failed.is_none() {
                let (value, label) = l.progress();
                let value = value.max(self.shell.progress);
                if value != self.shell.progress || label != self.shell.progress_label {
                    self.shell.progress = value;
                    self.shell.progress_label = label.into();
                    self.ui.invalidate();
                }
                // A New game's town pictured for the main menu behind the loading screen, as the TS's `keepStill(false)`.
                if l.shown()
                    && self.still_wanted.is_some()
                    && !self.new_marks.is_empty()
                    && self
                        .new_marks
                        .last()
                        .is_some_and(|m| m.0 != "first picture")
                {
                    self.new_marks.push(("first picture", now));
                }
                if l.shown()
                    && let Some(name) = self.still_wanted.take()
                    && let Some(picture) =
                        l.begin_still(renderer, (size.width, size.height), size.pixel_ratio, now)
                {
                    self.still_taking = true;
                    let url = self.url.clone();
                    self.errand(async move {
                        let taken = JsFuture::from(picture)
                            .await
                            .ok()
                            .and_then(|u| u.as_string());
                        if let Some(bytes) = match taken {
                            Some(u) => client_web::fetch::fetch_bytes(&u).await.ok(),
                            None => None,
                        } {
                            persist::keep_still(&url, &bytes, "image/jpeg", &name).await;
                        }
                        Done::StillKept
                    });
                }
                if l.shown() && !self.still_taking {
                    self.since_shown += 1;
                    // (A couple of frames of the lot under the screen before it goes: nothing seen half-built.)
                    if self.since_shown > 2 {
                        self.shell.screen = Screen::Game;
                        if let Some(pose) = self.pose_due.take() {
                            l.set_pose(&pose);
                        }
                        self.autosave_at = now + self.shell.settings.autosave_minutes * 60_000.0;
                        self.autosaved_at = js_sys::Date::now();
                        if let Some(p) = self
                            .playing
                            .as_ref()
                            .filter(|p| !p.opened.record.meta.id.is_empty())
                        {
                            let (saves, meta) = (self.saves.clone(), p.opened.record.meta.clone());
                            wasm_bindgen_futures::spawn_local(
                                async move { saves.opened(&meta).await },
                            );
                        }
                        self.host.ready();
                        if let Some(&(_, from)) = self.new_marks.first() {
                            self.new_marks.push(("game up", now));
                            let told: Vec<String> = self.new_marks[1..]
                                .iter()
                                .map(|(k, at)| format!("{k} {:.0}", at - from))
                                .collect();
                            web_sys::console::info_1(
                                &format!("[host] new game (ms from the ask): {}", told.join(", "))
                                    .into(),
                            );
                            self.new_marks.clear();
                        }
                        self.ui.invalidate();
                    }
                }
                more = true;
            }
            let g = &mut self.shell.game;
            // This game's lifespan and moving, as Settings opens with them (it keeps a pick while open).
            if self.shell.overlay != Some(screens::Overlay::Settings)
                && let Some(this) = l.play_this_game()
            {
                (g.lifespan, g.player_moves) = this;
            }
            let story = &l.story;
            if (g.day, g.minute) != (story.day, story.minute) && self.shell.pause.is_some() {
                (g.day, g.minute) = (story.day, story.minute);
                if !story.household.is_empty() {
                    g.household.clone_from(&story.household);
                }
                self.ui.invalidate();
            } else if self.shell.pause.is_none() {
                (g.day, g.minute) = (story.day, story.minute);
                if !story.household.is_empty() {
                    g.household.clone_from(&story.household);
                }
            }
            // A menu holds the game.
            let hold = self.shell.holds_game();
            if hold != self.held && self.shell.screen == Screen::Game {
                self.held = hold;
                l.set_paused(hold);
            }
            if self.shell.screen == Screen::Game {
                // The game's autosave (`autosaveMinutes`; never while a menu holds it).
                if self.shell.settings.autosave_minutes > 0.0 && now >= self.autosave_at && !hold {
                    self.autosave_at = now + self.shell.settings.autosave_minutes * 60_000.0;
                    if self.playing.as_ref().is_some_and(|p| p.slot.is_some()) {
                        let picture = l.request_picture(renderer, now);
                        self.save(l, picture, String::new(), false, true);
                    }
                }
                if now - self.told_at >= PLAYING_MS {
                    self.told_at = now;
                    self.tell_playing(Some(l));
                }
            }
        }
        // The backdrop, drawn for the canvas once its size has settled for a moment (a window being dragged
        // stretches the last one meanwhile); only while it shows.
        let device = (size.device_width, size.device_height);
        if device.0 > 0 && device != self.backdrop_for && self.shell.screen != Screen::Game {
            if device != self.resized.0 {
                self.resized = (device, now);
            }
            if now - self.resized.1 >= BACKDROP_SETTLE_MS || self.backdrop_for == (0, 0) {
                self.backdrop_for = device;
                let began = worker::now();
                for (id, w, h, pixels) in screens::backdrop_images(device.0, device.1) {
                    self.painter.set_pixels(&renderer.gpu, id, w, h, &pixels);
                }
                crate::debug::span("menu: backdrop", began, || {
                    Some(format!("{}x{}", device.0, device.1))
                });
                self.shell.backdrop = true;
                self.ui.invalidate();
            } else {
                more = true;
            }
        }
        // The stream pill (`streamState`: shown 4 s more once the plan is in) and the overlay's rows.
        let st = self.stream.snapshot();
        let pill = &mut self.shell.stream;
        let (done, total) = (st.done as u32, st.total as u32);
        if (done, total, st.active, st.label.as_str())
            != (pill.done, pill.total, pill.active, pill.label.as_str())
        {
            if pill.active && !st.active {
                pill.hide_at = Some(now + STREAM_HIDE_MS);
            }
            (pill.done, pill.total, pill.active, pill.label) = (done, total, st.active, st.label);
            self.ui.invalidate();
        }
        if pill.hide_at.is_some_and(|at| now < at) {
            more = true;
        } else if pill.hide_at.take().is_some() {
            self.ui.invalidate();
        }
        if self.shell.settings.show_fps {
            let rows = perf_rows(renderer, &self.ui);
            if rows != self.shell.perf {
                self.shell.perf = rows;
                self.ui.invalidate();
            }
            more = true;
        }
        // (A toast goes when its time is up: one more build then.)
        if !self.shell.toasts.is_empty() {
            self.ui.invalidate();
            more = true;
        }
        // Settings > Voices: the voice model and its speed test, read while the page is open or the test runs (its
        // frames are these, so they keep coming).
        if self.shell.overlay == Some(screens::Overlay::Settings) || self.shell.voice.testing {
            let v = lot_view::voice_tryout(&mut prefs.local, worker::now());
            more |= v.testing || v.sampling || v.state == screens::VoiceState::Loading;
            if v != self.shell.voice {
                self.shell.voice = v;
                self.ui.invalidate();
            }
            let l = lot_view::llm_tryout(&self.shell.settings);
            more |= l.testing || l.writing || l.state == screens::VoiceState::Loading;
            if l != self.shell.llm {
                self.shell.llm = l;
                self.ui.invalidate();
            }
        }
        // The model's device test, run on its own when its lines are chosen; what it found applied to the settings.
        if let Some((text, ms)) =
            lot_view::llm_follow(&mut self.shell.settings, &self.url, &self.link, &self.wake)
        {
            self.shell.toast(&text, now, f64::from(ms));
            self.shell.asks.push(Ask::Settings);
        }
        self.shell.wall = js_sys::Date::now();
        self.ui.set_reduced_motion(self.reduced());
        // Glass over the game's picture or New game's stage; on the menu its tint alone (no picture is composed under it).
        let staged = self.setup.as_ref().is_some_and(|ng| ng.stage_up());
        self.ui.set_glass(
            (lot.as_ref().is_some_and(LotView::shown) || staged) && !renderer.diag.has("noglass"),
        );
        let canvas = Canvas {
            width: size.width as f32,
            height: size.height as f32,
            ratio: size.pixel_ratio as f32,
        };
        // The bubbles and room tags over the game (G-12), under the screens; their icons fetched as they are named.
        let over = (self.shell.screen == Screen::Game)
            .then(|| lot.as_ref().and_then(LotView::overlays))
            .flatten();
        let mut icon_ids = std::collections::HashMap::new();
        if let Some((bubbles, tags)) = over {
            let mut missing = Vec::new();
            for key in bubbles.shown().map(|b| &b.key).filter(|k| !k.is_empty()) {
                match self.ui.drawings.named(key) {
                    Some(id) => {
                        icon_ids.insert(key.clone(), id);
                    }
                    None if self.icons_asked.insert(key.clone()) => missing.push(key.clone()),
                    None => {}
                }
            }
            if !missing.is_empty() {
                self.icons(missing);
            }
            let seen = (bubbles.generation, tags.generation, icon_ids.len());
            if seen != self.overlays_seen {
                self.overlays_seen = seen;
                self.ui.invalidate();
            }
        }
        // Build mode's screens (U-04): their icons once, a build when what they show changed.
        let playing = lot
            .as_ref()
            .filter(|l| self.shell.screen == Screen::Game && l.shown());
        if let Some(l) = playing {
            if !self.build_icons
                && let Some(content) = l.content()
            {
                self.build_icons = true;
                let missing: Vec<String> = BuildUi::icons(content)
                    .into_iter()
                    .filter(|k| self.icons_asked.insert(k.clone()))
                    .collect();
                self.icons(missing);
            }
            if let Some(seen) = l.build_state()
                && seen != self.build_seen
            {
                self.build_seen = seen;
                self.ui.invalidate();
            }
            if self.build.pending(now) {
                self.ui.invalidate();
            }
            // (A face come in: the HUD shows it.)
            let answered = l.faces.borrow().answered;
            if answered != self.faces_seen.1 {
                self.faces_seen.1 = answered;
                self.ui.invalidate();
            }
        } else {
            (self.build_seen.0, self.build_seen.1) = (false, false);
        }
        let blueprints = match playing {
            Some(_) if self.build_seen.0 => blueprints_of(prefs),
            _ => Vec::new(),
        };
        self.build.before(&self.ui);
        let (tips, clock24h, reduced) = (
            self.shell.settings.tips_seen.clone(),
            self.shell.settings.clock24h,
            self.reduced(),
        );
        let build = &mut self.build;
        let shell = &mut self.shell;
        let icon = |key: &str| icon_ids.get(key).copied();
        let build_on = playing.is_some() && self.build_seen.0;
        let ui = &mut self.ui;
        let hud = &mut self.hud;
        let planner = &mut self.planner;
        let mut planner_seen = self.planner_seen;
        let mut planner_icons = Vec::new();
        let in_game = shell.screen == Screen::Game;
        let filters = TAG_KINDS.map(|k| prefs.tag_shown(k));
        let mut hud_more = false;
        let mut hud_from = self.hud_from;
        let mut pause_seen = self.pause_seen;
        let mut toast_seen = self.toast_seen;
        let mut want_icons = None;
        let shown = lot.as_ref().is_some_and(LotView::shown);
        let size = [canvas.width / ui.scale(), canvas.height / ui.scale()];
        let scale = ui.scale();
        // (`?hud=0`: the game without its HUD, as the TS's `hud=0`: the measures' baseline.)
        let hud_on = param(&self.url, "hud") != Some("0");
        let played = lot
            .as_mut()
            .filter(|_| in_game && shown && hud_on)
            .and_then(|l| {
                l.hud(size, scale, |session, picture, seen, over, host| {
                    // The session's pause menu is the shell's: opened by the Escape ladder or the bar's button, closed by
                    // the shell's screens.
                    let asked = session.game.live.pause_menu;
                    if asked != pause_seen {
                        pause_seen = asked;
                        shell.pause = asked.then_some(screens::Pause::Main);
                    } else if shell.pause.is_some() != asked {
                        session.game.live.pause_menu = shell.pause.is_some();
                        pause_seen = shell.pause.is_some();
                    }
                    // The session's toasts (what the simulation refused, a blueprint kept, the voices stepping down) are
                    // the screens': each shown once, the same words afresh rather than twice.
                    for t in session
                        .game
                        .toasts
                        .list
                        .iter()
                        .filter(|t| t.id > toast_seen && t.actions.is_empty())
                    {
                        shell.toasts.retain(|shown| shown.text != t.text);
                        shell.toast(&t.text, now, (t.until - now).max(0.0));
                        ui.invalidate();
                    }
                    toast_seen = session
                        .game
                        .toasts
                        .list
                        .iter()
                        .map(|t| t.id)
                        .fold(toast_seen, u32::max);
                    if !self.hud_icons {
                        want_icons = Some(live::icons(session.content()));
                    }
                    if hud.dots_due(now, &session.game) {
                        let dots = session
                            .map_dots(seen)
                            .into_iter()
                            .map(|d| live::Dot {
                                x: d.x,
                                z: d.z,
                                mine: d.mine,
                            })
                            .collect();
                        hud.set_dots(now, dots);
                    }
                    hud.run(session);
                    // The planner: the session opens it (the bar, a card, P) and shuts it (Escape's ladder, Build mode).
                    let live_now = &session.game.live;
                    let want = (
                        live_now.planner_open
                            && live_now.mode == client_game::state::GameMode::Live,
                        live_now.planner_for,
                    );
                    if want != planner_seen {
                        planner_seen = want;
                        if want.0 {
                            planner.show(want.1);
                        } else if planner.open {
                            // (An edit not yet sent goes first, as the TS's `close`.)
                            planner.close(now);
                        }
                        ui.invalidate();
                    }
                    if planner.due(now) {
                        ui.invalidate();
                    }
                    let view = live::View {
                        game: &session.game,
                        content: session.content(),
                        town_hud: &session.town_hud,
                        town_map: &session.town_map,
                        settings: &session.settings,
                        picture,
                        filters,
                    };
                    let mut measure = |text: &str, size: f32, weight: u16| {
                        ui.text
                            .shape(
                                text,
                                client_ui::text::Style::new(size, weight),
                                None,
                                client_ui::text::Flow::Line,
                            )
                            .width
                    };
                    let ticked = hud.tick(now, &view, &mut measure);
                    // (A coin's sound for money in, a falling one for money out.)
                    if let Some(gain) = hud.take_coin() {
                        build_screens::Host::sound(
                            session,
                            if gain { "moneyIn" } else { "moneyOut" },
                        );
                    }
                    // (Built again when the game's state it reads changed: a group's generation, the town's choice.)
                    let g = &session.game;
                    let from = [
                        g.clock.generation(),
                        g.people.generation(),
                        g.place.generation(),
                        g.live.generation(),
                        g.build.generation(),
                        g.debug.generation(),
                        g.toasts.generation(),
                    ]
                    .iter()
                    .fold(0u64, |h, x| h.wrapping_mul(31).wrapping_add(*x))
                    .wrapping_add(
                        session
                            .town_hud
                            .chosen
                            .as_ref()
                            .map_or(0, |c| c.title.len() as u64 + 1),
                    )
                    .wrapping_add(session.town_map.pick.map_or(0, |p| p as u64 + 7) << 20)
                    .wrapping_add(
                        u64::from(filters.iter().fold(0u8, |m, f| m * 2 + u8::from(*f))) << 40,
                    );
                    if ticked || from != hud_from {
                        hud_from = from;
                        ui.invalidate();
                    }
                    let out = ui.frame(now, canvas, worker::now, &mut |b| {
                        // (What a press of the last build asked is done on the game before this one is built.)
                        client_game::overlays::build(
                            b,
                            over.0,
                            over.1,
                            icon_ids.len() as u64,
                            &icon,
                        );
                        hud.run(session);
                        let view = live::View {
                            game: &session.game,
                            content: session.content(),
                            town_hud: &session.town_hud,
                            town_map: &session.town_map,
                            settings: &session.settings,
                            picture,
                            filters,
                        };
                        live::hud(b, hud, &view);
                        if planner.open {
                            planner_view(
                                b,
                                planner,
                                session,
                                clock24h,
                                &mut planner_icons,
                                &|id| host.faces.borrow_mut().uv(id),
                            );
                        }
                        if build_on {
                            host.build_view(
                                &session.game,
                                &tips,
                                clock24h,
                                reduced,
                                &blueprints,
                                |v| build_screens::build_mode(b, build, v, now),
                            );
                        }
                        screens::screen(b, shell);
                    });
                    hud.run(session);
                    for cmd in planner.take() {
                        planner_do(session, cmd);
                    }
                    hud_more =
                        hud.pending() || hud.map.settling() || planner.pending() || session.asked();
                    out
                })
            });
        self.hud_from = hud_from;
        self.pause_seen = pause_seen;
        self.toast_seen = toast_seen;
        self.planner_seen = planner_seen;
        planner_icons.retain(|k| self.icons_asked.insert(k.clone()));
        if !planner_icons.is_empty() {
            self.icons(planner_icons);
        }
        if let Some(names) = want_icons {
            self.hud_icons = true;
            self.icons(names);
        }
        for kind in self.hud.take_tag_toggles() {
            prefs.toggle_tag(kind);
            self.ui.invalidate();
        }
        // The town map's land, drawn for the view it settled on.
        if let Some((drawing, w, h, view)) = self.hud.map.land() {
            let pixels = drawing.pixels(w, h);
            self.painter
                .set_pixels(&renderer.gpu, live::MAP_IMAGE, w, h, &pixels);
            self.hud.map.shown(view);
            self.ui.invalidate();
            hud_more = true;
        }
        let shell = &mut self.shell;
        let setup = &mut self.setup;
        let out = match played {
            Some(out) => out,
            None => self.ui.frame(now, canvas, worker::now, &mut |b| {
                if let Some((bubbles, tags)) =
                    lot.as_ref().and_then(LotView::overlays).filter(|_| in_game)
                {
                    client_game::overlays::build(b, bubbles, tags, icon_ids.len() as u64, &icon);
                }
                match setup.as_mut() {
                    Some(ng) => {
                        // (Without the menu's picture of another town.)
                        // (The stage's town, once up, instead of the backdrop.)
                        if !ng.stage_up() {
                            let still = shell.still.take();
                            screens::backdrop(b, shell);
                            shell.still = still;
                        }
                        client_ui::screens::setup::screen(b, &mut ng.ui);
                    }
                    None => screens::screen(b, shell),
                }
            }),
        };
        more |= hud_more;
        // What Build mode's screens asked: done on the game; tips seen kept; the pictures' textures to the painter.
        if let Some(l) = lot.as_mut().filter(|_| self.shell.screen == Screen::Game) {
            more |= l.build_after(
                &mut self.build,
                prefs,
                now,
                f64::from(self.ui.scale()),
                f64::from(canvas.ratio),
            );
            let p = l.pictures.borrow();
            if let (false, Some(view)) = (self.build_images.0, p.atlas()) {
                self.painter.set_image(&renderer.gpu, PICTURES_IMAGE, view);
                self.build_images.0 = true;
            }
            if let (false, Some(view)) = (self.faces_seen.0, l.faces.borrow().atlas()) {
                self.painter
                    .set_image(&renderer.gpu, live::PORTRAITS_IMAGE, view);
                self.faces_seen.0 = true;
            }
            if p.stage_made != self.build_images.1
                && let Some(view) = p.stage_view()
            {
                self.painter.set_image(&renderer.gpu, STAGE_IMAGE, view);
                self.build_images.1 = p.stage_made;
            }
        } else {
            self.build_images = (false, 0);
            if self.setup.is_none() {
                self.faces_seen.0 = false;
            }
        }
        for tip in self.build.tips() {
            self.shell.settings.tips_seen.push(tip);
            self.shell.asks.push(Ask::Settings);
        }
        if out.changed {
            renderer.gate.interface_changed();
        }
        if !out.ops.is_empty() {
            self.link.to_shell(&ToShell::Aria(encode(&out.ops)));
        }
        let focused = self.ui.text_focused();
        if focused != self.text_focused {
            self.text_focused = focused;
            self.link.to_shell(&ToShell::Rules {
                keys: self.keys.clone(),
                text_focused: focused,
            });
        }
        // (Bench builds: the screens' state as `window.__shell`, for the tools; a measure's at most twice a second.)
        #[cfg(feature = "bench")]
        {
            if out.changed
                && let Some(m) = &mut self.measure
            {
                m.built += 1;
                for (sum, ms) in m.work.iter_mut().zip(self.ui.work) {
                    *sum += ms;
                }
            }
            let mut report = self.report();
            if let Some(l) = lot.as_ref() {
                report["build"] = l.build_report();
            }
            // (Whether the world's sound is made, and the mixer's voices playing: none in New game's steps.)
            report["sound"] = super::sound::with(
                |h| serde_json::json!({ "world": h.world().is_some(), "playing": h.mixer.stat(2) }),
            )
            .unwrap_or_default();
            if let Some(ng) = &self.setup {
                report["setup"] = ng.report();
            }
            if let Some(m) = &mut self.measure {
                let s = &self.shell;
                let key = format!(
                    "{:?} {:?} {:?} {}",
                    s.screen, s.pause, s.overlay, s.settings.show_fps
                );
                if key != m.key {
                    renderer.timing.restart();
                    *m = Measure {
                        key,
                        since: now,
                        frames: renderer.stats.frames,
                        held: renderer.stats.held,
                        ..Measure::default()
                    };
                }
                let built = f64::from(m.built.max(1));
                report["measure"] = serde_json::json!({
                    "key": m.key, "secs": (now - m.since) / 1000.0,
                    "frames": renderer.stats.frames - m.frames, "held": renderer.stats.held - m.held,
                    "gpu": crate::bench::report::gpu_passes(renderer), "cpuMs": renderer.stats().cpu_ms,
                    "built": m.built, "build": m.work[0] / built, "layout": m.work[1] / built, "paint": m.work[2] / built,
                    "quads": self.ui.list.len(),
                });
                more = true;
            }
            let report = report.to_string();
            let due = self.measure.is_none() || now - self.reported.1 >= 500.0;
            if report != self.reported.0 && due {
                self.link.to_shell(&ToShell::Mirror {
                    name: "__shell".into(),
                    json: report.clone(),
                });
                self.reported = (report, now);
            }
        }
        // Asks of this build are done in the next frame.
        // (New game's asks too: what a press asked is done in the next frame, which nothing else may ask for.)
        let setup_asked = self.setup.as_ref().is_some_and(|ng| !ng.ui.asks.is_empty());
        more | out.more | setup_asked | !self.shell.asks.is_empty()
            || !self.done.borrow().is_empty()
    }

    /// Pass 14 over the game's picture.
    pub fn over<'a>(&'a mut self, render: (u32, u32), ratio: f64) -> impl Top + 'a {
        Over {
            painter: &mut self.painter,
            ui: &mut self.ui,
            render,
            blur: GLASS_BLUR * ratio as f32,
        }
    }

    /// The frame without the game's picture (the menu): the canvas cleared, the interface over it.
    pub fn draw_alone(&mut self, frame: &mut Frame) {
        let canvas = frame.gpu.size();
        if let Some(ng) = &mut self.setup {
            ng.draw(frame);
            // (New game's stage: its town under the screens, as the game's picture under the HUD.)
            let (render, ratio) = self.render_ratio;
            let mut top = Over {
                painter: &mut self.painter,
                ui: &mut self.ui,
                render,
                blur: GLASS_BLUR * ratio as f32,
            };
            if ng.draw_stage(frame, Some(&mut top)) {
                return;
            }
        }
        self.painter.fit(frame.gpu, canvas, GLASS_BLUR);
        self.painter
            .upload(frame, &self.ui.list, &mut self.ui.atlas);
        let view = frame.view;
        let mut pass = frame.pass(
            "present",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.12,
                            g: 0.16,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        let draws = self.painter.quads(&mut pass, &self.ui.list, canvas);
        drop(pass);
        frame.drew(draws);
    }

    /// After a drawn frame: the page's loading screen goes once the interface is on the canvas.
    pub fn drawn(&mut self) {
        if !self.shown && !self.ui.list.is_empty() {
            self.shown = true;
            self.link.to_shell(&ToShell::Shown);
        }
    }

    /// A `__land` hook (bench builds): New game's land stage answers it while the steps are up. Whether it did.
    #[cfg(feature = "bench")]
    pub fn land_hook(&mut self, id: u32, name: &str, args: &str) -> bool {
        let link = self.link.clone();
        self.setup
            .as_mut()
            .is_some_and(|ng| ng.land_hook(id, name, args, &link))
    }

    /// The HUD's cost rules, counted (`__gameStats().session.hud`).
    #[cfg(feature = "bench")]
    pub fn hud_stats(&self) -> serde_json::Value {
        let c = &self.hud.counts;
        serde_json::json!({
            "placePolls": c.place_polls, "mapDots": c.map_dots, "cameraMoves": c.camera_moves,
            "cameraStill": c.camera_still, "tagLayouts": c.tag_layouts, "tagSkips": c.tag_skips,
            "tagMeasures": c.tag_measures, "builds": c.builds, "quietBuilds": c.quiet_builds,
            "tags": self.hud.tags.shown().0, "tagsShown": self.hud.tags.shown().1, "tagsNear": self.hud.tags.near,
        })
    }

    /// A debug report off the game (F8 on the menu, New game's steps, the loading screen: `host.basicReport`): a
    /// picture of New game's stage when it is drawn, at the canvas' CSS size times the pixel ratio (at most 2).
    #[inline(never)]
    fn basic_report(&mut self, now: f64, size: &Size, renderer: &mut Renderer) {
        self.reporting = true;
        let scale = size.pixel_ratio.min(2.0);
        let shot = (
            (size.width * scale).round().max(1.0) as u32,
            (size.height * scale).round().max(1.0) as u32,
        );
        let ng = self.setup.as_mut();
        let step = ng
            .as_ref()
            .map(|ng| format!("{:?}", ng.ui.step).to_lowercase());
        let new_game = ng.as_ref().and_then(|ng| ng.report_part());
        let picture = ng
            .and_then(|ng| ng.stage_view())
            .and_then(|l| l.request_picture_sized(renderer, shot, now));
        let ui = serde_json::json!({ "screen": step.unwrap_or_else(|| format!("{:?}", self.shell.screen).to_lowercase()),
            "overlay": self.shell.overlay.map(|o| format!("{o:?}")), "crash": null, "fatal": null });
        let report = crate::debug::report::basic(
            self.url.clone(),
            (size.width, size.height, size.pixel_ratio),
            crate::debug::report::renderer_json(renderer),
            serde_json::to_value(&self.shell.settings).unwrap_or_default(),
            ui,
            picture,
            new_game,
        );
        self.errand(async move { Done::Reported(report.await) });
    }

    /// The bench's report (the screen, the saves, the game), for the tools.
    #[cfg(feature = "bench")]
    fn report(&self) -> serde_json::Value {
        let s = &self.shell;
        serde_json::json!({
            "screen": format!("{:?}", s.screen), "overlay": s.overlay.map(|o| format!("{o:?}")),
            "pause": s.pause.map(|p| format!("{p:?}")), "saves": s.saves.as_ref().map(Vec::len),
            "latest": s.latest.as_ref().map(|l| l.id.clone()), "progress": s.progress, "failed": s.failed,
            "day": s.game.day, "minute": s.game.minute, "household": s.game.household,
            "slot": self.playing.as_ref().and_then(|p| p.slot.as_ref().map(|s| s.0.clone())),
            "quads": self.ui.list.len(), "still": s.still_name,
        })
    }
}

/// The performance overlay's rows from the renderer's numbers (`PerfOverlay.svelte`'s main-thread part; the sim's,
/// the voice's and the threads' rows come with the session, G-10).
fn perf_rows(renderer: &Renderer, ui: &Ui) -> Vec<(String, String)> {
    let s = renderer.stats();
    let row = |a: &str, b: String| (a.to_string(), b);
    vec![
        row("Client thread", String::new()),
        row("Backend", s.backend.to_string()),
        row("Preset", s.preset.to_string()),
        row(
            "Resolution",
            format!(
                "{}×{} · {:.0}%",
                s.render_width,
                s.render_height,
                s.render_scale * 100.0
            ),
        ),
        row("Display", format!("{:.0} Hz", s.refresh_hz)),
        row("FPS", format!("{:.0}", s.fps)),
        row("Frame", format!("{:.1} ms", s.frame_ms)),
        row("Frame work", format!("{:.1} ms", s.cpu_ms)),
        row(
            "GPU",
            s.gpu_ms.map_or("n/a".into(), |ms| format!("{ms:.1} ms")),
        ),
        row("Draw calls", renderer.stats.last.draws.to_string()),
        row("Held frames", renderer.stats.held.to_string()),
        row(
            "Interface",
            format!(
                "{} quads · {:.2} ms",
                ui.list.len(),
                ui.work[0] + ui.work[1] + ui.work[2]
            ),
        ),
    ]
}
