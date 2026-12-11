//! The lot view: the village save's home lot, lit by the game's clock in the Soft look,
//! until the session plays a game. The content and the save are fetched and the game started in the sim
//! worker (through the bridge); once it runs, the home plot is the view, and the first world with its meshes is built
//! into the lot: the simulation's floors and walls, the things on the plot from their model files and finishes
//! (`client_render::lot`). The camera is the game's (`client_scene::camera::PlayCamera`: the orbit's drags, wheel and
//! keys, the town view's planes and haze), or takes the bench's held pose and hour.
//!
//! `?bench=<scene>` takes that bench save (`bench/<scene>.json.gz`), else `village`. The models and finishes come
//! from `../assets/` (`manifest.json` and its packs); the compressed copies (models, the GPU-ready maps) from
//! `optimized.json` beside it, or at `?opt=<url>` (`cargo serve` without `--dir` serves `cargo assets`' maps there,
//! models as sources). A model without a file is left out, a map without a GPU-ready copy drawn white.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::lens::{DEFAULT_ORBIT, LENS, TOWN_FROM, TOWN_FULL, TOWN_MAX, WALL_HEIGHT};
use client_base::protocol_build::ItemPlacement;
use client_base::protocol_town::WorldSize;
use client_base::quality::QualitySettings;
use client_base::render_types::{CameraPose, Shading, ViewRect, WallMode};
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row, storey_shown};
use client_base::url::Url;
use client_game::bridge::{SimBridge, Source, Status, World, merge_content};
use client_game::host::Begin;
use client_render::assets::sky::SkyFile;
use client_render::assets::{ktx2, model};
use client_render::contents::{self, Contents, PlotView};
use client_render::frame::{Diag, Frame, Renderer};
use client_render::gpu::instances::flags;
use client_render::ground::paths::Painter;
use client_render::ground::{Ground, Looks};
use client_render::haze::LandHaze;
use client_render::lamps::{self, LampRooms, RoomLight};
use client_render::lawn::{LawnParts, ground_grid};
use client_render::lot::{Camera, Light, Lot, Scene, Surface, mat};
use client_render::pipelines::{Layouts, Set};
use client_render::plants::Plants;
use client_render::policy::lamp_shadows::ShadowView;
use client_render::policy::lamps::{GlowLight, LampHooks, Lamps as Levels};
use client_render::rooms::mark_rooms;
use client_render::water::Water;
use client_render::world::datum::Datum;
use client_render::world::jobs::{Frames, Turns};
use client_render::world::ladder::{Builds, Seen};
use client_render::world::lighting::LightSteps;
use client_render::world::watch::{PlotFinder, ShadowFollow, Watch};
use client_scene::camera::play::key_code;
use client_scene::camera::{NoWorld, PlayCamera};
use client_scene::focus::{Roam, StreamCamera};
use client_scene::model_entry::ModelEntryX;
use client_scene::objects::LotWorld;
use client_web::bundle;
use client_web::events::{ALT, CTRL, Input, META, PointerKind};
use client_web::fetch::gunzip;
use client_web::stream::Stream;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::rc::Rc;

mod birds;
mod camera;
/// The garden birds as the lot view keeps them.
type BirdLife = client_scene::birds::Birds<birds::BirdDraw, birds::Manifest>;
mod build_mode;
mod faces;
mod frame;
mod gallery;
mod house;
mod land;
mod land_parts;
mod lights;
mod lot_made;
mod outdoors;
pub(super) mod overview;
mod pictures;
mod play;
mod room_lights;
#[cfg(feature = "dev")]
use gallery::dev_page;
use gallery::{Gallery, Pose, gallery};
pub use land_parts::land_jobs;
use land_parts::*;
pub use play::Opened;
use room_lights::*;
pub use story::Story;
#[cfg(target_arch = "wasm32")]
mod llm_try;
#[cfg(feature = "bench")]
mod previews;
mod residents;
mod rides;
mod save_picture;
mod start;
mod storeys;
mod story;
mod stream_rank;
mod street;
mod sync;
#[cfg(target_arch = "wasm32")]
mod voices;
#[cfg(not(target_arch = "wasm32"))]
#[path = "lot_view/voices_native.rs"]
mod voices;
#[cfg(all(target_arch = "wasm32", feature = "bench"))]
pub(crate) use llm_try::bench as llm_bench;
#[cfg(target_arch = "wasm32")]
pub use llm_try::{
    follow as llm_follow, stop_device_test, test_devices, tryout as llm_tryout, write_sample,
};
#[cfg(feature = "bench")]
pub use voices::thread_stats as voice_threads;
pub use voices::{
    Site as VoiceSite, download_mb as voice_download_mb, hear_sample, say, saying,
    set_site as set_voice_site, speed_test, tryout as voice_tryout,
};
#[cfg(not(target_arch = "wasm32"))]
pub use voices::{llm_follow, llm_tryout, stop_device_test, test_devices, write_sample};

/// The bench's camera paths: radius, tilt, seconds a turn.
const ORBIT_PATH: (f64, f64, f64) = (24.0, 0.9, 40.0);
const WIDE_PATH: (f64, f64, f64) = (80.0, 0.95, 90.0);
/// The bench's mirror path: the eye's distance from the glass, the orbit's radius and height angle, the turn from
/// straight in front, the swing either side of it and its period (s).
const MIRROR_PATH: (f64, f64, f64, f64, f64, f64) = (4.4, 6.0, 0.8, -0.4, 0.2, 20.0);
/// The bench's roaming camera: m/s, the eye's distance and height angle, the loop's inset from the town's edge (m), a
/// stop of `hold` s every `every` s.
const ROAM: (f64, f64, f64, f64, f64, f64) = (12.0, 30.0, 0.95, 30.0, 8.0, 2.0);
/// The bench's street eye (radius, beta) and the town view's zoom period (s).
const STREET: (f64, f64) = (22.0, 1.2);
const ZOOM_PERIOD: f64 = 60.0;
/// The bench's camera angle at the start.
const START_ALPHA: f64 = -PI * 0.62;
/// A streaming street's planning slice a frame (ms) and its upload budget a frame (bytes).
const STREAM_SLICE_MS: f64 = 4.0;
const STREAM_BYTES: usize = 4 << 20;
/// How often who is up in the neighbours' houses is looked for (ms; the street redraws their windows at most once a
/// second: `Street::set_up`).
const NEIGHBOURS_EVERY_MS: f64 = 250.0;
/// The ground's stand-in reaches this far round the plot (m).
const GROUND: f32 = 400.0;
/// The town view's blend over which the town's ground map comes in.
const TOWN_FADE: f64 = 0.03;
/// The sun map's square reaches this far past the plot's corners.
const SHADOW_MARGIN: f64 = 10.0;
/// The stand-in ground's tone over `material.ground` (its grass map is grey: the land's colour tones it, as
/// it does an avenue's median).
const LAWN: &str = "#6A8640";
const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query
        .split(['&', '#'])
        .filter_map(|p| p.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}

/// Whether the page shows the lot: every page but the probes'.
/// What the game's life draws by chance: the bench's dice in a bench build (fixed-step runs repeat), else the browser's.
fn dice() -> f64 {
    #[cfg(feature = "bench")]
    return crate::bench::dice();
    #[cfg(not(feature = "bench"))]
    js_sys::Math::random()
}

pub fn asked(url: &str) -> bool {
    param(url, "probe").is_none()
}

/// The manifests' entries by key (later packs over earlier ones), every file named in them absolute; the compressed
/// copies' index (source URL -> copy URL; source URL -> GPU-ready map URL).
#[derive(Default)]
pub(super) struct Assets {
    /// The manifests as fetched (address, JSON): the residents' registry is made of them.
    manifests: Vec<(String, Value)>,
    pub(super) entries: HashMap<String, Value>,
    /// The entries' keys in the manifests' order, each where it first came: the gallery's
    /// default list is in it.
    order: Vec<String>,
    copies: HashMap<String, String>,
    maps: HashMap<String, String>,
    /// The model files read so far, by model key: a lot built again (another lot in view) reads only what is new.
    files: RefCell<HashMap<String, model::LoadedFile>>,
}

thread_local! {
    /// The maps read so far, by name, up to `MAPS_KEPT` bytes, for every lot view of the thread (New game's land
    /// stage, its town stage and the game read most of the same): most of a neighbour's lot's are the last lot's.
    static MAPS_READ: RefCell<HashMap<String, Rc<ktx2::Ktx2>>> = RefCell::default();
}

/// A lot's scene, its maps' files, its middle and reach, its lights, its contents, its house's placements each with
/// its storey (`house::add`) and its garden dressing as the birds read it.
type Built = (
    Scene,
    Vec<(String, Rc<ktx2::Ktx2>)>,
    [f32; 3],
    f32,
    LotLamps,
    Option<Contents>,
    Option<LawnParts>,
    (
        Vec<(usize, f64)>,
        Vec<client_scene::nature::PlantPlacement>,
        house::Kept,
    ),
);

/// The world, its plot, the looks, the manifests and the things the lot was made of.
type MadeOf = (
    Rc<World>,
    [f64; 4],
    client_scene::house::HouseLooks,
    Rc<Assets>,
    Vec<build_mode::Thing>,
    Option<usize>,
);

