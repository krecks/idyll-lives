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
/// The garden birds as the lot view keeps them.
type BirdLife = client_scene::birds::Birds<birds::BirdDraw, birds::Manifest>;
mod build_mode;
mod faces;
mod house;
mod land;
mod lights;
mod lot_made;
mod outdoors;
pub(super) mod overview;
mod pictures;
mod play;
pub use play::Opened;
#[cfg(target_arch = "wasm32")]
mod llm_try;
#[cfg(feature = "bench")]
mod previews;
mod residents;
mod rides;
mod save_picture;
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

/// The lot's interior lights as placed (`lamps::place_lights`, ground storey) and the rooms they keep to.
struct LotLamps {
    lights: Vec<RoomLight>,
    rooms: LampRooms,
    /// The storey in view's rooms without windows (`house::dark`): their lights on by day too.
    dimmed: HashSet<u32>,
}

impl LotLamps {
    /// No lights (the gallery's models).
    fn none() -> LotLamps {
        LotLamps {
            lights: Vec::new(),
            rooms: LampRooms::default(),
            dimmed: HashSet::new(),
        }
    }
}

/// The lamps between frames: where they stand, their fades, the switched-off set and what was last sent up.
struct LampState {
    placed: LotLamps,
    /// `placed.lights` in the order the interior lights take them (`lamps::assign`).
    order: Vec<RoomLight>,
    levels: Levels,
    /// The time of day's lamp level and exposure, the preset's many lamps, `nolamps`, when last worked out.
    night: Option<(f64, f64, bool, bool)>,
    /// Something to send up (the placement, a fade, the lamps switched).
    dirty: bool,
    last: f64,
    /// The rooms where everyone is asleep, and those with someone awake, as of the newest snapshot (`rooms_seen`).
    dark: HashSet<u32>,
    awake: HashSet<u32>,
    /// When who is up in the neighbours' houses was last looked for, and their boxes bucketed (`BoxGrid`).
    neighbours_at: f64,
    /// What `dark` and `awake` were worked out from: the newest snapshot's step, the one shown (its buffer), the world.
    seen_of: Option<(f64, usize, usize, Rc<World>)>,
    houses: Option<(
        Vec<client_scene::box_grid::Box>,
        client_scene::box_grid::BoxGrid,
    )>,
}

/// The lot's storeys as the lamps' shadows read them (`LampView`), seen from the play camera (never the town view).
struct Storeys(PlotView);

impl ShadowView for Storeys {
    fn storey(&self) -> i32 {
        self.0.storey as i32
    }
    fn storey_of(&self, z: f64) -> i32 {
        storey_of_row(&self.0.layout, z) as i32
    }
    fn row_of(&self, k: i32) -> f64 {
        storey_row(&self.0.layout, f64::from(k))
    }
    fn whole(&self) -> bool {
        false
    }
}

/// The storey a placed light is on (`lot_lamps` lifts each to its storey's height).
fn light_storey(l: &RoomLight) -> f64 {
    (l.y / WALL_HEIGHT).floor()
}

/// The storeys shown with `storey` in view, from the lowest: the basement alone, or the
/// ground up to it.
fn shown_storeys(storey: f64) -> Vec<f64> {
    if storey < 0.0 {
        vec![storey]
    } else {
        (0..=storey as u32).map(f64::from).collect()
    }
}

/// The lot's shades, screens and fires glow with the lamps (`LotContents.applyGlow`); no window glow or pools yet.
struct LotGlows<'a>(Option<&'a mut Contents>);

/// The lamps' light as the things' glows read it.
struct Glowing<'a, 'b>(&'a GlowLight<'b>);

impl client_scene::objects::GlowLight for Glowing<'_, '_> {
    fn level(&self) -> f64 {
        self.0.level
    }
    fn dark(&self) -> f64 {
        self.0.dark
    }
    fn lamp_on(&self, id: f64) -> f64 {
        self.0.lamp_on(id as u32)
    }
    fn room_on(&self, room: u16) -> f64 {
        self.0.room_on(u32::from(room))
    }
    fn dimmed(&self, room: u16) -> bool {
        self.0.dimmed(u32::from(room))
    }
}

impl LampHooks for LotGlows<'_> {
    fn set_window_glow(&mut self, _: &HashMap<u32, f64>) -> bool {
        false
    }
    fn apply_glow(&mut self, light: &GlowLight) -> bool {
        self.0
            .as_mut()
            .is_some_and(|c| c.objects.apply_glow(&Glowing(light)))
    }
    fn pools(&mut self) -> bool {
        false
    }
}

/// The rooms of `plot` on the storeys shown with `storey` in view: rooms by day take their
/// share of the sky, and each lamp keeps to its room.
fn lot_rooms(world: &World, plot: [f64; 4], storey: f64) -> client_render::rooms::RoomMask {
    let tile = |v: f64| v.max(0.0) as u32;
    let layout = plot_view(world, plot, storey).layout;
    let shown = shown_storeys(storey);
    let rows: Vec<u32> = (shown.iter())
        .map(|&k| tile(storey_row(&layout, k)))
        .collect();
    let diagonals = world.diagonals.as_deref().map_or(&[][..], |d| &d[..]);
    mark_rooms(
        (tile(world.width), tile(world.depth)),
        &world.rooms,
        diagonals,
        plot.map(tile),
        shown[0] as i32,
        &rows,
    )
    .0
}

/// Where the ground is dug away with `storey` in view: with the basement in view over the pit
/// (`house::PIT_MARGIN` past the plot); from the ground up over the flights of stairs down (their stairwells open onto
/// it); else nowhere (also in a world without basements).
fn dig_rect(
    world: &World,
    plot: [f64; 4],
    storey: f64,
    content: Option<&Content>,
) -> Option<[f32; 4]> {
    world.basement?;
    let rects = if storey < 0.0 {
        let m = house::PIT_MARGIN;
        vec![[
            plot[0] - m,
            plot[1] - m,
            plot[2] + 2.0 * m,
            plot[3] + 2.0 * m,
        ]]
    } else {
        house::stairs_down(world, content?, plot)
    };
    let corner = |f: fn(f64, f64) -> f64, i: usize, far: bool| {
        (rects.iter())
            .map(|r| r[i] + if far { r[i + 2] } else { 0.0 })
            .reduce(f)
    };
    Some(
        [
            corner(f64::min, 0, false)?,
            corner(f64::min, 1, false)?,
            corner(f64::max, 0, true)?,
            corner(f64::max, 1, true)?,
        ]
        .map(|v| v as f32),
    )
}

/// The lights of the home `plot` on the storeys shown with `storey` in view, each at its storey's height over the
/// ground's rows, and the rooms they keep to. No lamp
/// in a `closed` part (under its lid).
fn lot_lamps(
    world: &World,
    [x, z, w, d]: [f64; 4],
    storey: f64,
    content: &Content,
    closed: &[client_scene::flat_lids::ClosedPart],
) -> LotLamps {
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    let (width, depth) = (world.width as u32, world.depth as u32);
    let shown = shown_storeys(storey);
    let rows: Vec<f64> = shown.iter().map(|&k| storey_row(&layout, k)).collect();
    let diagonals = world.diagonals.as_deref().map_or(&[][..], Vec::as_slice);
    let in_view = |tx: f64, tz: f64| {
        let k = storey_of_row(&layout, tz);
        let row = tz - storey_row(&layout, k);
        storey_shown(k, storey) && tx >= x && tx < x + w && row >= z && row < z + d
    };
    let mut tiles = lamps::RoomTiles::new();
    for row in &rows {
        let rect = [x, z + row, x + w, z + row + d].map(|v| v.max(0.0) as u32);
        tiles.extend(lamps::room_tiles(
            width,
            &world.rooms,
            diagonals,
            rect,
            |tx, tz| in_view(f64::from(tx), f64::from(tz)),
        ));
    }
    let room_at = |tx: f64, tz: f64| {
        let (tx, tz) = (tx as u32, tz as u32);
        if tx < width && tz < depth {
            world
                .rooms
                .get((tz * width + tx) as usize)
                .copied()
                .unwrap_or(0)
        } else {
            0
        }
    };
    // (A closed part's lamps are left out under its lid; its rooms keep their fill.)
    let mut lights = lamps::place_lights(
        world.objects.iter().map(|o| o.as_ref()),
        room_at,
        |tx, tz| {
            let k = storey_of_row(&layout, tz);
            in_view(tx, tz)
                && !client_scene::flat_lids::in_closed(
                    closed,
                    tx + 0.5,
                    tz - storey_row(&layout, k) + 0.5,
                    k,
                )
        },
        &tiles,
        |def| content.object(def).and_then(|d| d.light.as_ref()),
    );
    // (Lot rows to the picture's: a storey's rows lie over the ground's, a storey's height up.)
    for l in &mut lights {
        let k = storey_of_row(&layout, l.z);
        l.z -= storey_row(&layout, k);
        l.y += k * WALL_HEIGHT;
    }
    let rooms = LampRooms::mark(
        (width, depth),
        &world.rooms,
        diagonals,
        [x, z, w, d].map(|v| v.max(0.0) as u32),
        shown[0] as i32,
        &rows.iter().map(|r| *r as u32).collect::<Vec<_>>(),
    );
    let dimmed = house::dark(world, [x, z, w, d], storey).0;
    LotLamps {
        lights,
        rooms,
        dimmed,
    }
}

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
    street_cut: Option<(u32, bool)>,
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
    /// The look bits and walls down the things on the walls were last cut by (None: not yet, a new lot).
    cut: Option<(u32, bool)>,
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
    let mut save = bytes(&at(page, &format!("../bench/{scene}.json.gz"))?).await?;
    // (A server may have unpacked it already.)
    if save.starts_with(&[0x1f, 0x8b]) {
        save = gunzip(&save).await.map_err(|e| e.to_string())?;
    }
    let save = String::from_utf8(save).map_err(|e| e.to_string())?;
    Ok((content, save, None))
}

/// The game's content, merged from `base.json` and the files it includes.
pub(super) async fn content(page: &str) -> Result<String, String> {
    let base = text(&at(page, "../content/base.json")?).await?;
    let includes: Vec<String> = serde_json::from_str::<Value>(&base)
        .ok()
        .and_then(|v| serde_json::from_value(v["include"].clone()).ok())
        .unwrap_or_default();
    let mut files = vec![("base.json".to_string(), base)];
    for name in includes {
        let t = text(&at(page, &format!("../content/{name}"))?).await?;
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
    let root = at(page, "../assets/")?;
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
    let entries: RefCell<HashMap<String, Option<Rc<ModelEntryX>>>> = RefCell::default();
    let entry = |key: &str| -> Option<Rc<ModelEntryX>> {
        entries
            .borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                let e = assets.entries.get(key)?;
                serde_json::from_value(e.clone()).ok().map(Rc::new)
            })
            .clone()
    };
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
    let mut things = Vec::new();
    for p in &contents.objects.placed {
        let Some(placement) = contents.placement_of(p.pop.matrices, p.pop.index) else {
            continue;
        };
        let templates = contents.templates_of(placement);
        let templates = if templates.is_empty() {
            vec![scene.placed[placement].template]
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
        things.push(build_mode::Thing {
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
        });
    }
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

/// The world as a big world's ground lays it out (`land_world` of the house's copy with the roads' junctions and the
/// parking).
fn land_structure(world: &World) -> client_base::protocol_world::WorldStructure {
    let mut s = house::structure(world);
    s.junctions = world.junctions.as_deref().cloned();
    s.parking = world.parking.as_deref().cloned();
    s.car_parks = world.car_parks.as_deref().cloned();
    // (The land reads no version: a world patched since, a door opened, is the same land, `land_parts` keeps it.)
    s.version = 0.0;
    client_scene::nature::render_data::land_world(&s)
}

/// The last big world's ground and plants as made (off the GPU), with the land (`LAND_MADE`'s input) and growth they
/// were made for, the plants with the lawn's mask and the `?diag=` they were made with: another lot's on the same land
/// is a copy, with that lot's slots and pad (a focus switch: half a second of this thread otherwise).
struct KeptLand {
    land: Rc<[u8]>,
    growth: client_scene::nature::Growth,
    ground: Ground<'static>,
    plants: Option<(client_scene::nature::LawnMask, Diag, Plants)>,
}

thread_local! {
    static GROUND_KEPT: RefCell<Option<KeptLand>> = const { RefCell::new(None) };
}

/// The kept plants (`GROUND_KEPT`) for the lawn `mask`, `quality` and `diag` (on the kept ground's land), lowered by
/// `datum`.
fn kept_plants(
    mask: &client_scene::nature::LawnMask,
    quality: &QualitySettings,
    diag: Diag,
    datum: f64,
) -> Option<Plants> {
    let land = LAND_MADE.with_borrow(|m| m.input.clone())?;
    GROUND_KEPT.with_borrow(|k| {
        let k = k.as_ref().filter(|k| Rc::ptr_eq(&k.land, &land))?;
        let (m, d, plants) = k.plants.as_ref()?;
        let far = [quality.open_world.woods_far, quality.open_world.flowers_far];
        (m == mask && *d == diag && plants.far == far && plants.casts == quality.landscape_shadows)
            .then(|| plants.unattached(datum))
    })
}

/// `plants` (made afresh on the kept ground's land, with `mask` and `diag`) kept for the next lot.
fn keep_plants(mask: client_scene::nature::LawnMask, diag: Diag, plants: &Plants) {
    let Some(land) = LAND_MADE.with_borrow(|m| m.input.clone()) else {
        return;
    };
    GROUND_KEPT.with_borrow_mut(|k| {
        if let Some(k) = k.as_mut().filter(|k| Rc::ptr_eq(&k.land, &land)) {
            k.plants = Some((mask, diag, plants.unattached(plants.datum)));
        }
    });
}

/// The preset's growth: the lawn's share, the woods' squares (the plants grow from the layout made with it).
fn growth(quality: &QualitySettings) -> client_scene::nature::Growth {
    client_scene::nature::Growth {
        lawn_density: quality.lawn_density,
        lawn_lod: quality.street_lod,
        woods_cell: quality.woods_cell,
        big_woods_cell: quality.open_world.woods_cell,
    }
}

/// `ground` (made afresh by `land_ground` for the land `LAND_MADE` has) kept for the next lot, its plants not yet.
fn keep_ground(ground: &Ground<'static>, quality: &QualitySettings) {
    let Some(land) = LAND_MADE.with_borrow(|m| m.input.clone()) else {
        return;
    };
    GROUND_KEPT.set(Some(KeptLand {
        land,
        growth: growth(quality),
        ground: ground.unattached(ground.looks),
        plants: None,
    }));
}

/// A big world's ground: its land laid out (the world's size, lots, meta and junctions: `land_world`), every
/// tile shaded, the pads drawn; `home`: the viewed plot's middle, whose pad is the datum. Or the one kept for the same
/// land (`GROUND_KEPT`) copied. True: made afresh. shortcut: the land's world is leaked (the layout borrows it for as
/// long as the lot lives; one a land here), until the session keeps the world the landscape is laid from.
fn land_ground(
    world: &World,
    home: [f64; 2],
    slot: u16,
    stone: u16,
    reach: [f64; 2],
    quality: &QualitySettings,
    shaded: Option<&[u8]>,
) -> (Land, bool) {
    let growth = growth(quality);
    let land = LAND_MADE.with_borrow(|m| m.input.clone());
    let kept = GROUND_KEPT.with_borrow(|k| {
        let KeptLand { ground, .. } = k.as_ref().filter(|k| {
            land.as_ref().is_some_and(|land| Rc::ptr_eq(&k.land, land))
                && k.growth == growth
                && k.ground.looks.reach == reach
        })?;
        let datum = ground.layout.pad_at(home[0], home[1]).unwrap_or(0.0);
        Some(ground.unattached(Looks {
            slot,
            stone,
            datum,
            reach,
        }))
    });
    let made = kept.is_none();
    let ground = kept.unwrap_or_else(|| {
        let land: &'static client_base::protocol_world::WorldStructure =
            Box::leak(Box::new(land_structure(world)));
        let layout = client_scene::nature::LandscapeLayout::new(land, growth);
        let datum = layout.pad_at(home[0], home[1]).unwrap_or(0.0);
        // (Its tiles' shading made in a job worker meanwhile, where it was: the same land, `Ground::shaded`.)
        Ground::shaded(
            layout,
            Looks {
                slot,
                stone,
                datum,
                reach,
            },
            shaded,
        )
    });
    // Its water: the flow worked out, the sheet, the ponds; the clouds' band's picture.
    let datum = ground.looks.datum;
    let water = Water::new(&ground.layout, ground.tiles.frame.expect("laid"), datum);
    ((ground, water, client_render::sky::clouds_rgba()), made)
}

/// The world as the lawn reads it: the house's copy with what it leaves out (fences' damp feet and shade, the roads'
/// junctions, the poles).
fn lawn_structure(world: &World) -> client_base::protocol_world::WorldStructure {
    client_base::protocol_world::WorldStructure {
        fences: world.fences.as_deref().cloned(),
        junctions: world.junctions.as_deref().cloned(),
        parking: world.parking.as_deref().cloned(),
        car_parks: world.car_parks.as_deref().cloned(),
        light_poles: world.light_poles.as_deref().cloned(),
        taxi_bays: world.taxi_bays.as_deref().cloned(),
        pull_over_streets: world.pull_over_streets.as_deref().cloned(),
        flats: world.flats.as_deref().cloned(),
        exits: (*world.exits).clone(),
        ..house::structure(world)
    }
}

thread_local! {
    /// The job workers a big world's grass field's land part and its ground tiles' shading are made in, side by side,
    /// while its lot builds; None (a page without the shell's files): made on this thread.
    static LAND_JOBS: RefCell<Option<[client_web::jobs::Jobs; 2]>> = const { RefCell::new(None) };
}

/// A big world's land parts made in the job workers (its ground's shading, its grass field's land part), kept for the
/// land they were made from: a focus switch on the same land asks for neither again (2 s of every switch otherwise).
#[derive(Default)]
struct LandMade {
    input: Option<Rc<[u8]>>,
    parts: [Option<Rc<Vec<u8>>>; 2],
}

thread_local! {
    static LAND_MADE: RefCell<LandMade> = RefCell::default();
}

/// A land part: kept from an earlier build of the same land, or asked of a job worker (for this land's `input`).
enum LandPart {
    Kept(Rc<Vec<u8>>),
    Asked(client_web::jobs::Answer, Rc<[u8]>),
}

impl LandPart {
    /// The part's bytes (None: its job failed); one asked for is kept while the land is the last one asked for.
    async fn get(self, k: usize) -> Option<Rc<Vec<u8>>> {
        match self {
            LandPart::Kept(b) => Some(b),
            LandPart::Asked(answer, input) => {
                let b = Rc::new(answer.await.ok()?);
                LAND_MADE.with_borrow_mut(|m| {
                    if m.input.as_ref().is_some_and(|i| Rc::ptr_eq(i, &input)) {
                        m.parts[k] = Some(b.clone());
                    }
                });
                Some(b)
            }
        }
    }
}

/// The shading and the grass of the land `input` (`land_structure`'s, serialised), kept or asked of the job workers;
/// None: no job workers (made on this thread).
fn land_parts(input: Vec<u8>) -> Option<[LandPart; 2]> {
    let jobs = LAND_JOBS.with(|j| j.borrow().clone());
    LAND_MADE.with_borrow_mut(|m| {
        if m.input.as_deref() != Some(&input[..]) {
            *m = LandMade {
                input: Some(input.into()),
                parts: [None, None],
            };
        }
        let input = m.input.clone()?;
        let part = |k: usize, kind: &str| match &m.parts[k] {
            Some(b) => Some(LandPart::Kept(b.clone())),
            None => Some(LandPart::Asked(
                jobs.as_ref()?[k].ask(kind, input.to_vec(), None),
                input.clone(),
            )),
        };
        Some([part(0, "land-shade")?, part(1, "land-grass")?])
    })
}

/// Big worlds' grass (its land part) and ground shading made in job workers of `script` (`job-worker.js`) from now on.
pub fn land_jobs(script: &str) {
    let jobs = || client_web::jobs::Jobs::web(script, None, client_web::jobs::IDLE_MS);
    LAND_JOBS.with(|j| *j.borrow_mut() = Some([jobs(), jobs()]));
}

/// The ground's mesh this far round the lot's middle (m).
const LAWN_REACH: f32 = 256.0;
/// The ground's finest squares (2 m) this far round it.
const LAWN_NEAR: f32 = 64.0;

/// The lawn round the lot at `centre`: the land laid out as the landscape does (`LandscapeLayout`), the grass field
/// with the town's mask (`grass_field`), the ground's grid shaded by the land, all
/// lowered by the datum (a land the town follows: the lot's pad), the lots left out there.
fn lawn_parts(world: &World, centre: [f32; 3], slot: u16) -> LawnParts {
    use client_scene::nature::grass::grass_field;
    use client_scene::nature::{Growth, LandscapeLayout};
    let t0 = js_sys::Date::now();
    let structure = lawn_structure(world);
    let layout = LandscapeLayout::new(&structure, Growth::default());
    let painter = layout.painter();
    let mut field = grass_field(&structure, &painter, layout.ring);
    let (cx, cz) = (f64::from(centre[0]), f64::from(centre[2]));
    let datum = layout.pad_at(cx, cz).unwrap_or(0.0) as f32;
    for k in (0..field.ground.len()).step_by(3) {
        field.ground[k] -= datum;
    }
    // A big world's nearest tiles' 2 m squares round the lot, its far tiles' 8 m past them, that one lowered 0.3 m
    // so the near grid is the one seen where both are.
    let shade = |p: &mut [f32]| {
        let mut c = vec![0.0; p.len() / 3 * 4];
        painter.shade_terrain(p, &mut c);
        c
    };
    let grid = |reach: f32, step: f32, lower: f32| {
        let at = [centre[0] - reach, centre[2] - reach];
        ground_grid(
            at,
            step,
            (reach * 2.0 / step) as usize,
            datum + lower,
            shade,
        )
    };
    let mut ground = grid(LAWN_NEAR, 2.0, 0.0);
    let far = grid(LAWN_REACH, 8.0, 0.3);
    let base = ground.vertices.len() as u32;
    ground.vertices.extend(far.vertices);
    ground.indices.extend(far.indices.iter().map(|i| i + base));
    // shortcut: no pad mask: the lots' slabs are not drawn yet, so the grid stands in for them too (inside a
    // lot the built surface is the pad's height); pass the mask (`roads::pads::pad_mask`) once the slabs come.
    let pads = None;
    let count = |v: &[u8]| v.iter().filter(|b| **b > 0).count();
    web_sys::console::log_1(
        &format!(
            "[client] the lot's lawn: {:.0} ms; field {}x{}, patches {}/{}, town {}x{} ({} lawn, {} of {} shaded), lawn map {} B, ground {} vertices",
            js_sys::Date::now() - t0,
            field.w,
            field.d,
            count(&field.patches),
            field.patches.len(),
            field.town_w,
            field.town_d,
            count(&field.town),
            count(&field.shade),
            field.shade.len(),
            field.lawn.len(),
            ground.vertices.len()
        )
        .into(),
    );
    LawnParts {
        field,
        ground,
        slot,
        pads,
    }
}

thread_local! {
    /// The last big world's grass field (its town part made, not lowered) and the land part it grew from (`LAND_MADE`'s):
    /// the next lot's on the same land made again only round what changed on the lawn (a focus switch: nothing, or a
    /// door; `lawn_changes`).
    static TOWN_GRASS: RefCell<Option<(Rc<Vec<u8>>, client_scene::nature::grass::GrassField)>> =
        const { RefCell::new(None) };
}

/// A big world's lawn (`lawn_parts` there): the grass field alone, its land part from the job (`part`, as
/// `grass_bytes` wrote it; None: made here from the ground's layout, the same land: `render_data`), its town mask made
/// here (or the last one's carried over: `TOWN_GRASS`), lowered by the lot's pad as the land is (the ground is the
/// land's own: no mesh).
fn lawn_on_land(
    world: &World,
    centre: [f32; 3],
    slot: u16,
    layout: &client_scene::nature::LandscapeLayout,
    part: Option<Rc<Vec<u8>>>,
) -> LawnParts {
    use client_scene::nature::grass::{grass_field, town_grass};
    use client_scene::nature::render_data::{grass_of_bytes, with_town_grass};
    use client_scene::nature::{LawnChange, lawn_changes};
    let t0 = js_sys::Date::now();
    let structure = lawn_structure(world);
    let from_job = part.is_some();
    let kept = TOWN_GRASS
        .take()
        .filter(|(b, _)| part.as_ref().is_some_and(|p| Rc::ptr_eq(p, b)));
    let mut field = match kept {
        Some((_, mut field))
            if let Some(was) = field.made_for().cloned()
                && let Some(rects) = lawn_changes(&was, &structure) =>
        {
            let change = LawnChange {
                was: &was,
                rects: &rects,
            };
            town_grass(&mut field, &structure, None, None, Some(&change));
            field
        }
        _ => match part.as_deref().and_then(|b| grass_of_bytes(b)) {
            Some(part) => with_town_grass(part, &structure),
            None => grass_field(&structure, &layout.painter(), layout.ring),
        },
    };
    if let Some(part) = part {
        TOWN_GRASS.set(Some((part, field.clone())));
    }
    let (cx, cz) = (f64::from(centre[0]), f64::from(centre[2]));
    let datum = layout.pad_at(cx, cz).unwrap_or(0.0) as f32;
    for k in (0..field.ground.len()).step_by(3) {
        field.ground[k] -= datum;
    }
    web_sys::console::log_1(
        &format!(
            "[client] the land's lawn: {:.0} ms here (its land part {}); field {}x{}, town {}x{}",
            js_sys::Date::now() - t0,
            if from_job { "from a job" } else { "made here" },
            field.w,
            field.d,
            field.town_w,
            field.town_d,
        )
        .into(),
    );
    LawnParts {
        field,
        ground: client_render::lawn::Ground::default(),
        slot,
        pads: None,
    }
}

/// A big world's ground, its water and the clouds' band's picture (`land_ground`).
type Land = (Ground<'static>, Water, Vec<u8>);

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

/// `?gallery=1`: the dev gallery's models in a grid (its flags: `keys`, `cols`, `gap`, `ground=0`,
/// `alpha`, `beta`, `radius`, `target`), under the dev pages' stage light (`lot::page_lighting`), Classic unless
/// `look=soft`. In a `dev` build the
/// models' names (`labels=0`: none) and residents for scale (`scale=adult|child|all`). Not here: the game camera
/// (`camera=game`), far versions (`far`). `still` stops the wind (and the residents after their first second),
/// `daylight=` sets the leaves' daylight.
#[derive(Clone)]
struct Gallery {
    keys: Vec<String>,
    cols: Option<usize>,
    gap: Option<f64>,
    ground: bool,
    alpha: f64,
    beta: f64,
    radius: Option<f64>,
    target: Vec<f64>,
    /// `?filter=`: the default list's keys containing it.
    filter: Option<String>,
    /// `?scale=`: who stands beside each model, nearest first (life stage, female).
    scale: Vec<(&'static str, bool)>,
    still: bool,
    labels: bool,
    /// `?dev=<page>`: the dev page asked for in place of the models' grid (`dev::Page`).
    #[cfg(feature = "dev")]
    page: Option<crate::dev::Page>,
}

/// An orbit: alpha, beta, radius, target; the lens's field of view and near plane.
type Pose = (f64, f64, f64, [f64; 3], f32, f32);

impl Gallery {
    fn of(url: &str) -> Option<Gallery> {
        #[cfg(feature = "dev")]
        let page = match crate::dev::Page::of(url) {
            Some(Ok(page)) => Some(page),
            Some(Err(why)) => {
                web_sys::console::error_1(&format!("[client] dev page: {why}").into());
                None
            }
            None => None,
        };
        #[cfg(feature = "dev")]
        let dev = page.is_some();
        #[cfg(not(feature = "dev"))]
        let dev = false;
        if !dev {
            param(url, "gallery")?;
        }
        let decoded = |k: &str| {
            param(url, k)
                .map(|v| js_sys::decode_uri_component(v).map_or(v.to_string(), String::from))
        };
        let number = |k: &str| decoded(k).and_then(|v| v.parse::<f64>().ok());
        Some(Gallery {
            keys: decoded("keys")
                .map(|k| k.split(',').map(String::from).collect())
                .unwrap_or_default(),
            cols: number("cols").filter(|c| *c >= 1.0).map(|c| c as usize),
            gap: number("gap").filter(|g| *g > 0.0),
            ground: decoded("ground").as_deref() != Some("0"),
            alpha: number("alpha").unwrap_or(PI / 2.0 - 0.6),
            beta: number("beta").unwrap_or(1.15),
            radius: number("radius").filter(|r| *r > 0.0),
            target: decoded("target")
                .map(|t| t.split(',').filter_map(|x| x.parse().ok()).collect())
                .unwrap_or_default(),
            filter: decoded("filter"),
            scale: match decoded("scale").as_deref() {
                Some("adult") => vec![("adult", false), ("adult", true)],
                Some("child") => vec![("child", false)],
                Some("all") => vec![
                    ("adult", true),
                    ("teen", false),
                    ("child", true),
                    ("elder", false),
                ],
                _ => Vec::new(),
            },
            still: param(url, "still").is_some(),
            labels: decoded("labels").as_deref() != Some("0"),
            #[cfg(feature = "dev")]
            page,
        })
    }
}

/// What the gallery adds in a `dev` build: its residents for scale and its labels.
#[cfg(feature = "dev")]
type GalleryDev = (Option<crate::dev::Running>, crate::dev::labels::Words);
#[cfg(not(feature = "dev"))]
type GalleryDev = ();

/// The gallery's scene and the camera's pose.
async fn gallery(
    g: Gallery,
    assets: Rc<Assets>,
    layers: bool,
) -> Result<(Built, Pose, GalleryDev), String> {
    /// Residents beside a model: the nearest this far past its left side, the rest this far apart (m).
    const BESIDE: f64 = 0.45;
    const APART: f64 = 0.6;
    let mut scene = Scene {
        layers,
        ..Scene::default()
    };
    // (No `keys`: the plants; `filter=` the models with it in their key instead.)
    let mut g = g;
    if g.keys.is_empty() {
        const NATURE: [&str; 8] = [
            "tree",
            "pine",
            "bush",
            "hedge",
            "garden",
            "flowers",
            "flowerbed",
            "plant",
        ];
        // (In the manifests' order, as `assets.keys('model')`.)
        g.keys = (assets.order.iter())
            .filter(|k| {
                let shown = match &g.filter {
                    Some(f) => k.contains(f.as_str()),
                    None => (k.strip_prefix("model."))
                        .is_some_and(|r| NATURE.iter().any(|n| r.starts_with(n))),
                };
                shown
                    && !k.ends_with(".far")
                    && assets.entries.get(*k).is_some_and(|e| e["type"] == "model")
            })
            .cloned()
            .collect();
    }
    let mut made = Vec::new();
    for key in &g.keys {
        made.push(template(&mut scene, &assets, key).await);
    }
    // (A model without a file: a metre's outline, nothing drawn.)
    let bounds: Vec<([f64; 3], [f64; 3])> = made
        .iter()
        .map(|t| match t {
            Some(t) => {
                let (lo, hi) = scene.bounds(*t);
                (lo.map(f64::from), hi.map(f64::from))
            }
            None => ([-0.5, 0.0, -0.5], [0.5, 0.0, 0.5]),
        })
        .collect();
    let n = g.keys.len().max(1);
    let cols = g.cols.unwrap_or((n as f64).sqrt().ceil() as usize).max(1);
    let rows = n.div_ceil(cols);
    let widest = bounds
        .iter()
        .map(|(lo, hi)| (hi[0] - lo[0]).max(hi[2] - lo[2]))
        .fold(0.0, f64::max);
    // (Residents for scale in a `dev` build only: they are the residents' sheets'.)
    let scale = if cfg!(feature = "dev") {
        &g.scale[..]
    } else {
        &[]
    };
    let beside = match scale.len() {
        0 => 0.0,
        n => BESIDE + n as f64 * APART,
    };
    let gap = g.gap.unwrap_or((widest + 1.0).max(1.5) + beside);
    if g.ground {
        // The pages' lawn: `#6F9A3E`, fully rough, plain PBR in every look.
        let mut lawn = Surface::plain(1.0, 0.0);
        lawn.flags = mat::CLASSIC;
        let slot = scene.surface(lawn);
        let half = [
            (cols as f64 * gap + 8.0) / 2.0,
            (rows as f64 * gap + 8.0) / 2.0,
        ]
        .map(|h| h as f32);
        let lawn = scene.ground([0.0; 3], half, slot, colour("#6F9A3E"));
        scene.place(lawn, &IDENTITY, flags::SHOWN);
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    // (At most `MAX_CHARACTERS` residents: the first models get theirs.)
    let with_residents =
        (client_scene::characters::rig::MAX_CHARACTERS / scale.len().max(1)).min(g.keys.len());
    let mut people = Vec::new();
    let mut labels = Vec::new();
    for (i, (t, (blo, bhi))) in made.iter().zip(&bounds).enumerate() {
        let x = ((i % cols) as f64 - (cols as f64 - 1.0) / 2.0) * gap;
        let z = -((i / cols) as f64 - (rows as f64 - 1.0) / 2.0) * gap;
        lo = [
            lo[0].min(x + blo[0]),
            lo[1].min(blo[1].min(bhi[1])),
            lo[2].min(z + blo[2]),
        ];
        hi = [
            hi[0].max(x + bhi[0]),
            hi[1].max(bhi[1]),
            hi[2].max(z + bhi[2]),
        ];
        if i < with_residents && !scale.is_empty() {
            // In a line on the model's own left (-x: the right of the picture, away from the camera, so they never
            // hide it), level with its front (deep things: a little behind it).
            for (j, &(stage, female)) in scale.iter().enumerate() {
                let rx = x + blo[0] - BESIDE - j as f64 * APART;
                people.push((rx, z + (bhi[2] - 0.3).max(0.0), stage, female));
            }
            lo[0] = lo[0].min(x + blo[0] - BESIDE - (scale.len() as f64 - 1.0) * APART - 0.3);
            hi[1] = hi[1].max(1.8);
        }
        if g.labels {
            let key = g.keys[i].trim_start_matches("model.").to_string();
            labels.push((key, [x, 0.0, z + (gap * 0.38).min(bhi[2] + 0.15)]));
        }
        if let Some(t) = t {
            let mut m = IDENTITY;
            (m[12], m[14]) = (x, z);
            scene.place(*t, &m, flags::SHOWN | flags::CASTS_SUN);
        }
    }
    if g.keys.is_empty() {
        (lo, hi) = ([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    }
    let mut target = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    match g.target[..] {
        [y] => target[1] = y,
        [x, y, z] => target = [x, y, z],
        _ => {}
    }
    let size = [0, 1, 2].map(|k| hi[k] - lo[k]);
    let reach = ((size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt() / 2.0).max(0.3);
    let radius = g.radius.unwrap_or(reach / (0.8f64 / 2.0).sin() * 1.1);
    // The sun's map over the models' square (`shadows.setSquare`).
    let square = (size[0] * size[0] + size[2] * size[2]).sqrt() / 2.0 + 2.0;
    let centre = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ]
    .map(|x| x as f32);
    let maps = maps(&scene, &assets, None).await;
    #[cfg(feature = "dev")]
    let dev = {
        let words = crate::dev::labels::Words {
            labels: (labels.into_iter())
                .map(|(text, at)| crate::dev::labels::Label::tag(text, at))
                .collect(),
            ..Default::default()
        };
        let running = match people.is_empty() {
            true => None,
            false => {
                // Facing the camera.
                let spec =
                    crate::dev::characters::Spec::beside(&people, PI / 2.0 - g.alpha, g.still);
                let (registry, view) = residents::registry_and_view(&assets)
                    .ok_or("no manifest for the characters")?;
                let chars = client_scene::characters::residents::Characters::new(
                    view, registry, None, true,
                );
                let sheet =
                    crate::dev::characters::Sheet::make(&spec, chars, &mut CharacterFetch).await?;
                Some(crate::dev::Running::Gallery(Box::new(sheet)))
            }
        };
        (running, words)
    };
    #[cfg(not(feature = "dev"))]
    let _ = (people, labels, g.still);
    #[cfg(not(feature = "dev"))]
    let dev = ();
    Ok((
        (
            scene,
            maps,
            centre,
            square as f32,
            LotLamps::none(),
            None,
            None,
            (Vec::new(), Vec::new(), house::Kept::default()),
        ),
        (g.alpha, g.beta, radius, target, 0.8, 0.1),
        dev,
    ))
}

/// A dev page's scene (`?dev=`): its lawn, its camera, and what runs on it.
#[cfg(feature = "dev")]
async fn dev_page(
    page: crate::dev::Page,
    assets: Rc<Assets>,
) -> Result<(Built, Pose, crate::dev::Running, crate::dev::labels::Words), String> {
    let mut scene = Scene::default();
    let mut words = crate::dev::labels::Words::default();
    let (lawn, orbit, fov, near, reach, running) = match page {
        crate::dev::Page::Characters(spec) => {
            let (registry, view) =
                residents::registry_and_view(&assets).ok_or("no manifest for the characters")?;
            let chars =
                client_scene::characters::residents::Characters::new(view, registry, None, true);
            let sheet =
                crate::dev::characters::Sheet::make(&spec, chars, &mut CharacterFetch).await?;
            words.labels.clone_from(&spec.labels);
            (
                spec.ground.then_some(spec.lawn),
                spec.orbit,
                spec.fov,
                spec.near,
                spec.reach,
                crate::dev::Running::Characters(Box::new(sheet)),
            )
        }
        // (Its pictures are the previews' own, drawn over the canvas: `previews.rs` `show_page`.)
        crate::dev::Page::Previews(_) => (
            None,
            (0.0, 1.0, 1.0, [0.0; 3]),
            0.8,
            0.1,
            1.0,
            crate::dev::Running::Still(client_render::lot::page_lighting()),
        ),
        crate::dev::Page::Poses(spec) => {
            let (lawn, orbit, reach, bench, labels) =
                poses_page(&mut scene, &spec, &assets).await?;
            words.labels = labels;
            // (The problems' line on the page as well as on the console.)
            words.problems = (!spec.problems.is_empty()).then(|| spec.problems.join("; "));
            let lawn = spec.ground.then_some(lawn);
            (
                lawn,
                orbit,
                0.8,
                0.05,
                reach,
                crate::dev::Running::Poses(Box::new(bench)),
            )
        }
        crate::dev::Page::Clips(spec) => {
            let (lawn, orbit, square, bench) = clips_page(&mut scene, &spec, &assets).await?;
            words = bench.words.clone();
            (
                Some(lawn),
                orbit,
                0.8,
                0.02,
                square,
                crate::dev::Running::Clips(Box::new(bench)),
            )
        }
    };
    if let Some((w, d)) = lawn {
        // The pages' lawn: fully rough, plain PBR in every look.
        let mut ground = Surface::plain(1.0, 0.0);
        ground.flags = mat::CLASSIC;
        let slot = scene.surface(ground);
        let half = [w as f32 / 2.0, d as f32 / 2.0];
        // (The residents' pages' own green; the others the stage's.)
        let green = match running {
            crate::dev::Running::Characters(_) | crate::dev::Running::Poses(_) => crate::dev::LAWN,
            crate::dev::Running::Still(_)
            | crate::dev::Running::Gallery(_)
            | crate::dev::Running::Clips(_) => crate::dev::clips::LAWN,
        };
        let lawn = scene.ground([0.0; 3], half, slot, colour(green));
        scene.place(lawn, &IDENTITY, flags::SHOWN);
    }
    let maps = maps(&scene, &assets, None).await;
    Ok((
        (
            scene,
            maps,
            [0.0, 1.0, 0.0],
            reach as f32,
            LotLamps::none(),
            None,
            None,
            (Vec::new(), Vec::new(), house::Kept::default()),
        ),
        (orbit.0, orbit.1, orbit.2, orbit.3, fov, near),
        running,
        words,
    ))
}

/// A model as the lot's things build it, for a dev page: its templates (a moving part each) and what is known of it.
#[cfg(feature = "dev")]
async fn dev_model(
    scene: &mut Scene,
    assets: &Assets,
    key: &str,
) -> Result<(Vec<usize>, Rc<client_scene::objects::TemplateInfo>), String> {
    let material = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    let value = assets.entries.get(key).ok_or(format!("no model {key}"))?;
    let entry: ModelEntryX =
        serde_json::from_value(value.clone()).map_err(|e| format!("{key}: {e}"))?;
    let url = entry.entry.url.clone().ok_or(format!("{key}: no file"))?;
    let copy = assets.copies.get(&url).cloned().unwrap_or(url);
    let file = bytes(&copy).await.and_then(|b| model::read(&b))?;
    Ok(contents::model_parts(scene, &entry, &file, &material))
}

/// The pose bench's scene (`?dev=poses`): the content read beside the page, each station's object
/// placed as it stands (its model at the middle of its footprint, at rest; a kind without a model draws nothing),
/// and the residents built on them: the lawn's size, the orbit, the sun map's reach and the bench.
#[cfg(feature = "dev")]
async fn poses_page(
    scene: &mut Scene,
    spec: &crate::dev::poses::Spec,
    assets: &Assets,
) -> Result<
    (
        (f64, f64),
        (f64, f64, f64, [f64; 3]),
        f64,
        crate::dev::poses::Bench,
        Vec<crate::dev::labels::Label>,
    ),
    String,
> {
    if !spec.problems.is_empty() {
        web_sys::console::warn_1(&format!("poses: {}", spec.problems.join("; ")).into());
    }
    let content = Rc::new(Content::new(&content(&spec.page).await?).map_err(|e| e.to_string())?);
    let layout = crate::dev::poses::layout(spec, &content);
    let mut models: HashMap<String, Vec<usize>> = HashMap::new();
    for o in &layout.objects {
        let key = content
            .object(&o.def)
            .map_or_else(|| format!("model.{}", o.def), |d| d.model.clone());
        if !models.contains_key(&key) {
            let made = match assets.entries.contains_key(&key) {
                true => dev_model(scene, assets, &key).await?.0,
                false => Vec::new(),
            };
            models.insert(key.clone(), made);
        }
        let mut place = IDENTITY;
        (place[12], place[14]) = (o.x + o.w / 2.0, o.z + o.d / 2.0);
        for &t in &models[&key] {
            scene.place(t, &place, flags::SHOWN | flags::CASTS_SUN);
        }
    }
    let (registry, view) =
        residents::registry_and_view(assets).ok_or("no manifest for the characters")?;
    let hair = client_worldgen::household::Palettes::of(&registry).hair;
    let chars = client_scene::characters::residents::Characters::new(
        view,
        registry,
        Some(content.clone()),
        true,
    );
    let bench =
        crate::dev::poses::Bench::make(spec, &layout, &content, &hair, chars, &mut CharacterFetch)
            .await?;
    let labels = layout.labels(spec);
    Ok((
        layout.lawn(),
        layout.orbit(spec),
        layout.reach(),
        bench,
        labels,
    ))
}

/// The clips page's models (`?dev=clips`), each part posed by its file's clips,
/// placed in rows: the lawn's size, the orbit, the sun map's reach and the bench that runs them. shortcut: framed for a
/// 16:9 canvas (the page is built before its canvas is known); a page of another shape gives `radius=`.
#[cfg(feature = "dev")]
async fn clips_page(
    scene: &mut Scene,
    spec: &crate::dev::clips::Spec,
    assets: &Assets,
) -> Result<
    (
        (f64, f64),
        (f64, f64, f64, [f64; 3]),
        f64,
        crate::dev::clips::Bench,
    ),
    String,
> {
    use crate::dev::clips::{Bench, Benched, Model};
    let keys: Vec<String> = if spec.keys.is_empty() {
        // (In the manifests' order, as `assets.keys('model')`.)
        (assets.order.iter())
            .filter(|k| {
                assets
                    .entries
                    .get(*k)
                    .is_some_and(|v| v["type"] == "model" && v.get("motions").is_some())
            })
            .cloned()
            .collect()
    } else {
        spec.keys.clone()
    };
    // Each model: its parts' templates, what is known of it (its clips), the entry's motions, its box.
    let mut made = Vec::new();
    for key in &keys {
        let value = assets.entries.get(key).ok_or(format!("no model {key}"))?;
        let (templates, info) = dev_model(scene, assets, key).await?;
        let size = info.outline.as_ref().map_or(
            Model {
                lo: [-0.5, 0.0, -0.5],
                hi: [0.5, 0.0, 0.5],
            },
            |o| Model {
                lo: [o.min_x, info.bottom.unwrap_or(0.0), o.min_z],
                hi: [o.max_x, info.height, o.max_z],
            },
        );
        made.push((key, templates, info, value.get("motions").cloned(), size));
    }
    let models: Vec<_> = made.iter().map(|m| m.4).collect();
    let layout = crate::dev::clips::layout(&models, spec.cols);
    let mut benched = Vec::new();
    let mut corners = Vec::new();
    for ((key, templates, info, motions, size), at) in made.into_iter().zip(&layout.at) {
        let mut place = IDENTITY;
        (place[12], place[14]) = (at[0], at[1]);
        // (Its name in front of its outline.)
        let (x, z) = match info.outline {
            Some(_) => ((size.lo[0] + size.hi[0]) / 2.0, size.hi[2]),
            None => (0.0, 0.5),
        };
        let mut m = Benched {
            name: key.trim_start_matches("model.").to_string(),
            info,
            motions,
            place,
            parts: Vec::new(),
            label: [at[0] + x, 0.0, at[1] + z + 0.12],
        };
        m.parts = vec![0; templates.len()];
        // At the page's first moment, and with every clip open (for the framing).
        let rest = m.pose(0.0, spec.clip.as_deref(), spec.hold, false).0;
        let open = m.pose(0.0, None, None, true).0;
        for (k, &t) in templates.iter().enumerate() {
            m.parts[k] = scene.placed.len();
            scene.place(t, &rest[k], flags::SHOWN | flags::CASTS_SUN);
            let (lo, hi) = scene.bounds(t);
            for q in [place, open[k]] {
                for c in 0..8 {
                    let p =
                        [0, 1, 2].map(|i| f64::from(if c >> i & 1 == 0 { lo[i] } else { hi[i] }));
                    corners.push(
                        [0, 1, 2]
                            .map(|j| p[0] * q[j] + p[1] * q[4 + j] + p[2] * q[8 + j] + q[12 + j]),
                    );
                }
            }
        }
        benched.push(m);
    }
    let (target, radius) =
        crate::dev::clips::frame(spec, &models, &layout, &corners, 16.0 / 9.0, 0.8);
    let lawn = (layout.widest + 8.0, layout.depth + 8.0);
    let square = layout.widest.hypot(layout.depth) / 2.0 + 2.0;
    Ok((
        lawn,
        (spec.alpha, spec.beta, radius, target),
        square,
        Bench::new(benched, spec),
    ))
}

/// What the game says of itself for the screens: the clock, the player's household and who lives in it.
#[derive(Default)]
pub struct Story {
    pub day: f64,
    pub minute: f64,
    /// The player's household: its id and name (from the first world).
    pub home: Option<f64>,
    pub household: String,
    /// Every resident told so far: name and household.
    names: std::collections::BTreeMap<u64, (String, Option<f64>)>,
    /// Counts up when anything here changed.
    pub generation: u64,
}

impl Story {
    fn hear(&mut self, u: &client_base::protocol_ui::UiUpdate) {
        (self.day, self.minute) = (u.day, u.minute);
        for sim in u.sims.iter().flatten() {
            let e = self.names.entry(sim.id as u64).or_default();
            if let Some(Some(name)) = &sim.name {
                e.0.clone_from(name);
            }
            if let Some(household) = sim.household {
                e.1 = household;
            }
        }
        for gone in u.sims_gone.iter().flatten() {
            self.names.remove(&(*gone as u64));
        }
        self.generation += 1;
    }

    /// The player's residents' names.
    pub fn members(&self) -> Vec<String> {
        self.names
            .values()
            .filter(|(_, h)| self.home.is_some() && *h == self.home)
            .map(|(n, _)| n.clone())
            .collect()
    }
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

    /// The storey the lot is drawn with: the session's, of those `world` has (the basement's in a world with them).
    fn storey(&self, world: &World) -> f64 {
        let top = world.storeys.unwrap_or(1.0) - 1.0;
        let asked = self.game.as_ref().filter(|_| !self.build.staged());
        let lowest = client_base::storeys::lowest_storey(world.basement);
        asked.map_or(0.0, |g| g.storey).clamp(lowest, top.max(0.0))
    }

    /// Storey `storey` in view: the house's storeys not shown and their
    /// things out of sight (with the basement in view, all but the basement and its pit: the ground storey, its
    /// garden's share of the street), the rooms and the lights those of the storeys shown, the items, the picks and
    /// Build mode's previews on it; the ground dug away over the pit, or from the ground up over the stairs down, and
    /// the light underground. Nothing is built: the lot has every storey.
    fn show_storey(&mut self, storey: f64, renderer: &mut Renderer) {
        let (true, Some(view)) = (self.lot.is_some(), self.view.as_mut()) else {
            return;
        };
        view.storey = storey;
        self.storey_shown = Some(storey);
        self.veil_storeys();
        let (Some(lot), Some(view)) = (self.lot.as_mut(), self.view.as_mut()) else {
            return;
        };
        if let Some(street) = &self.street {
            street.borrow_mut().show_lot(lot, storey >= 0.0);
        }
        if let (Some(c), Some(items), Some(content)) =
            (&mut self.contents, &self.items, &self.content)
        {
            c.set_items(lot, items, content, view);
        }
        // (Of the world the lot was made of.)
        if let Some(world) = self.build.world() {
            let dug = dig_rect(&world, view.plot, storey, self.content.as_deref());
            lot.set_dig(dug, storey < 0.0);
            if let Some(plants) = &mut self.plants {
                plants.dig(lot, dug);
            }
            let dark = house::dark(&world, view.plot, storey).1;
            lot.set_rooms(
                &renderer.gpu,
                Some(&lot_rooms(&world, view.plot, storey)),
                dark,
            );
            if let (Some(state), Some(content)) = (&mut self.lamps, &self.content) {
                state.placed = lot_lamps(&world, view.plot, storey, content, &view.closed);
                state.levels.set_dimmed(state.placed.dimmed.clone());
                state.order.clear();
                // (The glows again: a storey down to the basement or up from it lights them by day or not.)
                state.night = None;
                state.dirty = true;
            }
        }
        self.build.set_view(view.clone());
        if self.lot_handed {
            self.hide_lot(renderer);
        }
        renderer.gate.scene_changed();
    }

    /// The lot in view's own drawing out of sight (`lot_handed`: the street draws that lot as any other): its house and
    /// garden, its things, its share of the street, its rooms and lights.
    fn hide_lot(&mut self, renderer: &mut Renderer) {
        let Some(lot) = self.lot.as_mut() else { return };
        for &(placement, _) in &self.storeys {
            lot.set_veiled(placement, true);
        }
        if let Some(street) = &self.street {
            street.borrow_mut().show_lot(lot, false);
        }
        if let Some(c) = &self.contents {
            c.set_storey(lot, f64::NEG_INFINITY);
        }
        lot.set_rooms(&renderer.gpu, None, None);
        if let Some(state) = &mut self.lamps {
            state.placed = LotLamps::none();
            state.levels.set_dimmed(HashSet::new());
            state.order.clear();
            state.night = None;
            state.dirty = true;
        }
        renderer.gate.scene_changed();
    }

    /// The parts of the building on `plot` the session's rule keeps closed now (`mayOpenNow(plot, false)`: the
    /// home's flat opens, the place under it not unless visited); none without a game.
    fn closed_now(
        &self,
        world: &World,
        plot: [f64; 4],
    ) -> Vec<client_scene::flat_lids::ClosedPart> {
        self.game.as_ref().map_or_else(Vec::new, |g| {
            closed_parts(world, plot, &|p| g.session.may_open_now(p, false))
        })
    }

    /// The lids at the walls' height: with the walls cut away or down on the cut walls' stub,
    /// with them up at the top of their storey (those under the storey in view just under their floor, so none shows
    /// through it).
    fn place_lids(
        lot: &mut Lot,
        (lids, at): (&[(usize, f64)], &mut LidsAt),
        storey: Option<f64>,
        whole: bool,
        low: bool,
    ) {
        let Some(storey) = storey else {
            return;
        };
        let upto = if whole && storey >= 0.0 {
            house::ROOF
        } else {
            storey
        };
        if lids.is_empty() || *at == Some((low, upto)) {
            return;
        }
        *at = Some((low, upto));
        for &(placement, k) in lids {
            let y = if low {
                f64::from(client_render::rooms::WALL_STUB) - WALL_HEIGHT
            } else if k == upto {
                0.0
            } else {
                -client_scene::flat_lids::LID_THICK - 0.02
            };
            let mut m = IDENTITY.map(|v| v as f32);
            m[13] = y as f32;
            lot.set_placement(placement, &m);
        }
    }

    /// The house's storeys and their things out of sight but the storey shown and those under it, or with the house
    /// drawn whole (`whole`) every storey from the ground up and its roofs, the things in its rooms out of sight.
    fn veil_storeys(&mut self) {
        let (Some(lot), Some(storey)) = (self.lot.as_mut(), self.storey_shown) else {
            return;
        };
        let upto = if self.whole && storey >= 0.0 {
            house::ROOF
        } else {
            storey
        };
        for &(placement, k) in &self.storeys {
            lot.set_veiled(placement, !storey_shown(k, upto));
        }
        if self.roof_up && upto != house::ROOF {
            for &(placement, k) in &self.roofs {
                lot.set_veiled(placement, !storey_shown(k, storey));
            }
        }
        if let Some(c) = &mut self.contents {
            c.whole = self.whole && storey >= 0.0;
            c.set_storey(lot, upto);
        }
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

    /// Starts the fetches and the game; `wake` asks for a frame when something arrives.
    pub fn start(
        url: &str,
        port: &web_sys::MessagePort,
        wake: Rc<dyn Fn()>,
        setup: (client_base::settings::Settings, client_game::persist::Saves),
        link: &client_web::worker::Link,
    ) -> LotView {
        Self::start_with(url, port, wake, setup, link, None)
    }

    /// `start`, with `save` (a stored save's text and where it is from: Continue's, Load game's; or a New game's town
    /// file) in the bench save's place.
    pub fn start_with(
        url: &str,
        port: &web_sys::MessagePort,
        wake: Rc<dyn Fn()>,
        setup: (client_base::settings::Settings, client_game::persist::Saves),
        link: &client_web::worker::Link,
        save: Option<(Begin, Option<Opened>)>,
    ) -> LotView {
        let loading = Rc::new(RefCell::new(Loading::default()));
        let stored = setup.1.clone();
        let (into, page, port, woken) =
            (loading.clone(), url.to_string(), port.clone(), wake.clone());
        let gallery = Gallery::of(url);
        let only_assets = gallery.is_some();
        let previews_page = cfg!(feature = "dev") && param(url, "dev") == Some("previews");
        let look = look(url);
        // Every game page, the bench's too, draws the Shading setting (owner, 2026-11-30); `?look=` still wins.
        let shading = match look {
            Some(look) => look,
            None if gallery.is_some() => Shading::Classic,
            None => setup.0.shading,
        };
        wasm_bindgen_futures::spawn_local(async move {
            let got = match save {
                // (A previews page reads the content alone: no game.)
                _ if previews_page => {
                    let got = content(&page).await;
                    let mut l = into.borrow_mut();
                    match got {
                        Ok(c) => {
                            l.content = Content::new(&c)
                                .map_err(|e| l.error = Some(e.to_string()))
                                .ok()
                        }
                        Err(why) => l.error = Some(why),
                    }
                    Err(String::new())
                }
                _ if only_assets => Err(String::new()),
                Some((save, from)) => content(&page).await.map(|c| (c, save, from)),
                None => game(&page, &stored)
                    .await
                    .map(|(c, save, from)| (c, Begin::Save(save), from)),
            };
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok((content, save, opened)) => {
                        l.opened = opened;
                        l.content = Content::new(&content)
                            .map_err(|e| l.error = Some(e.to_string()))
                            .ok();
                        l.windows = serde_json::from_str::<Value>(&content)
                            .ok()
                            .and_then(|v| serde_json::from_value(v["windowStyles"].clone()).ok())
                            .unwrap_or_default();
                        let source = match &save {
                            Begin::Save(save) => Source::Save(save),
                            Begin::Lot { lot, seed } => Source::Lot { lot, seed: *seed },
                        };
                        l.content_text = Some(content.as_str().into());
                        l.bridge = Some(SimBridge::start(
                            port,
                            &content,
                            source,
                            // (Paused until the session shows the game: `Session::reveal`.)
                            Some(0.0),
                            woken.clone(),
                        ));
                    }
                    Err(why) if !why.is_empty() => l.error = Some(why),
                    Err(_) => {}
                }
            }
            woken();
            let got = assets(&page).await;
            let sky_url = got.as_ref().ok().and_then(sky_url);
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok(a) => l.assets = Some(a),
                    Err(why) => l.error = Some(why),
                }
            }
            woken();
            // (After the manifests: the lot's own fetches go first; it draws without reflections until this.)
            if let Some(url) = sky_url {
                into.borrow_mut().sky_due = true;
                let got = sky(&url).await;
                let mut l = into.borrow_mut();
                l.sky_due = false;
                match got {
                    Ok(file) => l.sky = Some(file),
                    Err(why) => l.error = Some(format!("{url}: {why}")),
                }
                drop(l);
                woken();
            }
        });
        let frames = Frames::asking(wake.clone());
        LotView {
            story: Story::default(),
            loading,
            wake: wake.clone(),
            viewed: false,
            viewing: None,
            started_viewing: None,
            world: None,
            storeys: Vec::new(),
            storey_shown: None,
            gates_at: 0.0,
            doors: Vec::new(),
            ridge: (Vec::new(), None),
            lids: Vec::new(),
            lids_at: None,
            roofs: Vec::new(),
            roof_up: false,
            doors_heard: Vec::new(),
            whole: false,
            garden: Rc::default(),
            builds: Builds::default(),
            frames,
            pacing: Rc::default(),
            next: None,
            sims_due: None,
            sims_running: false,
            assets: None,
            looks: None,
            roam: Roam::new(),
            finder: PlotFinder::default(),
            watch: Watch::default(),
            shadow: ShadowFollow::default(),
            stream: false,
            focus_asked: None,
            focus_switches: Vec::new(),
            datum: Datum::default(),
            light: LightSteps::default(),
            speed: 1.0,
            sim_frozen: false,
            town_people: Vec::new(),
            build_ms: (0.0, 0, 0.0, 0.0),
            patched_things: 0,
            building: false,
            street: None,
            street_cut: None,
            weekday: 0.0,
            stream_flag: param(url, "stream") == Some("1"),
            stream_rank: stream_rank::StreamRank::default(),
            no_street: cfg!(feature = "bench") && param(url, "street") == Some("0"),
            street_ms: (0.0, 0),
            lot: None,
            ground: None,
            plants: None,
            water: None,
            haze: LandHaze::default(),
            painter: None,
            town: (0.0, 0.0),
            town_lots: None,
            cars: Default::default(),
            signals: Default::default(),
            signal_draw: Default::default(),
            signals_written: false,
            signals_of: None,
            birds: None,
            birds_for: None,
            cars_of: None,
            stand_due: false,
            standin: cfg!(feature = "bench") && param(url, "standin") == Some("1"),
            nowater: cfg!(feature = "bench") && param(url, "nowater") == Some("1"),
            lamps: None,
            lamps_off: None,
            contents: None,
            life: None,
            items: None,
            #[cfg(feature = "bench")]
            previews: previews::Previews::asked(url, shading),
            sky: None,
            pictures: RefCell::default(),
            faces: RefCell::default(),
            save_picture: save_picture::SavePicture::default(),
            content: None,
            view: None,
            centre: [0.0; 3],
            street_eye: None,
            town_centre: [0.0; 3],
            play: PlayCamera::new(),
            menus: None,
            still: false,
            stage: None,
            settling: false,
            last: f64::NAN,
            minute: 12.0 * 60.0,
            now: None,
            reported: false,
            begun: client_web::worker::now(),
            streaming: None,
            shading,
            hidden: false,
            build: build_mode::BuildMode::new(url),
            game: None,
            early: Vec::new(),
            remade: 0,
            relay: false,
            relaying: None,
            lot_handed: false,
            stage_lots: Vec::new(),
            stage_base: None,
            relot: false,
            stage_draft: None,
            drafted: false,
            stage_sim: None,
            stage_last: None,
            drawn_again: (false, 0, 0.0),
            setup: play::Setup {
                page: url.to_string(),
                settings: setup.0,
                saves: setup.1,
                link: link.clone(),
                wake,
            },
            // (Only a bench build has bench pages: the flags' reader stays out of the release.)
            #[cfg(feature = "bench")]
            bench_speed: client_logic::bench_flags::bench(
                url.split_once('?').map_or("", |(_, q)| q),
            )
            .filter(|_| param(url, "bench").is_some())
            .map(|b| b.speed),
            #[cfg(not(feature = "bench"))]
            bench_speed: None,
            bench_build: cfg!(feature = "bench")
                && param(url, "bench").is_some()
                && param(url, "cam") == Some("build"),
            glided: false,
            cut: None,
            mix: if cfg!(feature = "bench") {
                param(url, "lightmix").and_then(client_render::units::light_mix)
            } else {
                None
            },
            reduced_motion: false,
            wind: if url.split(['?', '&', '#']).any(|p| p == "still") {
                0.0
            } else {
                1.0
            },
            daylight: param(url, "daylight").and_then(|d| d.parse().ok()),
            gallery,
            #[cfg(feature = "dev")]
            running: None,
            #[cfg(feature = "dev")]
            words: None,
            pose: None,
            lit: (0, 0),
            #[cfg(feature = "bench")]
            said: String::new(),
            #[cfg(feature = "bench")]
            sun_draws: 0,
            #[cfg(feature = "bench")]
            grass: None,
        }
    }

    /// The player's input to the orbit (`OrbitControls.attach`'s listeners): drags turn and pan, the wheel and keys
    /// zoom, turn and pan, a blur lets go.
    pub fn event(&mut self, event: &Input) {
        if self.hidden
            && matches!(
                event,
                Input::Pointer { .. } | Input::Wheel { .. } | Input::Key { .. }
            )
        {
            return;
        }
        if let Input::Visible(false) = event {
            self.save_picture.give_up();
        }
        self.play_event(event);
        let o = &mut self.play.orbit;
        match event {
            Input::Pointer {
                kind,
                x,
                y,
                button,
                mods,
                id,
                ..
            } => match kind {
                _ if {
                    self.build.event(event, &self.play.camera);
                    false
                } => {}
                PointerKind::Down => {
                    o.pointer_down(*id, i32::from(*button), mods & CTRL != 0, *x, *y);
                }
                PointerKind::Move => o.pointer_move(*id, *x, *y),
                _ => {
                    o.pointer_up(*id);
                }
            },
            Input::Wheel { dy, delta_mode, .. } => o.wheel_event(*dy, *delta_mode == 1),
            Input::Key {
                down,
                code,
                mods,
                editable: false,
                ..
            } => o.key_event(
                key_code(code),
                mods & CTRL != 0,
                mods & ALT != 0,
                mods & META != 0,
                *down,
            ),
            Input::Focus(false) => o.blur(),
            _ => self.build.event(event, &self.play.camera),
        }
    }

    /// The frame before the renderer's: the game synced, the lot made once its world and the pipelines are in,
    /// the camera and the light worked out; the scene marked changed when they changed. `held`: the bench's held
    /// pose and hour. Whether another frame is wanted.
    pub fn frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        held: (Option<&Value>, Option<f64>),
        link: &client_web::worker::Link,
    ) -> bool {
        // (A frame passed: a build waiting for its turn goes on after this one.)
        self.frames.drawn();
        let loading = self.loading.clone();
        let mut l = loading.borrow_mut();
        let layers = self.frame_settings(&mut l, renderer);
        let (more, moved) = if self.gallery.is_some() {
            self.gallery_loading(&mut l, layers);
            (false, false)
        } else {
            let Some(more_moved) = self.sim_frame(&mut l, now, renderer, layers) else {
                return false;
            };
            more_moved
        };
        // Made on the GPU once the session's pipelines are (none is made in play).
        if let (Some(pipes), true) = (pipelines, l.scene.is_some()) {
            if pipes.1.ready() {
                self.make_lot(&mut l, pipes, now, renderer, layers);
            } else {
                // (The set fills on its own; look again next frame.)
                drop(l);
                return true;
            }
        }
        drop(l);
        if self.lot.is_none() || self.hidden {
            return more;
        }
        // The session's share of the frame (before the camera's: what it asks of the camera is in this picture).
        let playing = self.play_frame(now, renderer);
        self.storey_frame(renderer);
        let pictures = self.pictures_frame(now, renderer, pipelines);
        let (w, h, _) = renderer.render_size();
        let dt = if self.last.is_finite() {
            (now - self.last).clamp(0.0, 250.0)
        } else {
            0.0
        };
        self.last = now;
        let (camera, fog) = self.camera(held.0, dt, (w, h));
        if std::mem::take(&mut self.glided) {
            self.play_glided();
        }
        let real = (renderer.gpu.hooks.now)();
        if self.gallery.is_none()
            && let Some(world) = self.world.clone()
            && self.roam_frame(&world, now, real, f64::from(w) / f64::from(h.max(1)))
        {
            renderer.gate.scene_changed();
        }
        self.focus_frame(real);
        // The hour's light in steps of the clock (`world::lighting`); the bench's hour at once.
        let minute = self.light_minute(held.1, now, renderer);
        // (Spread work's slices this frame: the covered ones while the stage's town is made behind its panel.)
        let (stream_slice, cards_slice, upload) = (
            self.slice(STREAM_SLICE_MS),
            self.slice(0.0),
            self.upload_bytes(),
        );
        let lot = self.lot.as_mut().expect("made");
        // (A dev page's things moving: another frame.)
        #[cfg(feature = "dev")]
        let dev_moved = (self.running.as_mut())
            .is_some_and(|running| running.tick(lot, &renderer.gpu, &camera, h, dt));
        #[cfg(feature = "dev")]
        if dev_moved {
            renderer.gate.scene_changed();
        }
        #[cfg(not(feature = "dev"))]
        let dev_moved = false;
        // The bench's walls (`__bench.pose` `walls`), else the game's default: cut away.
        let mirror_cam = held
            .0
            .and_then(|v| v["cam"].as_str())
            .is_some_and(|c| c.starts_with("mirror"));
        let walls = match held.0.and_then(|v| v["walls"].as_str()) {
            // (The mirror camera has the walls up, since the cutaway drops the glass's wall.)
            _ if mirror_cam => WallMode::Up,
            _ if self.whole => WallMode::Up,
            Some("up") => WallMode::Up,
            Some("down") => WallMode::Down,
            // (The session's: W, Build mode, the director.)
            _ => self.game.as_ref().map_or(WallMode::Cutaway, |g| g.walls),
        };
        Self::place_lids(
            lot,
            (&self.lids, &mut self.lids_at),
            self.storey_shown,
            self.whole,
            walls != WallMode::Up,
        );
        let light = Light {
            minute,
            shading: self.shading,
            diag: renderer.diag,
            fog: Some(fog),
            walls,
            page: self.gallery.is_some(),
        };
        // Things on the walls go with them: all with walls down, in cutaway those
        // on the walls that drop.
        let cut = (
            client_render::rooms::cut_bits(walls, camera.eye, camera.target),
            walls == WallMode::Down,
        );
        if self.cut != Some(cut)
            && let Some(c) = &mut self.contents
        {
            self.cut = Some(cut);
            c.objects.cut_wall_items(cut.0, cut.1, None);
            c.apply(lot);
        }
        self.street_frame(
            renderer,
            &camera,
            &light,
            cut,
            (now, dt),
            (stream_slice, upload),
        );
        let weather = self.world_fx_frame(&camera, &light);
        let base_wind = self.wind;
        let reduced = self.reduced_motion;
        let lot = self.lot.as_mut().expect("made");
        lot.set_weather(weather);
        if !reduced {
            lot.wind = (f64::from(base_wind)
                * (1.0 + 0.45 * weather.rain + 0.15 * weather.overcast))
                as f32;
        }
        // Build mode's overlays move (the thing in hand, effects): frames keep coming.
        let animating = self.build.frame(
            &renderer.gpu,
            lot,
            &camera,
            light.minute,
            dt,
            renderer.shown_ms(),
        );
        // (A camera still moving, the orbit's inertia, or things moving: another frame.)
        let moving = moved
            || animating
            || dev_moved
            || self.now.as_ref().is_some_and(|(c, ..)| *c != camera);
        self.lamps_frame(renderer, &light, now);
        self.lamp_shadows_frame(renderer, &camera, dt, now);
        let lot = self.lot.as_mut().expect("made");
        // The sky's dome moved out with the town view's far plane.
        lot.sky_reach = client_render::units::sky_reach(camera.far, self.town.0 as f32);
        // The ground's levels by the camera's target, the town's map by the town view's blend.
        self.ground_frame(renderer, pipelines, &camera, (w, h));
        let lot = self.lot.as_mut().expect("made");
        // (The menus' town holds its clouds' shadows still.)
        lot.outdoor_draws.held = self.menus.as_ref().is_some_and(|m| m.on);
        // (Its garden paths and paving laid flat: `ChunkPlan::flat_ground`.)
        lot.menus = lot.outdoor_draws.held;
        // The plants' squares by the camera's target, all the woods in the town view.
        self.plants_frame(renderer, &camera, cards_slice);
        let lot = self.lot.as_mut().expect("made");
        if !lot.same(&camera, &light, (w, h)) {
            renderer.gate.scene_changed();
        }
        lot.plan(&mut renderer.budget, &light);
        self.now = Some((camera, light, (w, h)));
        if !self.reported {
            self.reported = true;
            crate::debug::span("session: start → shown", self.begun, || None);
            link.to_shell(&client_web::worker::ToShell::Shown);
        }
        // (A bench build says what the lot drew in the page's title, which the dev pages' shots wait on; not while
        // a `?bench=` page measures.)
        #[cfg(feature = "bench")]
        self.bench_title(renderer, &camera, &light, link);
        moving || playing || pictures
    }

    /// The storey in view shown, and the house stood whole or its roofs put up as the camera asks.
    fn storey_frame(&mut self, renderer: &mut Renderer) {
        // The storey the session has in view, on a lot just made and when it changes.
        if let Some(storey) = self.world.as_ref().map(|w| self.storey(w))
            && self.storey_shown != Some(storey)
        {
            self.show_storey(storey, renderer);
        }
        // From the town view (past `TOWN_FROM`) the house in view stands whole, its walls up and its roof on, like the
        // houses round it, the things in its rooms out of sight.
        let whole = self.town.1 > TOWN_FROM;
        // (The roofs over the storeys in view with the walls up, the camera past `ROOF_MIN_DISTANCE` or a walker's eyes
        // under it.)
        let roof_up = (self.town.1 > ROOF_MIN_DISTANCE || self.play.walking())
            && self.game.as_ref().is_some_and(|g| g.walls == WallMode::Up);
        if whole != self.whole || roof_up != self.roof_up {
            (self.whole, self.roof_up) = (whole, roof_up);
            self.veil_storeys();
            renderer.gate.scene_changed();
        }
    }

    /// A focus switch's times taken once its lot is drawn and its residents are in.
    fn focus_frame(&mut self, real: f64) {
        // A focus switch: its lot is drawn once the lot on screen is the one asked for and nothing is being built
        // (built, or still there: the camera came back to it); whole once the lot's residents are in too
        // (`focusSwitches`: the last 100).
        if let Some((_, at, drawn @ None)) = &mut self.focus_asked
            && !self.builds.busy()
            && self.viewing == self.view.as_ref().map(|v| v.plot)
        {
            *drawn = Some(real - *at);
        }
        if let Some((_, at, Some(drawn))) = self.focus_asked
            && self.life.as_ref().is_none_or(residents::Life::ready)
        {
            self.focus_asked = None;
            self.focus_switches.push([drawn, real - at]);
            if self.focus_switches.len() > 100 {
                self.focus_switches.remove(0);
            }
        }
    }

    /// What the lot drew, said in the page's title.
    #[cfg(feature = "bench")]
    fn bench_title(
        &mut self,
        renderer: &Renderer,
        camera: &Camera,
        light: &Light,
        link: &client_web::worker::Link,
    ) {
        let lot = self.lot.as_mut().expect("made");
        if !crate::bench::measuring() {
            let m = &lot.mirrors;
            // (The sun map's draws as last drawn: most frames draw nothing of it.)
            let (still, moving) = lot.sun.draws;
            if still + moving > 0 {
                self.sun_draws = still + moving;
            }
            let sun = &lot.sun.policy.draws;
            // (The grass's vertex work: counted now and then, not in every frame.)
            if self.grass.is_none() || renderer.stats.frames.is_multiple_of(120) {
                self.grass = lot.lawn.as_ref().and_then(|l| l.census()).map(|c| {
                    serde_json::json!({ "patches": c.patches, "bunches": c.bunches, "vertices": c.vertices,
                        "indices": c.indices, "before": c.before, "bytes": lot.lawn.as_ref().map(|l| l.bytes()) })
                });
            }
            let said = serde_json::json!({ "lot": { "draws": [lot.draws.0, self.sun_draws], "grass": self.grass,
                "sun": [sun.whole, sun.moving],
                "mirrors": { "glasses": m.count(), "live": m.live(), "spot": m.spot(), "reflections": m.reflections, "draws": m.draws,
                "bytes": m.bytes() }, "bytes": [lot.bytes.0,
                lot.bytes.1, lot.bytes.2], "missing": lot.missing, "minute": light.minute, "frames": renderer.stats.frames,
                "lamps": [self.lit.0, self.lit.1],
                "lampShadows": lot.lamp.as_ref().map(|s| [s.casting() as u32, s.redraws, s.last_draws]),
                "eye": camera.eye, "near": camera.near, "far": camera.far },
                "residents": self.life.as_ref().zip(lot.residents.as_ref()).map(|(l, r)| serde_json::json!({
                    "drawn": l.drawn, "parts": r.stats.drawn, "jobs": r.stats.jobs, "skinned": r.stats.skinned,
                    "bytes": r.bytes() })),
                "previews": self.previews.as_ref().map(previews::Previews::report),
                "build": { "calls": self.build.calls, "picked": self.build.picked, "target": camera.target },
                "world": { "built": self.builds.counts.built, "patched": self.builds.counts.patched,
                    "patchedThings": self.patched_things,
                    "sims": self.builds.counts.sims, "superseded": self.builds.counts.superseded,
                    "busy": self.builds.busy(), "view": self.viewing, "focusSwitches": self.focus_switches,
                    "buildMs": [self.build_ms.0, self.build_ms.2, self.build_ms.3], "turns": self.build_ms.1,
                    "lights": self.light.updates, "watch": self.watch.rect, "chunks": self.roam.chunks.len(),
                    "datum": self.datum.value() },
                "street": self.street.as_ref().map(|s| { let houses = s.borrow().houses(); let s = s.borrow().stats(); serde_json::json!({
                    "chunks": s.chunks, "houses": houses, "groups": s.groups, "joined": s.joined, "far": s.far, "streamed": s.streamed,
                    "dataMB": s.data_mb, "planned": s.planned, "planMs": s.plan_ms, "uploadLast": s.upload_last,
                    "uploadMost": s.upload_most, "swaps": s.swaps, "panesWritten": s.panes_written, "uploadMs": s.upload_ms, "farMs": s.far_ms, "shareMs": s.share_ms,
                    "frameMs": self.street_ms.0, "framesOver8": self.street_ms.1, "side": lot.side_stats(), "sideMs": lot.side_ms }) }) })
            .to_string();
            if said != self.said {
                link.to_shell(&client_web::worker::ToShell::Title(said.clone()));
                self.said = said;
            }
        }
    }

    /// The roaming camera's share of the frame, the camera posed: the chunks round it and the lot it
    /// settled on (asked of the simulation: its world comes with the lot's meshes and is built, `world::ladder`),
    /// the simulation's full-detail area, the sun map's square. `now`: the frame's clock, `real`: the thread's
    /// (ms). Whether what is drawn changed.
    fn roam_frame(&mut self, world: &Rc<World>, now: f64, real: f64, aspect: f64) -> bool {
        let o = &self.play.orbit;
        let cam = StreamCamera {
            x: o.target.x,
            z: o.target.z,
            radius: o.radius,
            alpha: o.alpha,
            fov_h: 2.0 * ((self.play.camera.lens().fov / 2.0).tan() * aspect).atan(),
        };
        let (finder, viewing, home) = (&mut self.finder, self.viewing, home(world));
        let session = &mut self.game;
        let mut asked = None;
        let changed = self.roam.update(
            &cam,
            now,
            &mut |x, z, reach| finder.find(&world.plots, x, z, reach),
            &mut |p| {
                let rect = [p.x, p.z, p.w, p.d];
                // Which lots open is the session's rule: the home, a lot one of the household is on, one looked
                // inside (`Session::focus_lot`); without a session the home.
                let open = match session.as_mut() {
                    Some(g) => g.session.focus_lot(p.id),
                    None => Some(rect) == home,
                };
                if !open {
                    return false;
                }
                if Some(rect) != viewing {
                    asked = Some((p.id, rect));
                }
                true
            },
        );
        let l = self.loading.borrow();
        let bridge = l.bridge.as_ref();
        if let (Some((id, [x, z, w, d])), Some(bridge)) = (asked, bridge) {
            self.viewing = Some([x, z, w, d]);
            bridge.set_view(Some([x, z, x + w, z + d]));
            self.focus_asked = Some((id, real, None));
        }
        // The simulation's full-detail area: the chunks streamed in (a big world's; else the view's as ever).
        if self.stream
            && (changed || self.watch.left_chunk(cam.x, cam.z))
            && let Some(rect) = self.watch.report(
                &self.roam.chunks,
                cam.x,
                cam.z,
                world.width,
                world.storey_depth.unwrap_or(world.depth),
            )
        {
            if let Some(bridge) = bridge {
                bridge.set_watch(Some(rect));
            }
            if let Some(life) = &mut self.life {
                life.set_detail(Some(rect));
            }
        }
        // The files still to stream ranked by the lot in view and the chunks round the camera (in every world, as
        // the chunks change).
        if (changed || !self.stream_rank.ranked)
            && self.game.is_some()
            && let (Some(assets), Some(content), Some(rect)) = (
                &self.assets,
                &self.content,
                chunks_rect(&self.roam.chunks, world),
            )
        {
            self.stream_rank
                .rank(world, (assets, content), self.viewing, rect);
        }
        // The sun's map follows the camera off the lot, and comes back with it.
        let view = self.view.as_ref().map(|v| {
            let [x, z, w, d] = v.plot;
            ViewRect { x, z, w, d }
        });
        let square = if self.menus.as_ref().is_some_and(|m| m.on) {
            // (The menus' town: the map round what the camera sees.)
            let c = &self.play.camera;
            let (eye, target) = c.drawn();
            self.shadow
                .overview(eye, target, (c.near(), c.far()), c.lens().fov, aspect)
        } else {
            self.shadow.follow(
                view.as_ref(),
                (cam.x, cam.z),
                cam.radius,
                self.datum.drawn(),
                None,
            )
        };
        match (&mut self.lot, square) {
            (Some(lot), Some(square)) => {
                lot.sun.set_square(square);
                true
            }
            _ => false,
        }
    }

    /// The camera after `dt` ms: the bench's held pose (its path at `at` seconds), else
    /// the player's; with the haze it gives the frame (density, where it begins).
    fn camera(&mut self, held: Option<&Value>, dt: f64, (w, h): (u32, u32)) -> (Camera, [f32; 2]) {
        if let Some((alpha, beta, radius, target, fov, near)) = self.pose {
            // The pages' camera: a 0.8 rad lens from 0.1 m (a dev page's own lens).
            let eye = [
                target[0] + radius * alpha.cos() * beta.sin(),
                target[1] + radius * beta.cos(),
                target[2] + radius * alpha.sin() * beta.sin(),
            ];
            let camera = Camera {
                eye: eye.map(|x| x as f32),
                target: target.map(|x| x as f32),
                fov,
                near,
                far: 2000.0,
            };
            return (camera, [0.0, 0.0]);
        }
        // (The residents as the camera follows them, and the land's heights.)
        let lower = self.drawn_lower();
        let land = self.ground.as_ref().map(|g| (&g.layout, lower));
        let play = &mut self.play;
        let folk = play::Folk::of(self.life.as_ref(), self.world.as_deref(), land);
        play.update(dt / 1000.0, &folk);
        self.glided |= play.frame(dt, &folk);
        let spot = self.lot.as_ref().and_then(|l| l.mirrors.spot());
        if let (Some(v), Some((g, n))) = (
            held,
            spot.filter(|_| {
                held.is_some_and(|v| v["cam"].as_str().is_some_and(|c| c.starts_with("mirror")))
            }),
        ) {
            // The bench's mirror camera: in front of the glass (α along its normal), swinging round it (`mirror`) or
            // held in the swing's middle (`mirror-still`), aiming past it.
            let (distance, radius, beta, turn, swing, period) = MIRROR_PATH;
            let t = v["at"].as_f64().unwrap_or(0.0);
            let swung = if v["cam"] == "mirror" {
                swing * (2.0 * PI * t / period).sin()
            } else {
                0.0
            };
            let alpha = n[2].atan2(n[0]) + turn + swung;
            let (k, s) = (distance - radius, beta.sin());
            play.set_pose(&CameraPose {
                alpha,
                beta,
                radius,
                target: [
                    g[0] + k * alpha.cos() * s,
                    g[1] + k * beta.cos(),
                    g[2] + k * alpha.sin() * s,
                ],
            });
        } else if let (Some(v), Some(world)) = (held.filter(|v| v["cam"] == "roam"), &self.world) {
            // The bench's roaming camera: the camera's target along a loop over the town at 12 m/s, from the home lot's
            // side, looking the way it goes; it stops 2 s every 8 s, so the lot under it becomes the focus.
            let (speed, radius, beta, inset, every, hold) = ROAM;
            let t = v["at"].as_f64().unwrap_or(0.0);
            let moving = (t / every).floor() * (every - hold) + (t % every).min(every - hold);
            let (cx, cz) = (world.width / 2.0, world.depth / 2.0);
            let a = (world.width / 2.0 - inset).max(20.0);
            let c = (world.depth / 2.0 - inset).max(20.0);
            let from = self.centre;
            let start = ((from[2] - cz) / c).atan2((from[0] - cx) / a);
            let th = start + (speed * moving) / ((a + c) / 2.0);
            let (hx, hz) = (-a * th.sin(), c * th.cos());
            play.set_pose(&CameraPose {
                alpha: (-hz).atan2(-hx),
                beta,
                radius,
                target: [cx + a * th.cos(), 0.0, cz + c * th.sin()],
            });
        } else if let Some(v) = held {
            let t = v["at"].as_f64().unwrap_or(0.0);
            let o = &v["orbit"];
            let c = self.centre;
            // The bench's camera: across the street from the home's entry; the town view held over the home or the
            // main town's centre (`zoom`: out and back in once a period, by the same share each second); else the
            // orbit's path round the home.
            let (alpha, beta, radius, target) = match (v["cam"].as_str(), self.street_eye) {
                (Some("street"), Some((alpha, target))) => (alpha, STREET.1, STREET.0, target),
                (Some(cam @ ("over" | "zoom")), _) => {
                    let out = 1.0 - (1.0 - 2.0 * (t % ZOOM_PERIOD) / ZOOM_PERIOD).abs();
                    let (near, home) =
                        (DEFAULT_ORBIT.radius, cam == "zoom" || v["over"] != "centre");
                    (
                        START_ALPHA,
                        DEFAULT_ORBIT.beta,
                        if cam == "zoom" {
                            near * (TOWN_MAX / near).powf(out)
                        } else {
                            TOWN_FULL
                        },
                        if home { c } else { self.town_centre },
                    )
                }
                (cam, _) => {
                    let (r, b, period) = if cam == Some("wide") {
                        WIDE_PATH
                    } else {
                        ORBIT_PATH
                    };
                    let (tx, tz) = (
                        o["tx"].as_f64().unwrap_or(0.0),
                        o["tz"].as_f64().unwrap_or(0.0),
                    );
                    // (`townCentre=1`: round the main town's centre, the town view's.)
                    let c = if o["town"] == true {
                        self.town_centre
                    } else {
                        c
                    };
                    (
                        START_ALPHA + 2.0 * PI * t / period,
                        b,
                        r,
                        [c[0] + tx, c[1], c[2] + tz],
                    )
                }
            };
            play.set_pose(&CameraPose {
                alpha: v["alpha"].as_f64().unwrap_or(alpha),
                beta: o["beta"].as_f64().unwrap_or(beta),
                radius: o["radius"].as_f64().unwrap_or(radius),
                target,
            });
        }
        let (fw, fh) = (f64::from(w), f64::from(h.max(1)));
        // `cam=town`: the menus' town, framed by the overview's rig (`showTown`).
        let town = held.is_some_and(|v| v["cam"] == "town") || self.still || self.stage.is_some();
        let f = match (town, &self.world) {
            (true, Some(world)) => {
                let menus = self.menus.get_or_insert_with(|| {
                    if self.still {
                        let look = client_game::menu::TownLook::of_world(world);
                        let shot = client_game::menu::base_shot(
                            &client_game::menu::Shot::Menu,
                            &look,
                            (fw, fh),
                            0.0,
                        );
                        overview::rig_on(world, LENS.fov, shot)
                    } else {
                        overview::rig(world, LENS.fov)
                    }
                });
                menus.on = true;
                let rig = &mut menus.rig;
                rig.set_viewport(fw, fh);
                // (Over the land's own heights, as `showTown` gives the rig its landscape's heights: a close shot's
                // target on the land under it, the camera clear of the hills.)
                let land = self.ground.as_ref().map(|g| &g.layout);
                let height = |x: f64, z: f64| land.map_or(0.0, |l| l.height_at(x, z));
                let ground: Option<&dyn Fn(f64, f64) -> f64> = land.map(|_| &height as _);
                rig.frame_on((dt / 1000.0).min(0.1), fw / fh, ground);
                // (The menus' town is at datum 0; the street and the land here are drawn the focus lot's pad lower: the
                // camera with them.)
                let pad = self.street.as_ref().and_then(|s| s.borrow().pad());
                let mut pose = rig.camera.clone();
                pose.target.y -= pad.unwrap_or(0.0);
                play.apply_menus(&pose, overview::reach(world), fw, fh, &NoWorld)
            }
            _ => {
                if let Some(m) = &mut self.menus {
                    m.on = false;
                }
                play.apply(fw, fh, &folk)
            }
        };
        let cam = &play.camera;
        let (eye, target) = cam.drawn();
        let radius = (0..3)
            .map(|k| (eye[k] - target[k]).powi(2))
            .sum::<f64>()
            .sqrt();
        self.town = (f.blend, radius);
        let camera = Camera {
            eye: eye.map(|x| x as f32),
            target: target.map(|x| x as f32),
            fov: cam.lens().fov as f32,
            near: cam.near() as f32,
            far: cam.far() as f32,
        };
        (camera, [f.fog as f32, f.fog_from as f32])
    }

    /// A frame's slice (ms) for work spread over frames: `normal`, or the covered one while the stage's town is made
    /// behind its panel (`settling`: no frame of it is seen, only the panel's).
    fn slice(&self, normal: f64) -> f64 {
        if self.settling {
            client_render::world::jobs::COVERED_SLICE_MS
        } else {
            normal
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