/// What comes from the network, filled by the tasks the lot starts.
#[derive(Default)]
struct Loading {
    bridge: Option<SimBridge>,
    content: Option<Content>,
    /// The content as the simulation was started with it: New game's stage starts another game of an edited town on
    /// it in place (`stage_restart`).
    content_text: Option<Rc<str>>,
    /// The stored save the game was opened from (`?save=`, `?continue`); None: a bench save.
    opened: Option<play::Opened>,
    /// The content's window styles (the index has none).
    windows: Vec<client_base::content_types_b::WindowStyleDef>,
    assets: Option<Assets>,
    /// The lot made of the first world with meshes, and its maps' files, waiting for the GPU.
    scene: Option<Built>,
    /// The gallery's camera, made with its scene.
    pose: Option<Pose>,
    /// What runs on a dev page's scene (its residents), made with it.
    #[cfg(feature = "dev")]
    running: Option<crate::dev::Running>,
    /// What a dev page writes over its scene, made with it.
    #[cfg(feature = "dev")]
    words: Option<crate::dev::labels::Words>,
    /// A big world's ground and its water with the clouds' band's picture, made with the lot's scene.
    ground: Option<Land>,
    /// Its plants, their templates in the lot's scene.
    plants: Option<Plants>,
    /// What the lot was made of, for Build mode: the world, its plot, the looks, the manifests, the things.
    made: Option<MadeOf>,
    /// The sky file, until the lot takes it, and whether it is still being fetched.
    sky: Option<SkyFile>,
    sky_due: bool,
    error: Option<String>,
    /// The running build ended without a scene: given up for a newer lot (`Some(true)`), or failed.
    ended: Option<bool>,
    /// The last build off the frame: its thread time (ms), the turns it gave, its longest stretch between two (ms).
    paced: (f64, u32, f64),
}

/// What the frame tells a running build (`world::jobs`): its slice now (ms; 0: none), and to stop for a newer lot.
#[derive(Default)]
struct Pacing {
    slice: Cell<f64>,
    stop: Cell<bool>,
}

/// What the build ladder reads of `world` (`world::ladder`): its parts, shared.
fn seen_of(world: &World) -> Seen {
    Seen {
        width: world.width,
        depth: world.depth,
        storeys: world.storeys,
        storey_depth: world.storey_depth,
        basement: world.basement,
        lot_version: world.lot_version,
        objects: world.objects.clone(),
        sims: world.sims.clone(),
        garages: world.garages.clone(),
        porches: world.porches.clone(),
        porch_pieces: world.porch_pieces.clone(),
        meta: world.meta.clone(),
    }
}

/// The lot's things that opened or closed, or grew, patched in place: their clips follow on from here (no build).
fn patch(
    contents: &mut Option<Contents>,
    content: &Option<Rc<Content>>,
    view: &Option<PlotView>,
    things: &[Rc<client_base::protocol_build::ObjectPlacement>],
) -> bool {
    let (Some(c), Some(content), Some(view), false) = (contents, content, view, things.is_empty())
    else {
        return false;
    };
    let things: Vec<_> = things.iter().map(|o| (**o).clone()).collect();
    c.objects.patch(content, &things, view);
    true
}

/// The lot view's state between frames.
pub struct LotView {
    /// What the game says of itself for the screens: the clock, who lives where.
    pub story: Story,
    /// Prepared behind the menus (the latest save): its game loads and its lot is built,
    /// but it takes no input, plays nothing and draws nothing until Continue shows it.
    pub hidden: bool,
    loading: Rc<RefCell<Loading>>,
    wake: Rc<dyn Fn()>,
    viewed: bool,
    /// The plot in view as the simulation was last asked for it (x, z, w, d).
    viewing: Option<[f64; 4]>,
    /// The region the game was started viewing (`stage_restart`): its first world has that region's meshes, so the
    /// same region is not asked for again.
    started_viewing: Option<[f64; 4]>,
    /// The newest world for the view with its meshes.
    world: Option<Rc<World>>,
    /// The house's placements on the lot, each with its storey, and the storey the lot shows (None: a lot just made).
    storeys: Vec<(usize, f64)>,
    storey_shown: Option<f64>,
    /// When the gates last swung (ms; `Street::swing_gates`).
    gates_at: f64,
    /// The house's door leaves, and the doors and gates heard opening or falling shut since the world's sound last
    /// looked.
    doors: Vec<house::HouseDoor>,
    /// The viewed house's roof ridge and top, for the doves (`roof_ridge`).
    ridge: (Vec<f64>, Option<f64>),
    /// The closed parts' lids (placement, storey) and the walls (low) and storey in view they were last put for.
    lids: Vec<(usize, f64)>,
    lids_at: LidsAt,
    /// The house's roofs (placement, storey under it), and whether they show over the storeys in view (with
    /// the walls up and the camera past `ROOF_MIN_DISTANCE` or walking; drawn whole from the town view they all show).
    roofs: Vec<(usize, f64)>,
    roof_up: bool,
    pub(super) doors_heard: Vec<client_base::render_types::DoorSound>,
    /// The house in view drawn whole from the town view (past `TOWN_FROM`): walls up, roof on, every
    /// storey from the ground up, the things in its rooms left out.
    whole: bool,
    /// The house's garden dressing as placed (`decor_plants`), where the birds live.
    garden: Rc<Vec<client_scene::nature::PlantPlacement>>,
    /// What each world costs: patched, its residents built again, or built; one build at a time.
    builds: Builds<Rc<World>>,
    /// The frames a build gives turns to, what it is told, and the build of the next lot's view and residents.
    frames: Frames,
    pacing: Rc<Pacing>,
    next: Option<(PlotView, Rc<World>, Option<residents::Life>)>,
    /// A world whose residents alone differ, until they can be built again; they are being built again.
    sims_due: Option<Rc<World>>,
    sims_running: bool,
    /// The manifests and the house's looks, kept for every build.
    assets: Option<Rc<Assets>>,
    looks: Option<client_scene::house::HouseLooks>,
    /// The roaming camera's share: the chunks round it, the plot under it, the simulation's
    /// full-detail area, the sun map's square; `stream`: a big world's (its builds take the roaming slice).
    roam: Roam,
    finder: PlotFinder,
    watch: Watch,
    shadow: ShadowFollow,
    stream: bool,
    /// The lot the roaming camera asked for and when (ms), then when its lot was on screen; the switches so far: ms
    /// until the lot was drawn, and until its residents were in too.
    focus_asked: Option<(f64, f64, Option<f64>)>,
    focus_switches: Vec<[f64; 2]>,
    /// The viewed lot's pad (`world::datum`), the light's steps and the game's speed (the snapshot's).
    datum: Datum,
    light: LightSteps,
    speed: f64,
    /// The simulation was told to stand (the bench's freeze).
    sim_frozen: bool,
    /// The residents the town view draws as movers this frame (`Life::far_people`).
    town_people: Vec<(f64, f64, f64, String, bool)>,
    /// The last build: off the frame (thread ms, turns given, longest stretch), on the GPU (ms).
    build_ms: (f64, u32, f64, f64),
    /// Things patched in place so far (opened, closed, grown).
    patched_things: u32,
    /// The gallery's scene is being built.
    building: bool,
    /// The street round the lot (made with the first view), the cutaway it was last cut by, the snapshot's
    /// weekday, `?stream=1` (today's `STREAM_FLAG`: the street streamed round the camera in any world).
    street: Option<Rc<RefCell<client_render::street::Street>>>,
    street_cut: Option<(u32, bool, bool)>,
    weekday: f64,
    stream_flag: bool,
    /// The files still to stream ranked by where the camera is, at every watch (a game's: `stream_rank`).
    stream_rank: stream_rank::StreamRank,
    /// `?street=0` (a bench build): no street, to measure what it costs.
    no_street: bool,
    /// The street's share of a frame (ms): the most, and the frames it took over 8 ms.
    street_ms: (f64, u32),
    lot: Option<Lot>,
    /// A big world's ground once on the GPU with the lot, and the path renderer its maps are drawn by.
    ground: Option<Ground<'static>>,
    /// Its plants once placed in the lot.
    plants: Option<Plants>,
    /// Its water and its haze at the landscape's edge.
    water: Option<Water>,
    haze: LandHaze,
    painter: Option<Painter>,
    /// The town view's blend and the camera's radius as last framed (the ground's levels and map).
    town: (f64, f64),
    /// The far lots' houses and the chunks streamed in the town view's buildings were last made for.
    town_lots: Option<(
        Rc<Vec<client_scene::street::town_buildings::TownLotHouse>>,
        Vec<f64>,
    )>,
    /// The households' cars and the taxis drawn near, and the world's cars they were built for.
    cars: client_render::movers::CarDraws,
    cars_of: Option<Rc<Vec<client_base::protocol_world::CarInfo>>>,
    /// The stage's lots changed, or the cars were listed again: their standing cars put up again (`stage_cars`).
    stand_due: bool,
    /// The traffic lights: the rule, its copies on the side core, whether the rule wrote them this
    /// frame, the world's junctions their crosswalks were read from.
    signals: client_render::movers::Signals,
    signal_draw: client_render::signal_draw::SignalDraw,
    signals_written: bool,
    signals_of: Option<Rc<Vec<client_base::protocol_world::JunctionInfo>>>,
    /// The garden birds (drawn by `birds::BirdDraw`), and the viewed plot their habitat was set for.
    birds: Option<client_scene::birds::Birds<birds::BirdDraw, birds::Manifest>>,
    birds_for: Option<[f64; 4]>,
    /// `?standin=1` (a bench build): a big world drawn on the flat stand-in, not its ground (what the ground costs).
    standin: bool,
    /// `?nowater=1` (a bench build): no water and no clouds' band (what they cost).
    nowater: bool,
    lamps: Option<LampState>,
    /// The lamps switched off (sim-core `lights.rs`), as the newest delivery had them.
    lamps_off: Option<HashSet<u32>>,
    /// The lot's things and items, the content and the plot view they were built with.
    contents: Option<Contents>,
    /// The residents, from the lot's first world on.
    life: Option<residents::Life>,
    /// The simulation's newest items.
    items: Option<Rc<Vec<ItemPlacement>>>,
    content: Option<Rc<Content>>,
    /// The previews a bench build's URL asks for (`lot_view/previews.rs`).
    #[cfg(feature = "bench")]
    previews: Option<previews::Previews>,
    /// The sky's file once it came (the lots made later and the preview studios take it).
    sky: Option<Rc<SkyFile>>,
    /// Build mode's screens' pictures: the catalog's and the item's stage (`lot_view/pictures.rs`).
    pub pictures: RefCell<pictures::Pictures>,
    /// The residents' faces on the HUD (`lot_view/faces.rs`).
    pub faces: RefCell<faces::Faces>,
    /// The save's picture (`lot_view/save_picture.rs`).
    save_picture: save_picture::SavePicture,
    view: Option<PlotView>,
    /// The plot's middle on the ground.
    centre: [f64; 3],
    /// The bench's other places: the eye across the street (`cam=street`: alpha, the home's entry) and the main
    /// town's centre (`cam=over&over=centre`).
    street_eye: Option<(f64, [f64; 3])>,
    town_centre: [f64; 3],
    /// The game's camera, and the time of the last frame (ms).
    play: PlayCamera,
    /// The menus' town's rig (`cam=town`), made the first time it is asked for.
    menus: Option<overview::Menus>,
    /// The main menu's picture being taken (`begin_still`): the menus' rig on the menu's shot, its hour's light.
    still: bool,
    /// New game's town stage (`setup/stage.rs`): always the menus' town, lit at this minute of the day.
    pub stage: Option<f64>,
    /// The stage's town is being made behind its making panel (not shown yet): its frames take the covered slice for
    /// the street's planning, a bigger upload and the trees' cards several steps a frame.
    pub settling: bool,
    last: f64,
    minute: f64,
    /// What this frame draws: the camera and light (None: nothing to draw yet).
    now: Option<(Camera, Light, (u32, u32))>,
    reported: bool,
    /// When the lot view started (`worker::now`), and when the street's streaming burst under way began.
    begun: f64,
    streaming: Option<f64>,
    /// `?gallery=1`: the gallery's models instead of the game, and its camera once laid out.
    gallery: Option<Gallery>,
    /// What runs on the dev page being shown.
    #[cfg(feature = "dev")]
    running: Option<crate::dev::Running>,
    /// Its labels and buttons (`dev::labels`).
    #[cfg(feature = "dev")]
    words: Option<crate::dev::labels::Words>,
    pose: Option<Pose>,
    /// Build and Buy mode's picking and overlays.
    build: build_mode::BuildMode,
    /// The game being played (`play.rs`): the session, made once the simulation is ready; what it is made
    /// with; the deliveries that came before it; a bench page's own speed at the reveal (`BENCH.speed`).
    game: Option<play::Play>,
    early: Vec<client_game::bridge::Delivery>,
    /// The towns put on screen so far: a lot made on the GPU, or New game's stage's edited town taken on in place
    /// (`relay`: asked by `stage_restart`; the stage's town remade is up once one more is).
    remade: u32,
    relay: bool,
    /// The edited town being taken on in place, a part a frame (`overview::Relaying`).
    relaying: Option<overview::Relaying>,
    /// The lot in view handed to the street, its own house, things and garden out of sight (`Relaying::handed`): a
    /// town taken on in place changed it. Until the next lot is made.
    lot_handed: bool,
    /// New game's stage's lots laid otherwise than the simulation has them (`stage_lots`), the simulation's
    /// own town they are laid into, and whether they changed since the town on screen was laid.
    stage_lots: Vec<overview::StageLot>,
    stage_base: Option<Rc<World>>,
    relot: bool,
    /// The last simulation's town spliced and what it made (`overview::spliced_again`).
    stage_last: Option<(Rc<World>, Rc<World>)>,
    /// New game's stage's town from the editor's settled draft, to take on in place (`stage_draft`); while one is
    /// shown and its game not yet started, what the game before sends is not taken; the last town on screen a game
    /// sent (the lot in view stays that one's under a draft).
    stage_draft: Option<Rc<World>>,
    drafted: bool,
    stage_sim: Option<Rc<World>>,
    /// A town taken on in place waiting for its street's chunks to be planned and uploaded, how many have been and when
    /// the last was (`stage_drawn`).
    drawn_again: (bool, u32, f64),
    setup: play::Setup,
    bench_speed: Option<f64>,
    /// `?bench=…&cam=build`: the game goes into Build mode as it is revealed.
    bench_build: bool,
    /// A glide of the camera's ended this frame.
    glided: bool,
    /// `?look=`, else the Shading setting in a game the screens opened (live: `play_settings`), else Soft for the
    /// lot and Classic for the gallery.
    shading: Shading,
    /// `?lightmix=` (bench builds): the lot's `mix`.
    mix: Option<[f64; 3]>,
    /// The plants' wind (`?still`: 0, as today's `setWind(0)`) and the gallery's daylight (`?daylight=`, 0 night to 1).
    wind: f32,
    /// Reduce motion, the setting's or the system's ): the wind, the clouds, the water, the
    /// fires and screens, the ring, the birds, the camera's flights and the hand's ghost held still.
    pub reduced_motion: bool,
    daylight: Option<f32>,
    /// The look bits and walls down the things on the walls were last cut by, and the storey in view then (None: not
    /// yet, a new lot).
    cut: Option<((u32, bool), f64)>,
    /// The lamps lighting and those crossing rooms (`lamps::Lit`), as last sent up.
    lit: (u32, u32),
    #[cfg(feature = "bench")]
    said: String,
    #[cfg(feature = "bench")]
    sun_draws: u32,
    /// The grass's vertex work as last counted, for the report.
    #[cfg(feature = "bench")]
    grass: Option<serde_json::Value>,
}

/// `?look=soft|classic`: the shading drawn whatever the setting says.
fn look(url: &str) -> Option<Shading> {
    match param(url, "look") {
        Some("soft") => Some(Shading::Soft),
        Some("classic") => Some(Shading::Classic),
        _ => None,
    }
}

pub(super) fn at(page: &str, path: &str) -> Result<String, String> {
    let base = Url::parse(page, None).ok_or("the page's address")?;
    Ok(Url::parse(path, Some(&base))
        .ok_or(format!("{path}: no address"))?
        .href())
}

/// A data file's text: from `bundle.json` on a built site, else fetched with the build's query.
pub(super) async fn text(url: &str) -> Result<String, String> {
    bundle::text(url).await.map_err(|e| format!("{url}: {e}"))
}

thread_local! {
    /// The page's downloads: the scheduler the lot's loads and the game's streamed data share.
    static STREAM: Stream = Stream::web(Rc::new(bundle::with_build), Rc::new(bundle::without_build));
}

/// The page's one `Stream` (the client thread's).
pub(super) fn stream() -> Stream {
    STREAM.with(Stream::clone)
}

/// A data file's bytes, fetched with the build's query (its content hash where the bundle knows it); a foreground
/// load, which holds the streamed data back while it runs.
async fn bytes(url: &str) -> Result<Vec<u8>, String> {
    stream()
        .scheduler
        .foreground(bundle::bytes(url))
        .await
        .map_err(|e| format!("{url}: {e}"))
}

/// The characters' files by their source addresses: the build's compressed copy where there is one (gunzipped; the
/// site ships only the copy), else the file itself.
pub(super) struct CharacterFetch;
impl client_scene::characters::residents::CharacterFiles for CharacterFetch {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        let copy = bundle::copy_of(url).await;
        let raw = bytes(&copy).await.ok()?;
        if bundle::without_build(&copy).ends_with(".gz") {
            gunzip(&raw).await.ok()
        } else {
            Some(raw)
        }
    }
}

/// The content, merged as the sim's own merge does, and the save's text.
async fn game(
    page: &str,
    saves: &client_game::persist::Saves,
) -> Result<(String, String, Option<play::Opened>), String> {
    let content = content(page).await?;
    // A stored save: `?save=<id>`, or `?continue` (the newest that can be played), as the menu's Continue will ask.
    let stored = match param(page, "save") {
        Some(id) => Some(id.to_string()),
        None if page.split(['?', '&', '#']).any(|p| p == "continue") => {
            let latest = saves.latest().await;
            Some(latest.ok_or("There is no saved game to continue.")?.id)
        }
        None => None,
    };
    if let Some(id) = stored {
        let opened = saves.open(&id).await?;
        saves.opened(&opened.record.meta).await;
        let from = play::Opened {
            meta: opened.record.meta,
            game: opened.game,
        };
        return Ok((content, opened.record.data, Some(from)));
    }
    // `?state=<name>` (the dev server): a state the simulation's tests wrote to `debug-states/`.
    if let Some(name) = param(page, "state") {
        let save = text(&at(page, &format!("/__debug/states/{name}"))?).await?;
        return Ok((content, save, None));
    }
    // shortcut: `bigworld` plays and draws the village (as the bench's `Fetched::Scene`); draw a generated
    // Big world there once the bench can make and populate one.
    let scene = param(page, "bench")
        .filter(|s| !s.is_empty() && *s != "bigworld")
        .unwrap_or("village");
    let mut save = bytes(&at(page, &format!("bench/{scene}.json.gz"))?).await?;
    // (A server may have unpacked it already.)
    if save.starts_with(&[0x1f, 0x8b]) {
        save = gunzip(&save).await.map_err(|e| e.to_string())?;
    }
    let save = String::from_utf8(save).map_err(|e| e.to_string())?;
    Ok((content, save, None))
}

/// The game's content, merged from `base.json` and the files it includes.
pub(super) async fn content(page: &str) -> Result<String, String> {
    let base = text(&at(page, "content/base.json")?).await?;
    let includes: Vec<String> = serde_json::from_str::<Value>(&base)
        .ok()
        .and_then(|v| serde_json::from_value(v["include"].clone()).ok())
        .unwrap_or_default();
    let mut files = vec![("base.json".to_string(), base)];
    for name in includes {
        let t = text(&at(page, &format!("content/{name}"))?).await?;
        files.push((name, t));
    }
    let named: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    merge_content(&named)
}

/// Makes every file an entry names absolute against `base` (`url`, `far`, `texture`; `normal` and `arm` beside the
/// texture).
fn resolve(entry: &mut Value, base: &Url) {
    let join = |v: &mut Value, base: &Url| {
        if let Some(s) = v.as_str().filter(|s| !s.is_empty())
            && let Some(u) = Url::parse(s, Some(base))
        {
            *v = Value::String(u.href());
        }
    };
    for key in ["url", "far", "texture"] {
        if let Some(v) = entry.get_mut(key) {
            join(v, base);
        }
    }
    let texture = entry
        .get("texture")
        .and_then(Value::as_str)
        .and_then(|t| Url::parse(t, None));
    if let Some(texture) = texture {
        for key in ["normal", "arm"] {
            if let Some(v) = entry.get_mut(key) {
                join(v, &texture);
            }
        }
    }
}

/// The keys of a manifest's `entries` in the file's order (`serde_json`'s maps keep theirs sorted).
fn entry_order(body: &str) -> Vec<String> {
    use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
    struct Keys(Vec<String>);
    impl<'de> serde::Deserialize<'de> for Keys {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Keys, D::Error> {
            struct Each;
            impl<'de> Visitor<'de> for Each {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a map")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                    let mut keys = Vec::new();
                    while let Some(key) = map.next_key::<String>()? {
                        map.next_value::<IgnoredAny>()?;
                        keys.push(key);
                    }
                    Ok(Keys(keys))
                }
            }
            d.deserialize_map(Each)
        }
    }
    #[derive(serde::Deserialize)]
    struct Manifest {
        entries: Option<Keys>,
    }
    serde_json::from_str::<Manifest>(body)
        .ok()
        .and_then(|m| m.entries)
        .map_or(Vec::new(), |k| k.0)
}

/// The manifest at `url` and its packs, depth first, into `assets` (a later key over an earlier one).
async fn manifests(url: String, assets: &mut Assets) -> Result<(), String> {
    let mut stack = vec![url];
    let mut order = Vec::new();
    while let Some(url) = stack.pop() {
        let body = text(&url).await?;
        let manifest: Value = serde_json::from_str(&body).map_err(|e| format!("{url}: {e}"))?;
        assets.order.extend(entry_order(&body));
        let base = Url::parse(&url, None).ok_or("a manifest's address")?;
        let packs: Vec<String> = manifest["packs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(Url::parse(p.as_str()?, Some(&base))?.href()))
            .collect();
        order.push((base, manifest));
        stack.extend(packs.into_iter().rev());
    }
    for (base, manifest) in order {
        assets.manifests.push((base.href(), manifest.clone()));
        for (key, entry) in manifest["entries"].as_object().into_iter().flatten() {
            let mut entry = entry.clone();
            resolve(&mut entry, &base);
            // A pack's model over the one it overrides keeps that one's `vary` unless it gives its own: the trees'
            // and garden plants' turn and size.
            let below = assets.entries.get(key).filter(|b| b["type"] == "model");
            if let Some(vary) = below.and_then(|b| b.get("vary")).filter(|v| !v.is_null())
                && entry["type"] == "model"
                && entry["vary"].is_null()
            {
                entry["vary"] = vary.clone();
            }
            assets.entries.insert(key.clone(), entry);
        }
    }
    // (Each key where it first came.)
    let mut seen = std::collections::HashSet::new();
    assets.order.retain(|k| seen.insert(k.clone()));
    Ok(())
}

/// The manifests and the compressed copies' index.
pub(super) async fn assets(page: &str) -> Result<Assets, String> {
    let root = at(page, "assets/")?;
    let mut out = Assets::default();
    manifests(format!("{root}manifest.json"), &mut out).await?;
    let opt = param(page, "opt")
        .and_then(|o| js_sys::decode_uri_component(o).ok())
        .map_or(root.clone(), String::from);
    // (No index, or the dev server's page in its place: sources only.)
    if let Ok(index) = text(&format!("{opt}optimized.json")).await
        && let Ok(index) = serde_json::from_str::<Value>(&index)
    {
        for (field, into) in [("files", &mut out.copies), ("gpu", &mut out.maps)] {
            for (source, copy) in index[field].as_object().into_iter().flatten() {
                let copy = copy.as_str().or_else(|| copy.get(0)?.as_str());
                if let Some(copy) = copy {
                    into.insert(format!("{root}{source}"), format!("{opt}{copy}"));
                }
            }
        }
    }
    Ok(out)
}

/// The manifests and the compressed copies' index as the lot reads them (`assets`), for the stream plan.
pub(super) struct Fetched(Assets);

impl Fetched {
    pub(super) async fn load(page: &str) -> Result<Fetched, String> {
        assets(page).await.map(Fetched)
    }

    /// The file the lot downloads for a source asset URL (without the build's query): its compressed copy or
    /// GPU-ready map, else the file itself.
    pub(super) fn file<'a>(&'a self, url: &'a str) -> &'a str {
        self.0
            .copies
            .get(url)
            .or_else(|| self.0.maps.get(url))
            .map_or(url, String::as_str)
    }
}

/// The sky file: the manifest's `environment.sky` beside it as `.sky`
/// (both committed).
pub(super) fn sky_url(assets: &Assets) -> Option<String> {
    Some(sky_file(
        assets.entries.get("environment.sky")?["url"].as_str()?,
    ))
}

/// The sky file beside `environment.sky`'s `.pcenv`.
pub(super) fn sky_file(url: &str) -> String {
    format!("{}.sky", url.strip_suffix(".pcenv").unwrap_or(url))
}

pub(super) async fn sky(url: &str) -> Result<SkyFile, String> {
    let raw = gunzip(&bytes(url).await?)
        .await
        .map_err(|e| e.to_string())?;
    SkyFile::parse(&raw)
}

/// The home plot's tile rectangle (x, z, w, d).
fn home(world: &World) -> Option<[f64; 4]> {
    use client_base::protocol_town::{LotsAndFlats, flat_of};
    let plot = world.households.iter().find(|h| h.player)?.plot?;
    // (A flat's household is shown on its building's lot.)
    let lots = LotsAndFlats {
        plots: &world.plots,
        flats: world.flats.as_deref().map(Vec::as_slice),
    };
    let plot = flat_of(&lots, plot).map_or(plot, |f| f.of);
    let p = world.plots.get(plot as usize)?;
    Some([p.x, p.z, p.w, p.d])
}

/// The angle the camera opens a game at (None: the default orbit's). A lot shown for the
/// first time turns the camera to its entry's side (0.12 pi off it; not one whose entry is at its
/// middle). In a big world the warm-up then shows up to six more lots behind the loading screen (`warm_lots`),
/// each turning the camera the same way about the home it stays over, and the home last without a turn
/// (the roaming camera has settled on it by then): so the game opens at the last warmed lot's angle.
fn opening_alpha(world: &World, home: [f64; 4], big: bool) -> Option<f64> {
    use client_scene::focus::{
        WARM_LOTS, WarmObject, WarmOpening, WarmPlot, WarmWall, WarmWorld, warm_lots,
    };
    let framing = |[x, z, w, d]: [f64; 4]| {
        let [ex, ez] = world.plots.iter().find(|p| p.x == x && p.z == z)?.entry?;
        let (dx, dz) = (ex - (x + w / 2.0), ez - (z + d / 2.0));
        (dx.hypot(dz) > 1.0).then(|| dz.atan2(dx) - PI * 0.12)
    };
    let mut alpha = framing(home);
    if big {
        let plots = world.plots.iter().map(|p| WarmPlot {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
            house: p.house.is_some(),
        });
        let walls = world.walls.iter().map(|e| WarmWall {
            x: e.x,
            z: e.z,
            faces: e.faces.map(Vec::from),
            form: e.form.is_some_and(|f| f != 0.0),
        });
        let openings = world.openings.iter().map(|o| WarmOpening {
            x: o.edge.x,
            z: o.edge.z,
            kind: format!("{:?}", o.kind),
            style: o.style,
        });
        let floors = world.floors.iter().flat_map(|f| f.iter());
        let objects = world.objects.iter().map(|o| WarmObject {
            x: o.x,
            z: o.z,
            def: o.def.clone(),
        });
        let warm = WarmWorld {
            plots: plots.collect(),
            storey_depth: world.storey_depth,
            depth: world.depth,
            walls: walls.collect(),
            openings: openings.collect(),
            floors: floors.map(|f| f.to_vec()).collect(),
            objects: objects.collect(),
        };
        for lot in warm_lots(&warm, Some((home[0], home[1])), WARM_LOTS, None) {
            alpha = framing([lot.x, lot.z, lot.w, lot.d]).or(alpha);
        }
    }
    alpha
}

/// The main town's square once the world has one, else the middle of its area.
fn town_centre(world: &World) -> [f64; 3] {
    let meta = world.meta.as_ref();
    let squares = meta.and_then(|m| m.centre.as_ref());
    let square = squares.and_then(|c| c.iter().find(|c| c.area == 0.0).or(c.first()));
    let main = meta.and_then(|m| m.areas.as_ref()).and_then(|a| a.first());
    let [x, z] = match (square.filter(|s| !s.poly.is_empty()), main) {
        (Some(s), _) => {
            let n = s.poly.len() as f64;
            [0, 1].map(|k| s.poly.iter().map(|p| p[k]).sum::<f64>() / n)
        }
        (None, Some(a)) => [a.x + a.w / 2.0, a.z + a.d / 2.0],
        (None, None) => [world.width / 2.0, world.depth / 2.0],
    };
    [x, 0.0, z]
}

/// `assets`' model entries parsed once per key (a lot asks for each several times).
pub(super) fn memo_entry(assets: &Assets) -> impl Fn(&str) -> Option<Rc<ModelEntryX>> + '_ {
    let entries: RefCell<HashMap<String, Option<Rc<ModelEntryX>>>> = RefCell::default();
    move |key: &str| {
        entries
            .borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                let e = assets.entries.get(key)?;
                serde_json::from_value(e.clone()).ok().map(Rc::new)
            })
            .clone()
    }
}

/// What Build mode picks: each thing shown, its body and moving-part placements and templates. A body without
/// templates takes `fallback(placement)`'s, or is left out with none.
pub(super) fn things_of(
    contents: &Contents,
    fallback: impl Fn(usize) -> Option<usize>,
) -> Vec<build_mode::Thing> {
    contents
        .objects
        .placed
        .iter()
        .filter_map(|p| {
            let placement = contents.placement_of(p.pop.matrices, p.pop.index)?;
            let templates = contents.templates_of(placement);
            let templates = if templates.is_empty() {
                vec![fallback(placement)?]
            } else {
                templates.to_vec()
            };
            let placements = contents.body_placements(p.id);
            let placements = if placements.is_empty() {
                vec![placement]
            } else {
                placements.to_vec()
            };
            let matrix = contents
                .objects
                .motion
                .hooks
                .row(p.pop.matrices, p.pop.index)
                .map(f64::from);
            Some(build_mode::Thing {
                id: p.id,
                model: contents.objects.groups[p.group].model.clone(),
                placements,
                templates,
                rect: [p.min_x, p.min_z, p.max_x - p.min_x, p.max_z - p.min_z],
                storey: contents.storey_of(p.id).unwrap_or(0.0),
                down: contents.down(p.id),
                y0: p.y0,
                bottom: p.bottom,
                height: p.height,
                matrix,
            })
        })
        .collect()
}

/// What the lot's things read of `world`.
fn lot_world(world: &World) -> LotWorld<'_> {
    LotWorld {
        width: world.width,
        depth: world.depth,
        storey_depth: world.storey_depth,
        rooms: &world.rooms,
        walls: &world.walls,
        objects: &world.objects,
    }
}

/// The rectangle (x0, z0, x1, z1) of the chunks streamed in round the camera, clamped to the town (without
/// super speed's tighter one). None with no chunk.
fn chunks_rect(chunks: &[f64], world: &World) -> Option<[f64; 4]> {
    use client_render::world::watch::Watch;
    let depth = world.storey_depth.unwrap_or(world.depth);
    Watch::default().report(chunks, 0.0, 0.0, world.width, depth)
}

/// The camera's distance past which the viewed house's roof shows with the walls up (`ROOF_MIN_DISTANCE`: nearer it would
/// fill the view).
const ROOF_MIN_DISTANCE: f64 = 15.0;

/// The walls (low) and the storey in view the closed parts' lids were last put for.
type LidsAt = Option<(bool, f64)>;

/// The plot in view with `storey` in view (nothing closed: `closed_parts` says what is).
fn plot_view(world: &World, plot: [f64; 4], storey: f64) -> PlotView {
    PlotView {
        layout: StoreyLayout {
            depth: world.depth,
            storey_depth: world.storey_depth,
            storeys: world.storeys,
            basement: world.basement,
        },
        plot,
        storey,
        closed: Rc::default(),
    }
}

/// The parts of the building on `plot` that may not be shown open by `may_open` (its flats, and a
/// place's ground floor under them).
fn closed_parts(
    world: &World,
    plot: [f64; 4],
    may_open: &dyn Fn(f64) -> bool,
) -> Vec<client_scene::flat_lids::ClosedPart> {
    use client_scene::flat_lids::{self as lids, TileRect};
    let [x, z, w, d] = plot;
    let view = TileRect { x, z, w, d };
    let flats = lids::viewed_flats(
        &world.plots,
        world.flats.as_deref().map(Vec::as_slice),
        Some(&view),
    );
    let layout = plot_view(world, plot, 0.0).layout;
    lids::closed_parts(
        &world.rooms,
        world.width,
        lids::viewed_lot(&world.plots, Some(&view)),
        &flats,
        Some(may_open),
        &|k| storey_row(&layout, k),
    )
}

/// A manifest colour as a vertex colour.
fn colour(hex: &str) -> [u8; 4] {
    let [r, g, b] = client_scene::model_parts_b::hex_color(hex);
    [r, g, b, 1.0].map(|c| (c * 255.0).round() as u8)
}

/// The lot of `world`: fetches its model files and maps, builds its scene. (A thing whose file fails is left out.)
/// It gives the frames a turn when its slice is spent (`turns`, `pacing`: `world::jobs`); Ok(None): stopped for a
/// newer lot.
/// `reach`: a big world's ground drawn from its land, its levels' reach (None: the flat stand-in).
#[allow(clippy::too_many_arguments)]
async fn build(
    world: Rc<World>,
    items: Option<Rc<Vec<ItemPlacement>>>,
    plot: [f64; 4],
    content: Rc<Content>,
    assets: Rc<Assets>,
    layers: bool,
    looks: client_scene::house::HouseLooks,
    reach: Option<[f64; 2]>,
    street: Option<Rc<RefCell<client_render::street::Street>>>,
    (quality, diag): (QualitySettings, Diag),
    closed: Rc<Vec<client_scene::flat_lids::ClosedPart>>,
    turns: &Turns,
    pacing: &Pacing,
) -> Result<
    Option<(
        Built,
        Vec<build_mode::Thing>,
        Option<usize>,
        Option<(Land, Plants)>,
    )>,
    String,
> {
    // A turn for the frames when the slice is spent; true: the roaming camera settled on another lot meanwhile.
    let pace = async || {
        turns
            .pace(Some(pacing.slice.get()).filter(|s| *s > 0.0))
            .await;
        pacing.stop.get()
    };
    let material = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    // (A key the manifests lack: plain white.)
    let or_white = |key: &str| {
        material(key).unwrap_or_else(|| {
            serde_json::from_value(serde_json::json!({ "color": "#FFFFFF" }))
                .expect("a colour is a material")
        })
    };
    let mut scene = Scene {
        layers,
        ..Scene::default()
    };
    // A big world's ground is its land: the grass field's land part (seconds of work round a big world) made in a
    // job worker meanwhile, from the land as `land_world` has it (`render_data`); its town mask made here at the end.
    let big = world
        .meta
        .as_ref()
        .and_then(|m| m.world.as_ref())
        .and_then(|l| l.size)
        == Some(WorldSize::Big);
    let (shade_asked, grass_asked) = reach
        .filter(|_| big)
        .and_then(|_| land_parts(serde_json::to_vec(&land_structure(&world)).ok()?))
        .map(|[shade, grass]| (shade, grass))
        .unzip();
    // The street first: its slots are every lot's first, so its groups' vertices go into any lot as made.
    if let Some(street) = &street {
        let spent = || {
            let slice = pacing.slice.get();
            slice > 0.0 && turns.spent(slice)
        };
        let made = street::build(
            street, &world, plot, &content, &assets, &looks, &mut scene, &spent, &pace,
        )
        .await;
        if made.is_none() {
            return Ok(None);
        }
    }
    // The wall coverings' finishes and the house's own floor finishes, for Build mode's coverings laid for real (only
    // slots made with the lot draw; the floor coverings' own texture sets are left out, a film stands in).
    let laid = looks
        .coverings
        .iter()
        .map(|c| client_scene::house::finish_material(c.finish).to_string())
        .chain(
            looks
                .floors
                .iter()
                .filter_map(|f| client_scene::house::floor_material(&f.finish)),
        )
        .filter(|k| !k.starts_with("material.floor."));
    for key in laid.collect::<Vec<_>>() {
        if let Some(e) = material(&key) {
            scene.surface(Surface::of(&e, layers));
        }
    }
    // The house on every storey: floors and walls, its wall parts cut by the wall mode in view; they
    // cast whole. (The storeys above the one in view are kept out of sight on the made lot: `show_storey`.)
    let (mut storeys, decor, mut kept) =
        house::add(&mut scene, &world, plot, &content, looks, &material, layers);
    // The closed parts' lids: a plaster slab over each, kept out of sight with its storey and lowered
    // with the walls (`place_lids`).
    let lids = client_scene::flat_lids::flat_lids(&closed, WALL_HEIGHT);
    if !lids.is_empty() {
        let plaster =
            material("material.wall").map_or(Surface::plain(1.0, 0.0), |e| Surface::of(&e, layers));
        let slot = scene.surface(plaster);
        for (k, geo) in lids {
            let vs = house::vertices(&geo, slot, [1.0; 4], None);
            if let Some(t) = scene.mesh(client_render::lot::Kind::Opaque, vs, geo.idx().to_vec()) {
                kept.lids.push((scene.placed.len(), k));
                scene.place(t, &IDENTITY, flags::SHOWN | flags::CASTS_SUN);
            }
        }
        storeys.extend(kept.lids.iter().copied());
    }
    if pace().await {
        return Ok(None);
    }
    // Its garden dressing: the shrubs and lot trees, a template a species (the woods share them).
    let mut made: HashMap<String, usize> = HashMap::new();
    let mut species = HashMap::new();
    read_files(
        &assets,
        decor
            .iter()
            .filter_map(|(key, _)| plant_url(&assets, key, false))
            .map(|url| (url.clone(), url)),
    )
    .await;
    turns.resumed();
    for (key, _) in &decor {
        if let Some(t) = plant_template(&mut scene, &assets, key, false, &mut made).await {
            species.insert(key.clone(), t);
        }
        turns.resumed();
        if pace().await {
            return Ok(None);
        }
    }
    storeys.extend(house::garden(&mut scene, &decor, &|k| {
        species.get(k).copied()
    }));
    let garden = client_scene::nature::decor_plants(&decor);
    let [x, z, w, d] = plot;
    // The things on every storey (the basement's too), the rooms and the lights of the ground storey's view (another
    // storey's when it comes into view: `show_storey`).
    let view = PlotView {
        closed,
        ..plot_view(&world, plot, (world.storeys.unwrap_or(1.0) - 1.0).max(0.0))
    };
    scene.rooms = Some(lot_rooms(&world, plot, 0.0));
    scene.dark = house::dark(&world, plot, 0.0).1;
    let centre = [(x + w / 2.0) as f32, 0.0, (z + d / 2.0) as f32];
    let ground = or_white("material.ground");
    let slot = scene.surface(Surface::of(&ground, layers));
    // A big world's land is its own ground: the blades only (made last: `lawn_on_land`); else the lawn round
    // the lot: the grass field (`client_render::lawn`) and its mesh, over the flat stand-in.
    let shaded = match shade_asked {
        Some(asked) => {
            let got = asked.get(0).await;
            turns.resumed();
            got
        }
        None => None,
    };
    let land = reach.filter(|_| big).map(|reach| {
        let stone = scene.surface(Surface::of(&or_white("material.wall.stone"), layers));
        land_ground(
            &world,
            [x + w / 2.0, z + d / 2.0],
            slot,
            stone,
            reach,
            &quality,
            shaded.as_deref().map(Vec::as_slice),
        )
    });
    // (A ground made afresh is kept once its plants are laid out on it, below.)
    let made_ground = land.as_ref().is_some_and(|l| l.1);
    let mut land = land.map(|l| l.0);
    let mut lawn = land.is_none().then(|| lawn_parts(&world, centre, slot));
    if let Some(lawn) = &lawn {
        let below = lawn
            .ground
            .vertices
            .iter()
            .fold(0f32, |m, v| m.min(v.position[1]))
            // (Under the basement's pit too: the lawn over it is dug away, `set_dig`.)
            - 0.5
            - WALL_HEIGHT as f32;
        let stand_in = scene.ground(
            [centre[0], below, centre[2]],
            [GROUND; 2],
            slot,
            colour(LAWN),
        );
        // (The landscape is kept out of the lamps: the garden's pools light it.)
        scene.place(stand_in, &IDENTITY, flags::SHOWN | flags::NO_LAMPS);
    }

    // Its plants: the woods and the lawn's flowers, a template a model and level.
    let mut land = match land.take() {
        Some(mut land) => {
            let ground = &mut land.0;
            let s = house::structure(&world);
            let mask = client_scene::nature::lawn_mask(&s, None, None);
            let datum = ground.looks.datum;
            if made_ground {
                keep_ground(ground, &quality);
            }
            let mut plants = match kept_plants(&mask, &quality, diag, datum) {
                Some(plants) => plants,
                None => {
                    let plants =
                        Plants::new(&mut ground.layout, &s, Some(&mask), &quality, diag, datum);
                    keep_plants(mask, diag, &plants);
                    plants
                }
            };
            read_files(
                &assets,
                plants
                    .models()
                    .into_iter()
                    .filter_map(|(key, lod)| plant_url(&assets, &key, lod == 1))
                    .map(|url| (url.clone(), url)),
            )
            .await;
            turns.resumed();
            for (key, lod) in plants.models() {
                if let Some(t) =
                    plant_template(&mut scene, &assets, &key, lod == 1, &mut made).await
                {
                    plants.set_template(&key, lod, t, &scene);
                }
                turns.resumed();
                if pace().await {
                    return Ok(None);
                }
            }
            let (all, drawn) = plants.counts();
            web_sys::console::log_1(
                &format!(
                    "[client] the land's plants: {drawn} of {all} copies, {} models",
                    made.len()
                )
                .into(),
            );
            Some((land, plants))
        }
        None => None,
    };

    // The things, their contact shadows and props, the items' models (`client_render::contents`).
    let entry = memo_entry(&assets);
    let lot = lot_world(&world);
    let items = items.as_deref().map_or(&[][..], |i| &i[..]);
    // The town's bikes and e-scooters (the street leaves them out).
    let vary = |key: &str| {
        (assets.entries.get(key))
            .and_then(|e| e["vary"].as_f64())
            .unwrap_or(0.0)
    };
    let town_rides = rides::town_rides(
        &world,
        &content,
        &vary,
        plot,
        street.as_ref().map(|s| s.borrow()).as_deref(),
    );
    let ride_keys: Vec<String> = town_rides.iter().map(|r| r.key.clone()).collect();
    let keys = contents::models(&lot, items, &content, &entry, &view)
        .into_iter()
        .chain(ride_keys);
    // (The files not read yet, fetched and read all at once: a lot seen for the first time has dozens.)
    read_files(
        &assets,
        keys.filter_map(|key| {
            let url = entry(&key)?.entry.url.clone()?;
            Some((key, url))
        }),
    )
    .await;
    // (The frames went on while the files came.)
    turns.resumed();
    let mut contents = Contents::build(
        &mut scene,
        &lot,
        items,
        &content,
        &entry,
        &assets.files.borrow(),
        &material,
        &view,
        &town_rides,
    );
    // Things' idle clips (a ceiling fan) within the preset's reach, clocks by the minute on Medium and High.
    contents
        .objects
        .motion
        .set_ambient_range(quality.ambient_range);
    if pace().await {
        return Ok(None);
    }
    // The selection marker's star, made with the lot, placed by Build mode's overlays.
    let star = template(&mut scene, &assets, "model.marker").await;
    turns.resumed();
    let maps = maps(&scene, &assets, Some(turns)).await;
    turns.resumed();
    // The trees' impostor cards: a material row and four layers of pictures each, baked once the lot is made.
    if let Some((_, plants)) = land.as_mut().filter(|_| !diag.has("noimpostors")) {
        plants.reserve_cards(&mut scene);
    }
    let reach = ((w * w + d * d).sqrt() / 2.0 + WALL_HEIGHT) as f32;
    let lamps = lot_lamps(&world, plot, 0.0, &content, &view.closed);
    // What Build mode picks: each thing shown, its body and moving-part placements and templates.
    let things = things_of(&contents, |placement| {
        Some(scene.placed[placement].template)
    });
    turns.resumed();
    if let Some((land, _)) = &land {
        let part = match grass_asked {
            Some(asked) => {
                let got = asked.get(1).await;
                turns.resumed();
                got
            }
            None => None,
        };
        lawn = Some(lawn_on_land(&world, centre, slot, &land.0.layout, part));
    }
    let lawn = lawn.expect("a lawn: round the lot or on the land");
    Ok(Some((
        (
            scene,
            maps,
            centre,
            reach,
            lamps,
            Some(contents),
            Some(lawn),
            (storeys, garden, kept),
        ),
        things,
        star,
        land,
    )))
}

/// The model files `files` (by the key `assets.files` keeps each under, and their address) not read yet, fetched all at
/// once and read in the job workers (on this thread where there are none: 190 ms of a lot seen for the first time).
pub(super) async fn read_files(assets: &Assets, files: impl Iterator<Item = (String, String)>) {
    let mut seen = HashSet::new();
    let wanted: Vec<(String, String)> = files
        .filter(|(key, _)| !assets.files.borrow().contains_key(key) && seen.insert(key.clone()))
        .map(|(key, url)| (key, assets.copies.get(&url).cloned().unwrap_or(url)))
        .collect();
    let jobs = LAND_JOBS.with(|j| j.borrow().clone());
    let read = client_web::bundle::join_all(
        wanted
            .iter()
            .enumerate()
            .map(|(i, (_, copy))| -> client_web::stream::LocalFut<_> {
                let copy = copy.clone();
                let job = jobs.as_ref().map(|j| j[i % 2].clone());
                Box::pin(async move {
                    let file = bytes(&copy).await?;
                    match job {
                        Some(job) => match job.ask("model-read", file, None).await {
                            Ok(read) => model::LoadedFile::from_bytes(&read),
                            Err(why) => Err(format!("{why:?}")),
                        },
                        None => model::read(&file),
                    }
                })
            })
            .collect(),
    )
    .await;
    for ((key, _), got) in wanted.into_iter().zip(read) {
        match got {
            Ok(file) => {
                assets.files.borrow_mut().insert(key, file);
            }
            Err(why) => web_sys::console::warn_1(&format!("[client] {key}: {why}").into()),
        }
    }
}

/// The file `plant_template` makes model `key`'s template from first (by its address).
fn plant_url(assets: &Assets, key: &str, far: bool) -> Option<String> {
    let entry: ModelEntryX = serde_json::from_value(assets.entries.get(key)?.clone()).ok()?;
    far.then(|| entry.entry.far.clone())
        .flatten()
        .or(entry.entry.url.clone())
}

/// The template of model `key` (its file fetched, its compressed copy where there is one); None without one.
/// A plant's template: model `key`'s far version (`far`, where it has one) or its full one, made once a file
/// (`made`, by URL).
pub(super) async fn plant_template(
    scene: &mut Scene,
    assets: &Assets,
    key: &str,
    far: bool,
    made: &mut HashMap<String, usize>,
) -> Option<usize> {
    let material = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    let entry: ModelEntryX = serde_json::from_value(assets.entries.get(key)?.clone()).ok()?;
    let urls = far
        .then(|| entry.entry.far.clone())
        .flatten()
        .into_iter()
        .chain(entry.entry.url.clone());
    for url in urls {
        if let Some(&t) = made.get(&url) {
            return Some(t);
        }
        // (Read once a session, kept by its address: every lot's build makes its templates from it.)
        if !assets.files.borrow().contains_key(&url) {
            let copy = assets
                .copies
                .get(&url)
                .cloned()
                .unwrap_or_else(|| url.clone());
            match bytes(&copy).await.and_then(|b| model::read(&b)) {
                Ok(file) => {
                    assets.files.borrow_mut().insert(url.clone(), file);
                }
                Err(why) => {
                    web_sys::console::warn_1(&format!("[client] {key} ({url}): {why}").into());
                    continue;
                }
            }
        }
        let t = scene.template(&entry, &assets.files.borrow()[&url], &material);
        made.insert(url, t);
        return Some(t);
    }
    None
}

async fn template(scene: &mut Scene, assets: &Assets, key: &str) -> Option<usize> {
    let material = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    let entry: ModelEntryX = serde_json::from_value(assets.entries.get(key)?.clone()).ok()?;
    let url = entry.entry.url.clone()?;
    let copy = assets.copies.get(&url).cloned().unwrap_or(url);
    match bytes(&copy).await.and_then(|b| model::read(&b)) {
        Ok(file) => Some(scene.template(&entry, &file, &material)),
        Err(why) => {
            web_sys::console::warn_1(&format!("[client] {key}: {why}").into());
            None
        }
    }
}

/// Bytes of read maps kept between builds (`MAPS_READ`): past it, only the lot's own stay.
const MAPS_KEPT: usize = 64 << 20;

/// The GPU-ready copies of the maps `scene` names; `turns`: the build they are read in (`world::jobs`).
pub(super) async fn maps(
    scene: &Scene,
    assets: &Assets,
    turns: Option<&Turns>,
) -> Vec<(String, Rc<ktx2::Ktx2>)> {
    let mut maps = Vec::new();
    for name in scene.maps() {
        if let Some(file) = MAPS_READ.with_borrow(|r| r.get(&name).cloned()) {
            maps.push((name, file));
            continue;
        }
        let Some(copy) = assets.maps.get(&name) else {
            continue;
        };
        let got = bytes(copy).await;
        // (The frames went on while the file came: a file's read is a stretch of its own.)
        if let Some(turns) = turns {
            turns.resumed();
        }
        match got.and_then(|b| ktx2::read(&b)) {
            Ok(file) => {
                let file = Rc::new(file);
                MAPS_READ.with_borrow_mut(|r| r.insert(name.clone(), file.clone()));
                maps.push((name, file));
            }
            Err(why) => web_sys::console::warn_1(&format!("[client] {name}: {why}").into()),
        }
    }
    let bytes = |f: &ktx2::Ktx2| f.levels.iter().map(Vec::len).sum::<usize>();
    MAPS_READ.with_borrow_mut(|read| {
        if read.values().map(|f| bytes(f)).sum::<usize>() > MAPS_KEPT {
            read.retain(|name, _| maps.iter().any(|(n, _)| n == name));
        }
    });
    maps
}

/// The chunks the town view leaves to the street: those streamed in round the camera (`streamed`), else none (every
/// chunk drawn whole: the menus' town).
fn town_chunks(streamed: bool, roam: &Roam) -> Vec<f64> {
    if streamed {
        roam.chunks.clone()
    } else {
        Vec::new()
    }
}

impl LotView {
    /// A dev page's labels and buttons, and where its camera shows a point on the canvas (CSS pixels): once its
    /// scene is drawn.
    #[cfg(feature = "dev")]
    pub fn dev_words(&self) -> Option<(&crate::dev::labels::Words, crate::dev::labels::Lens)> {
        let words = (self.running.as_ref().and_then(crate::dev::Running::words))
            .or(self.words.as_ref())
            .filter(|w| !w.is_empty())?;
        let (alpha, beta, radius, target, fov, _) = self.pose?;
        self.lot.as_ref()?;
        let eye = [
            target[0] + radius * alpha.cos() * beta.sin(),
            target[1] + radius * beta.cos(),
            target[2] + radius * alpha.sin() * beta.sin(),
        ];
        let lens = crate::dev::labels::Lens {
            eye,
            target,
            fov: f64::from(fov),
            size: self.build.css(),
        };
        Some((words, lens))
    }

    /// A button of the dev page's words pressed (its index in `Words::buttons`).
    #[cfg(feature = "dev")]
    pub fn dev_press(&mut self, n: usize) {
        if let Some(running) = &mut self.running {
            running.press(n);
        }
    }

    /// The previews dev page (`?dev=previews`) is shown.
    fn previews_page(&self) -> bool {
        #[cfg(feature = "dev")]
        return self
            .gallery
            .as_ref()
            .is_some_and(|g| matches!(g.page, Some(crate::dev::Page::Previews(_))));
        #[cfg(not(feature = "dev"))]
        false
    }

    /// The game's state: None until the save is fetched and the game asked for.
    pub fn status(&self) -> Option<Status> {
        self.loading.borrow().bridge.as_ref().map(SimBridge::status)
    }

    /// The game's save, taken between two steps (None: no game).
    /// A picture of the game's view for a save: a promise of its JPEG data URL, or of null when
    /// none could be taken; None before the lot is drawn.
    pub fn request_picture(
        &mut self,
        renderer: &mut Renderer,
        now: f64,
    ) -> Option<js_sys::Promise> {
        self.shown()
            .then(|| self.save_picture.request(renderer, now))
    }

    /// `request_picture` `size` px (a debug report's off the game: New game's stage).
    pub fn request_picture_sized(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        now: f64,
    ) -> Option<js_sys::Promise> {
        self.shown()
            .then(|| self.save_picture.request_sized(renderer, size, now))
    }

    /// The game's camera posed (a debug report's, `?debugReport=`).
    pub fn set_pose(&mut self, pose: &CameraPose) {
        self.play.set_pose(pose);
    }

    pub fn request_save(&self) -> Option<client_game::bridge::Answer<String>> {
        self.loading
            .borrow()
            .bridge
            .as_ref()
            .map(SimBridge::request_save)
    }

    /// A menu holds the game (the pause menu, a dialog over it): the session holds time, and gives back the speed
    /// the game had (`Session::set_menu_pause`). Without a session yet: speed 0, else 1.
    pub fn set_paused(&mut self, paused: bool) {
        if self.play_paused(paused) {
            return;
        }
        if let Some(bridge) = &self.loading.borrow().bridge {
            let speed = if paused { 0.0 } else { 1.0 };
            bridge.send(client_base::protocol_command::Command::SetSpeed { speed });
        }
    }

    /// What the frames so far started and is not done: a build (1), the street's planning, uploads and swaps (2), the
    /// tree cards' bake (4), the residents' set (8). A fixed-step run holds its clock until it is: each is done in
    /// slices of the thread's time or by a job, so the frame it lands in is the machine's.
    #[cfg(feature = "bench")]
    pub fn working(&self) -> u8 {
        let street = self.street.as_ref().is_some_and(|s| !s.borrow().up());
        let residents = self.sims_due.is_some()
            || self.sims_running
            || self.life.as_ref().is_some_and(|l| !l.ready());
        u8::from(self.lot.is_none() || self.builds.busy())
            | u8::from(street) << 1
            | u8::from(self.plants.as_ref().is_some_and(|p| p.baking() > 0)) << 2
            | u8::from(residents) << 3
    }

    /// The lot's draw commands and what the cull left of them, for the bench (`Lot::census`).
    #[cfg(feature = "bench")]
    pub fn census(
        &self,
        gpu: &client_render::device::Gpu,
    ) -> Option<(Vec<client_render::gpu::Readback>, Vec<[u32; 7]>)> {
        self.lot.as_ref().map(|lot| lot.census(gpu))
    }

    /// The simulation (once started), for the bench's fixed steps.
    #[cfg(feature = "bench")]
    pub fn with_bridge<R>(&self, f: impl FnOnce(&SimBridge) -> R) -> Option<R> {
        self.loading.borrow().bridge.as_ref().map(f)
    }

    /// Starts this view in the menu's still mode so the initial build plans and loads the whole town
    /// and settles behind the loading screen before `begin_still` takes the picture.
    pub fn prepare_still(&mut self) {
        self.still = true;
        self.settling = true;
    }

    /// The main menu's picture of this game's town (`menuScene.keepStill(false)`): from the next frame the town
    /// is drawn as the menus show it (the menu's shot, the whole town dressed, no one about, golden hour) and a picture
    /// `still_size` of the screen (`screen` CSS px, `ratio`) is taken: a promise of its JPEG data URL, or of null. None
    /// before the world and the lot are there. `end_still` gives the game its own view back.
    pub fn begin_still(
        &mut self,
        renderer: &mut Renderer,
        screen: (f64, f64),
        ratio: f64,
        now: f64,
    ) -> Option<js_sys::Promise> {
        let world = self.world.as_ref().filter(|_| self.lot.is_some())?;
        let (w, h, _) = renderer.render_size();
        let look = client_game::menu::TownLook::of_world(world);
        let shot = client_game::menu::base_shot(
            &client_game::menu::Shot::Menu,
            &look,
            (f64::from(w), f64::from(h)),
            0.0,
        );
        self.menus = Some(overview::rig_on(world, LENS.fov, shot));
        self.still = true;
        self.settling = true;
        let size = client_game::menu::still_size(screen, ratio);
        Some(self.save_picture.request_sized(renderer, size, now))
    }

    /// The picture taken (or given up): the game's own view and light again.
    pub fn end_still(&mut self) {
        if std::mem::take(&mut self.still) {
            self.menus = None;
            self.settling = false;
            self.light.again();
        }
    }

    /// The first picture of the lot is drawn.
    /// The bubbles and room tags to lay over the picture, once a game plays.
    pub fn overlays(
        &self,
    ) -> Option<(
        &client_game::overlays::Bubbles,
        &client_game::overlays::RoomTags,
    )> {
        self.game.as_ref().map(|g| (&g.bubbles, &g.rooms))
    }

    pub fn shown(&self) -> bool {
        self.reported
    }

    /// How far the lot is (0 to 1) and what it waits for: the loading screen's bar.
    pub fn progress(&self) -> (f32, &'static str) {
        let l = self.loading.borrow();
        match () {
            _ if self.reported => (1.0, "Ready"),
            _ if self.lot.is_some() || l.scene.is_some() => (0.9, "Drawing the home"),
            _ if self.world.is_some() => (0.7, "Building the home"),
            _ if l
                .bridge
                .as_ref()
                .is_some_and(|b| b.status() == Status::Running) =>
            {
                (0.5, "Building the world")
            }
            _ if l.bridge.is_some() => (0.3, "Starting the game"),
            _ => (0.1, "Loading the game's content"),
        }
    }

    /// The street's upload budget a frame (bytes): more while `settling`.
    fn upload_bytes(&self) -> usize {
        if self.settling {
            STREAM_BYTES * 16
        } else {
            STREAM_BYTES
        }
    }

    /// Whether the scene still builds or streams in (a lot being built, the street's chunks round the camera, the town
    /// view's far houses not given for them yet, the sky file's light not in yet): the bench's `settle` waits for it,
    /// and New game's stage before it shows its town.
    pub fn busy(&self) -> bool {
        let street = self.street.as_ref();
        // (Without the sky file's ambient light the faces turned from the sun are lit by the sky's fill alone: nearly
        // black in the menus' light.)
        let sky = {
            let l = self.loading.borrow();
            l.sky_due || l.sky.is_some()
        };
        self.lot.is_none()
            || sky
            || self.builds.busy()
            || street.is_some_and(|s| !s.borrow().settled())
            || self.plants.as_ref().is_some_and(|p| p.baking() > 0)
            || self.town_due()
    }

    /// The town view is in but its far houses are not the street's as they are now (a new layout, focus or
    /// chunks since the last frame): until the next frame gives them, those lots show their footprints alone.
    fn town_due(&self) -> bool {
        let (Some(street), Some(lot)) = (&self.street, &self.lot) else {
            return false;
        };
        if self.town.0 <= 0.0 || lot.town.is_none() {
            return false;
        }
        let houses = street.borrow_mut().town_houses();
        let menus = self.menus.as_ref().is_some_and(|m| m.on);
        let chunks = town_chunks(self.stream && !menus, &self.roam);
        self.town_lots
            .as_ref()
            .is_none_or(|(h, c)| !Rc::ptr_eq(h, &houses) || *c != chunks)
    }

    /// Draws the lot into `frame`; false when there is nothing to draw yet.
    pub fn draw(&mut self, frame: &mut Frame) -> bool {
        self.draw_top(frame, None)
    }

    /// `draw`, with `top` (the interface) in pass 14.
    pub fn draw_top(
        &mut self,
        frame: &mut Frame,
        top: Option<&mut dyn client_render::post::Top>,
    ) -> bool {
        match (&mut self.lot, &self.now) {
            (Some(lot), Some((camera, light, size))) => {
                self.pictures.get_mut().draw(frame);
                self.faces.get_mut().draw(frame);
                self.save_picture.draw(frame, lot, camera, light);
                #[cfg(feature = "bench")]
                if let Some(p) = &mut self.previews {
                    p.draw(frame);
                    p.picture(frame, lot, camera, light);
                }
                let build = &self.build;
                lot.draw_top(frame, camera, light, *size, |pass| build.draw(pass), top);
                #[cfg(feature = "bench")]
                if let Some(p) = &mut self.previews {
                    p.show(frame);
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_build::{Axis, WallEdge};
    use client_base::protocol_town::PlotInfo;

    /// A game opens from its home's entry's side; a big world's from the side of the last lot the warm-up shows
    /// (each turns the camera to its own entry's side, one whose entry is at its middle does not, and the home comes
    /// back without a turn).
    #[test]
    fn a_game_opens_at_its_home_or_last_warmed_lots_angle() {
        let plot = |x: f64, entry: [f64; 2]| PlotInfo {
            id: x,
            name: String::new(),
            x,
            z: 0.0,
            w: 10.0,
            d: 10.0,
            public: false,
            entry: Some(entry),
            house: Some([x, 0.0, x + 10.0, 10.0]),
            roof: None,
            storeys: None,
            hours: None,
            kind: None,
        };
        let wall = |x: f64, faces: [f64; 2]| WallEdge {
            axis: Axis::H,
            x,
            z: 2.0,
            faces: Some(faces),
            form: None,
        };
        // The home (its entry south of it), a lot with six kinds of wall face entered from the west, and one with
        // four entered at its middle.
        let world = World {
            depth: 100.0,
            plots: Rc::new(vec![
                plot(0.0, [5.0, 12.0]),
                plot(20.0, [18.0, 5.0]),
                plot(40.0, [45.0, 5.0]),
            ]),
            walls: Rc::new(vec![
                wall(21.0, [1.0, 2.0]),
                wall(22.0, [3.0, 4.0]),
                wall(23.0, [5.0, 6.0]),
                wall(41.0, [7.0, 8.0]),
                wall(42.0, [9.0, 10.0]),
            ]),
            ..World::default()
        };
        let home = [0.0, 0.0, 10.0, 10.0];
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-12);
        assert!(near(opening_alpha(&world, home, false), PI * (0.5 - 0.12)));
        assert!(near(opening_alpha(&world, home, true), PI * (1.0 - 0.12)));
        // (No lot worth warming: the home's own side. A home entered at its middle: the default orbit's.)
        let alone = World {
            walls: Rc::default(),
            ..world.clone()
        };
        assert!(near(opening_alpha(&alone, home, true), PI * (0.5 - 0.12)));
        assert_eq!(opening_alpha(&alone, [40.0, 0.0, 10.0, 10.0], true), None);
    }

    /// The basement is shown alone, the ground up to a higher storey with every one under it.
    #[test]
    fn shown_storeys_from_the_room_lights_child() {
        assert_eq!(room_lights::shown_storeys(-1.0), vec![-1.0]);
        assert_eq!(room_lights::shown_storeys(2.0), vec![0.0, 1.0, 2.0]);
    }

    /// A closed part's lamps are left out (under its lid), its room keeping its dim fill; the open part's
    /// lamp shines.
    #[test]
    fn a_closed_parts_lamp_is_left_out_under_its_lid() {
        use client_scene::flat_lids::{ClosedPart, TileRect};
        let content = Content::new(client_base::testing::merged_content()).expect("content");
        let lamp = |id: f64, x: f64| {
            Rc::new(
                serde_json::from_value::<client_base::protocol_build::ObjectPlacement>(
                    serde_json::json!({ "id": id, "def": "lamp", "x": x, "z": 1, "rot": 0, "w": 1, "d": 1,
                        "quality": 1 }),
                )
                .expect("a lamp"),
            )
        };
        // Room 1 on x 0..4, room 2 on x 4..8, rows 0..4; a lamp in each.
        let rooms: Vec<u16> = (0..32).map(|i| if i % 8 < 4 { 1 } else { 2 }).collect();
        let world = World {
            width: 8.0,
            depth: 4.0,
            rooms: Rc::new(rooms),
            objects: Rc::new(vec![lamp(1.0, 1.0), lamp(2.0, 5.0)]),
            ..World::default()
        };
        let plot = [0.0, 0.0, 8.0, 4.0];
        let kinds = |l: &LotLamps| {
            let mut k: Vec<_> = l.lights.iter().map(|l| (l.room, l.fill)).collect();
            k.sort_unstable();
            k
        };
        assert_eq!(
            kinds(&lot_lamps(&world, plot, 0.0, &content, &[])),
            [(1, false), (2, false)]
        );
        let closed = [ClosedPart {
            plot: 7.0,
            storey: 0.0,
            rects: vec![TileRect {
                x: 4.0,
                z: 0.0,
                w: 4.0,
                d: 4.0,
            }],
        }];
        assert_eq!(
            kinds(&lot_lamps(&world, plot, 0.0, &content, &closed)),
            [(1, false), (2, true)]
        );
        // (Another storey's part closes nothing here.)
        let upstairs = [ClosedPart {
            storey: 1.0,
            ..closed[0].clone()
        }];
        assert_eq!(
            kinds(&lot_lamps(&world, plot, 0.0, &content, &upstairs)),
            [(1, false), (2, false)]
        );
    }
}
