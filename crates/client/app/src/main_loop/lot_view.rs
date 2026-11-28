//! The M0 scene (RUST-PLAN.md 8.1, R-05): the village save's home lot, lit by the game's clock in the Soft look,
//! until the session (G-10) plays a game. The content and the save are fetched and the game started in the sim
//! worker (A-03's bridge); once it runs, the home plot is the view, and the first world with its meshes is built
//! into the lot: the simulation's floors and walls, the things on the plot from their model files and finishes
//! (`client_render::lot`). The camera is the game's (`client_scene::camera::PlayCamera`: the orbit's drags, wheel and
//! keys, the town view's planes and haze), or takes the bench's held pose and hour.
//!
//! `?bench=<scene>` takes that bench save (`bench/<scene>.json.gz`), else `village`. The models and finishes come
//! from `../assets/` (`manifest.json` and its packs); the compressed copies (models, the GPU-ready maps) from
//! `optimized.json` beside it, or at `?opt=<url>` (the dev server serves only sources: `cargo assets`' output is
//! served from elsewhere then). A model without a file is left out, a map without a GPU-ready copy drawn white.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::lens::{DEFAULT_ORBIT, LENS, WALL_HEIGHT};
use client_base::protocol_build::ObjectPlacement;
use client_base::protocol_build::{Axis, MeshArrays};
use client_base::protocol_town::WorldSize;
use client_base::render_types::{CameraPose, Shading, WallMode};
use client_base::storeys::{StoreyLayout, storey_of_row};
use client_base::url::Url;
use client_game::bridge::{SimBridge, Source, Status, World, merge_content};
use client_render::assets::{ktx2, model};
use client_render::frame::{Frame, Renderer};
use client_render::gpu::instances::flags;
use client_render::lot::{Camera, Light, Lot, Scene, Surface, mat};
use client_render::pipelines::{Layouts, Set};
use client_render::rooms::mark_rooms;
use client_scene::camera::play::key_code;
use client_scene::camera::{NoWorld, PlayCamera};
use client_scene::focus::PanWorld;
use client_scene::model_entry::ModelEntryX;
use client_web::events::{ALT, CTRL, Input, META, PointerKind};
use client_web::fetch::{fetch_bytes, fetch_text, gunzip};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::rc::Rc;

/// The bench's camera paths (`debug/bench.ts` `PATHS`): radius, tilt, seconds a turn.
const ORBIT_PATH: (f64, f64, f64) = (24.0, 0.9, 40.0);
const WIDE_PATH: (f64, f64, f64) = (80.0, 0.95, 90.0);
/// `bench.ts` `MIRROR_PATH`: the eye's distance from the glass, the orbit's radius and height angle, the turn from
/// straight in front, the swing either side of it and its period (s).
const MIRROR_PATH: (f64, f64, f64, f64, f64, f64) = (4.4, 6.0, 0.8, -0.4, 0.2, 20.0);
/// `benchTime.ts` `START_ALPHA`.
const START_ALPHA: f64 = -PI * 0.62;
/// The ground's stand-in reaches this far round the plot (m).
const GROUND: f32 = 400.0;
/// The stand-in ground's tone over `material.ground` (its grass map is grey: the land's colour tones it, as
/// `shared/roads.ts` `MEDIAN_GRASS` does an avenue's median).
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
pub fn asked(url: &str) -> bool {
    param(url, "probe").is_none()
}

/// The manifests' entries by key (later packs over earlier ones), every file named in them absolute; the compressed
/// copies' index (source URL -> copy URL; source URL -> GPU-ready map URL).
#[derive(Default)]
struct Assets {
    entries: HashMap<String, Value>,
    copies: HashMap<String, String>,
    maps: HashMap<String, String>,
}

/// A lot's scene, its maps' files, its middle and reach.
type Built = (Scene, Vec<(String, ktx2::Ktx2)>, [f32; 3], f32);

/// What comes from the network, filled by the tasks the lot starts.
#[derive(Default)]
struct Loading {
    bridge: Option<SimBridge>,
    content: Option<Content>,
    assets: Option<Assets>,
    /// The lot made of the first world with meshes, and its maps' files, waiting for the GPU.
    scene: Option<Built>,
    /// The gallery's camera, made with its scene.
    pose: Option<Pose>,
    error: Option<String>,
}

/// The M0 scene's state between frames.
pub struct LotView {
    loading: Rc<RefCell<Loading>>,
    wake: Rc<dyn Fn()>,
    viewed: bool,
    /// The newest world for the view with its meshes, until the lot is built of it.
    pending: Option<Rc<World>>,
    building: bool,
    lot: Option<Lot>,
    /// The plot's middle on the ground.
    centre: [f64; 3],
    /// The game's camera, and the time of the last frame (ms).
    play: PlayCamera,
    last: f64,
    minute: f64,
    /// What this frame draws: the camera and light (None: nothing to draw yet).
    now: Option<(Camera, Light, (u32, u32))>,
    reported: bool,
    /// `?gallery=1`: the gallery's models instead of the game, and its camera once laid out.
    gallery: Option<Gallery>,
    pose: Option<Pose>,
    /// Settings' Shading until the settings are read (S-10): Soft for the lot, Classic for the gallery; `?look=`.
    shading: Shading,
    #[cfg(feature = "bench")]
    said: String,
}

fn at(page: &str, path: &str) -> Result<String, String> {
    let base = Url::parse(page, None).ok_or("the page's address")?;
    Ok(Url::parse(path, Some(&base))
        .ok_or(format!("{path}: no address"))?
        .href())
}

async fn text(url: &str) -> Result<String, String> {
    fetch_text(url).await.map_err(|e| format!("{url}: {e}"))
}

async fn bytes(url: &str) -> Result<Vec<u8>, String> {
    fetch_bytes(url).await.map_err(|e| format!("{url}: {e}"))
}

/// The content, merged as the sim's own merge does, and the save's text.
async fn game(page: &str) -> Result<(String, String), String> {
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
    let content = merge_content(&named)?;
    let scene = param(page, "bench")
        .filter(|s| !s.is_empty())
        .unwrap_or("village");
    let mut save = bytes(&at(page, &format!("../bench/{scene}.json.gz"))?).await?;
    // (A server may have unpacked it already.)
    if save.starts_with(&[0x1f, 0x8b]) {
        save = gunzip(&save).await.map_err(|e| e.to_string())?;
    }
    Ok((content, String::from_utf8(save).map_err(|e| e.to_string())?))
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

/// The manifest at `url` and its packs, depth first, into `assets` (a later key over an earlier one).
async fn manifests(url: String, assets: &mut Assets) -> Result<(), String> {
    let mut stack = vec![url];
    let mut order = Vec::new();
    while let Some(url) = stack.pop() {
        let manifest: Value =
            serde_json::from_str(&text(&url).await?).map_err(|e| format!("{url}: {e}"))?;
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
        for (key, entry) in manifest["entries"].as_object().into_iter().flatten() {
            let mut entry = entry.clone();
            resolve(&mut entry, &base);
            assets.entries.insert(key.clone(), entry);
        }
    }
    Ok(())
}

/// The manifests and the compressed copies' index.
async fn assets(page: &str) -> Result<Assets, String> {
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

/// The home plot's tile rectangle (x, z, w, d).
fn home(world: &World) -> Option<[f64; 4]> {
    let plot = world.households.iter().find(|h| h.player)?.plot?;
    let p = world.plots.get(plot as usize)?;
    Some([p.x, p.z, p.w, p.d])
}

/// The things on the plot's ground storey.
fn on_plot<'a>(
    world: &'a World,
    [x, z, w, d]: [f64; 4],
) -> impl Iterator<Item = &'a ObjectPlacement> + 'a {
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    world.objects.iter().map(|o| o.as_ref()).filter(move |o| {
        let (cx, cz) = (o.x + o.w / 2.0, o.z + o.d / 2.0);
        storey_of_row(&layout, o.z) == 0.0 && cx >= x && cx <= x + w && cz >= z && cz <= z + d
    })
}

/// A manifest colour as a vertex colour.
fn colour(hex: &str) -> [u8; 4] {
    let [r, g, b] = client_scene::model_parts_b::hex_color(hex);
    [r, g, b, 1.0].map(|c| (c * 255.0).round() as u8)
}

/// The sim's full walls as a house mesh with a wall-cut stream (`Geo`'s `cut`: mask A, kind, mask B, sink), each
/// triangle its own three vertices, cut as `house.ts` cuts its walls: a wall on a grid line by the rooms on its two
/// sides (`edgeMask`), a corner where walls meet by both lines' walls (mask A the h walls', mask B the v walls'), what is
/// over an opening hidden, the rest clamped to the stub; a diagonal wall drops whichever way the camera looks. Walls off
/// the `plot` (a neighbour's, in the region the sim built) are kept whole, as today's neighbours' houses are.
/// shortcut: a stand-in for S-01's house meshes (no trims, frames or per-room faces; a merged run's face is cut by
/// the tile at its middle; diagonal tiles' halves not read); goes when the lot draws `house.rs`'s meshes.
fn cut_walls(
    walls: &MeshArrays,
    world: &World,
    [px, pz, pw, pd]: [f64; 4],
) -> (MeshArrays, Vec<[u8; 4]>) {
    const ALL: u8 = 15;
    const NEAR: f32 = 0.09;
    let w = world.width as i64;
    let room = |px: f64, pz: f64| {
        let (x, z) = (px.floor() as i64, pz.floor() as i64);
        x >= 0
            && z >= 0
            && x < w
            && world
                .rooms
                .get((z * w + x) as usize)
                .is_some_and(|r| *r != 0)
    };
    let edge_mask = |h: bool, x: f64, z: f64| -> u8 {
        if h {
            (if room(x + 0.5, z + 0.25) { 4 } else { 0 })
                | (if room(x + 0.5, z - 0.25) { 8 } else { 0 })
        } else {
            (if room(x + 0.25, z + 0.5) { 1 } else { 0 })
                | (if room(x - 0.25, z + 0.5) { 2 } else { 0 })
        }
    };
    let key = |a: Axis, x: f64, z: f64| (a == Axis::H, x as i64, z as i64);
    let openings: HashSet<_> = world
        .openings
        .iter()
        .map(|o| key(o.edge.axis, o.edge.x, o.edge.z))
        .collect();
    let edges: HashSet<_> = world
        .walls
        .iter()
        .map(|e| key(e.axis, e.x, e.z))
        .chain(openings.iter().copied())
        .collect();
    let wall = |h: bool, x: f64, z: f64| edges.contains(&(h, x as i64, z as i64));
    let opening = |h: bool, x: f64, z: f64| openings.contains(&(h, x as i64, z as i64));
    let mut out = MeshArrays {
        positions: Vec::with_capacity(walls.indices.len() * 3),
        normals: Vec::with_capacity(walls.indices.len() * 3),
        uvs: Vec::with_capacity(walls.indices.len() * 2),
        indices: (0..walls.indices.len() as u32).collect(),
    };
    let mut cuts = Vec::with_capacity(walls.indices.len());
    for t in walls.indices.as_chunks::<3>().0 {
        let p = |i: u32, k: usize| walls.positions[i as usize * 3 + k];
        let (mut lo, mut hi, mut mid) = ([f32::MAX; 3], [f32::MIN; 3], [0.0f32; 3]);
        for &i in t {
            for k in 0..3 {
                lo[k] = lo[k].min(p(i, k));
                hi[k] = hi[k].max(p(i, k));
                mid[k] += p(i, k) / 3.0;
            }
        }
        let (xl, zl) = (mid[0].round(), mid[2].round());
        let on = |l: f32, lo: f32, hi: f32| (lo - l).abs() <= NEAR && (hi - l).abs() <= NEAR;
        let (h, v) = (on(zl, lo[2], hi[2]), on(xl, lo[0], hi[0]));
        let (xl, zl) = (f64::from(xl), f64::from(zl));
        let and = |pairs: [(f64, f64); 2], h: bool| {
            pairs
                .into_iter()
                .filter(|&(x, z)| wall(h, x, z))
                .fold(ALL, |m, (x, z)| m & edge_mask(h, x, z))
        };
        let off = |m: f32, a: f64, len: f64| f64::from(m) < a - 0.1 || f64::from(m) > a + len + 0.1;
        let cut = match (h, v) {
            _ if off(mid[0], px, pw) || off(mid[2], pz, pd) => [0; 4],
            (true, true) => [
                and([(xl - 1.0, zl), (xl, zl)], true),
                1,
                and([(xl, zl - 1.0), (xl, zl)], false),
                0,
            ],
            (true, false) | (false, true) => {
                let (x, z) = if h {
                    (f64::from(mid[0]).floor(), zl)
                } else {
                    (xl, f64::from(mid[2]).floor())
                };
                let kind = if opening(h, x, z) && lo[1] >= client_render::rooms::WALL_STUB {
                    2
                } else {
                    1
                };
                [edge_mask(h, x, z), kind, ALL, 0]
            }
            (false, false) => [ALL, 1, ALL, 0],
        };
        for &i in t {
            let i = i as usize;
            out.positions
                .extend_from_slice(&walls.positions[i * 3..i * 3 + 3]);
            out.normals
                .extend_from_slice(walls.normals.get(i * 3..i * 3 + 3).unwrap_or(&[0.0; 3]));
            out.uvs
                .extend_from_slice(walls.uvs.get(i * 2..i * 2 + 2).unwrap_or(&[0.0; 2]));
            cuts.push(cut);
        }
    }
    (out, cuts)
}

/// The lot of `world`: fetches its model files and maps, builds its scene. (A thing whose file fails is left out.)
async fn build(
    world: Rc<World>,
    plot: [f64; 4],
    content: Rc<Content>,
    assets: Rc<Assets>,
    layers: bool,
) -> Result<Built, String> {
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
    let meshes = world.meshes.as_ref().ok_or("the world has no meshes")?;
    let mut sim = |key: &str, mesh, f| {
        let entry = or_white(key);
        // (The entry's colour is the slot's.)
        let slot = scene.surface(Surface::of(&entry, layers));
        if let Some(t) = scene.sim_mesh(mesh, slot, [255; 4]) {
            scene.place(t, &IDENTITY, f);
        }
    };
    sim(
        "material.floor",
        &meshes.floors,
        flags::SHOWN | flags::CASTS_SUN,
    );
    drop(sim);
    // The full walls, cut by the wall mode in view (H-03's cutaway); they cast whole.
    let (walls, cuts) = cut_walls(&meshes.walls, &world, plot);
    let entry = or_white("material.wall");
    let slot = scene.surface(Surface::of(&entry, layers));
    if let Some(t) = scene.house_mesh(&walls, slot, colour(&entry.color), cuts) {
        scene.place(t, &IDENTITY, flags::SHOWN | flags::CASTS_SUN);
    }
    let [x, z, w, d] = plot;
    // The rooms of the plot's ground storey (`lamps.ts` `markRooms`): rooms by day take their share of the sky.
    let tile = |v: f64| v.max(0.0) as u32;
    let diagonals = world.diagonals.as_deref().map_or(&[][..], |d| &d[..]);
    scene.rooms = Some(
        mark_rooms(
            (tile(world.width), tile(world.depth)),
            &world.rooms,
            diagonals,
            [tile(x), tile(z), tile(w), tile(d)],
            0,
            &[0],
        )
        .0,
    );
    let centre = [(x + w / 2.0) as f32, 0.0, (z + d / 2.0) as f32];
    let ground = or_white("material.ground");
    let slot = scene.surface(Surface::of(&ground, layers));
    let lawn = scene.ground(
        [centre[0], -0.02, centre[2]],
        [GROUND; 2],
        slot,
        colour(LAWN),
    );
    scene.place(lawn, &IDENTITY, flags::SHOWN);

    // One template a model; each thing a copy.
    let mut templates: HashMap<String, Option<usize>> = HashMap::new();
    for o in on_plot(&world, plot) {
        let def = content.object(&o.def);
        let key = def.map_or_else(|| format!("model.{}", o.def), |d| d.model.clone());
        if !templates.contains_key(&key) {
            let made = template(&mut scene, &assets, &key).await;
            templates.insert(key.clone(), made);
        }
        let Some(template) = templates[&key] else {
            continue;
        };
        let vary = assets
            .entries
            .get(&key)
            .and_then(|e| e["vary"].as_f64())
            .unwrap_or(0.0);
        // (The ground storey's rows: storey 0 from row 0.)
        let (m, _) = client_scene::objects::object_matrix(o, vary, 0.0, 0.0);
        scene.place(template, &m.map(f64::from), flags::SHOWN | flags::CASTS_SUN);
    }

    let maps = maps(&scene, &assets).await;
    let reach = ((w * w + d * d).sqrt() / 2.0 + WALL_HEIGHT) as f32;
    Ok((scene, maps, centre, reach))
}

/// The template of model `key` (its file fetched, its compressed copy where there is one); None without one.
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

/// The GPU-ready copies of the maps `scene` names.
async fn maps(scene: &Scene, assets: &Assets) -> Vec<(String, ktx2::Ktx2)> {
    let mut maps = Vec::new();
    for name in scene.maps() {
        let Some(copy) = assets.maps.get(&name) else {
            continue;
        };
        match bytes(copy).await.and_then(|b| ktx2::read(&b)) {
            Ok(file) => maps.push((name, file)),
            Err(why) => web_sys::console::warn_1(&format!("[client] {name}: {why}").into()),
        }
    }
    maps
}

/// `?gallery=1`: the dev gallery's models in a grid (`debug/gallery.ts`, its flags: `keys`, `cols`, `gap`, `ground=0`,
/// `alpha`, `beta`, `radius`, `target`), under the dev pages' stage light (`lot::page_lighting`), Classic unless
/// `look=soft`: what the TS gallery's pictures are compared with (`tools/bench/rs-gallery.mjs`). Not here: labels,
/// residents for scale (`scale`), the game camera (`camera=game`), far versions (`far`), the wind.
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
}

/// An orbit: alpha, beta, radius, target.
type Pose = (f64, f64, f64, [f64; 3]);

impl Gallery {
    fn of(url: &str) -> Option<Gallery> {
        param(url, "gallery")?;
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
        })
    }
}

/// The gallery's scene and the camera's pose, as `gallery.ts` lays them out.
async fn gallery(g: Gallery, assets: Rc<Assets>, layers: bool) -> Result<(Built, Pose), String> {
    let mut scene = Scene {
        layers,
        ..Scene::default()
    };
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
    let gap = g.gap.unwrap_or((widest + 1.0).max(1.5));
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
    let maps = maps(&scene, &assets).await;
    Ok((
        (scene, maps, centre, square as f32),
        (g.alpha, g.beta, radius, target),
    ))
}

impl LotView {
    /// Starts the fetches and the game; `wake` asks for a frame when something arrives.
    pub fn start(url: &str, port: &web_sys::MessagePort, wake: Rc<dyn Fn()>) -> LotView {
        let loading = Rc::new(RefCell::new(Loading::default()));
        let (into, page, port, woken) =
            (loading.clone(), url.to_string(), port.clone(), wake.clone());
        let gallery = Gallery::of(url);
        let only_assets = gallery.is_some();
        wasm_bindgen_futures::spawn_local(async move {
            let got = if only_assets {
                Err(String::new())
            } else {
                game(&page).await
            };
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok((content, save)) => {
                        l.content = Content::new(&content)
                            .map_err(|e| l.error = Some(e.to_string()))
                            .ok();
                        l.bridge = Some(SimBridge::start(
                            port,
                            &content,
                            Source::Save(&save),
                            Some(1.0),
                            woken.clone(),
                        ));
                    }
                    Err(why) if !why.is_empty() => l.error = Some(why),
                    Err(_) => {}
                }
            }
            woken();
            let got = assets(&page).await;
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok(a) => l.assets = Some(a),
                    Err(why) => l.error = Some(why),
                }
            }
            woken();
        });
        LotView {
            loading,
            wake,
            viewed: false,
            pending: None,
            building: false,
            lot: None,
            centre: [0.0; 3],
            play: PlayCamera::new(),
            last: f64::NAN,
            minute: 12.0 * 60.0,
            now: None,
            reported: false,
            shading: match param(url, "look") {
                Some("soft") => Shading::Soft,
                Some("classic") => Shading::Classic,
                _ if gallery.is_some() => Shading::Classic,
                _ => Shading::Soft,
            },
            gallery,
            pose: None,
            #[cfg(feature = "bench")]
            said: String::new(),
        }
    }

    /// The player's input to the orbit (`OrbitControls.attach`'s listeners): drags turn and pan, the wheel and keys
    /// zoom, turn and pan, a blur lets go.
    pub fn event(&mut self, event: &Input) {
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
            _ => {}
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
        let mut l = self.loading.borrow_mut();
        if let Some(why) = l.error.take() {
            web_sys::console::error_1(&format!("[client] the lot: {why}").into());
        }
        let layers = renderer.quality.settings.finish_layers && !renderer.diag.has("nolayers");
        let more = if let Some(g) = &self.gallery {
            // The gallery: its scene once the manifests are in.
            if !self.building
                && let Some(assets) = l.assets.take()
            {
                self.building = true;
                let (into, wake, g) = (self.loading.clone(), self.wake.clone(), g.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    let built = gallery(g, Rc::new(assets), layers).await;
                    let mut l = into.borrow_mut();
                    match built {
                        Ok((scene, pose)) => (l.scene, l.pose) = (Some(scene), Some(pose)),
                        Err(why) => l.error = Some(why),
                    }
                    drop(l);
                    wake();
                });
            }
            if let Some(pose) = l.pose.take() {
                self.pose = Some(pose);
            }
            false
        } else {
            let Some(bridge) = &l.bridge else {
                return false;
            };
            let delivery = bridge.sync(now);
            for why in delivery.errors.iter().chain(&delivery.fatal) {
                web_sys::console::warn_1(&format!("[client] sim: {why}").into());
            }
            if bridge.status() == Status::Running
                && !self.viewed
                && let Some(world) = bridge.world()
                && let Some([x, z, w, d]) = home(&world)
            {
                self.viewed = true;
                self.centre = [x + w / 2.0, 0.0, z + d / 2.0];
                // The camera roams the land (`buildWorld`): a big world's preset's far plane, the landscape's ring
                // (`landscapeRing`: 260 m round a world with a look, else 150). Framing the lot is the session's
                // (G-10): here the default orbit over the plot's middle, as M0 had it.
                let look = world.meta.as_ref().and_then(|m| m.world.as_ref());
                let big = look.and_then(|l| l.size) == Some(WorldSize::Big);
                let pan = PanWorld {
                    width: world.width,
                    depth: world.depth,
                    storey_depth: world.storey_depth,
                    world_size: big.then(|| "big".into()),
                };
                let far = if big {
                    renderer.quality.settings.open_world.far
                } else {
                    LENS.far
                };
                self.play
                    .set_world(&pan, if look.is_some() { 260.0 } else { 150.0 }, far);
                self.play.set_pose(&CameraPose {
                    alpha: DEFAULT_ORBIT.alpha,
                    beta: DEFAULT_ORBIT.beta,
                    radius: DEFAULT_ORBIT.radius,
                    target: self.centre,
                });
                bridge.set_view(Some([x, z, x + w, z + d]));
            }
            if let Some(minute) = bridge.frame(now, |f, layout| {
                f.curr.get(layout.header.minute as usize).copied()
            }) {
                self.minute = minute.map_or(self.minute, f64::from);
            }
            let more = bridge.alive() && self.lot.is_none();
            // (Worlds come only for the newest view: the first after `set_view` has the plot's meshes.)
            if let (true, Some(world)) =
                (self.viewed, delivery.world.filter(|w| w.meshes.is_some()))
            {
                self.pending = Some(world);
            }
            // The lot of that world, once the content and the manifests are in.
            if !self.building
                && l.content.is_some()
                && l.assets.is_some()
                && let Some(world) = self.pending.take()
                && let Some(plot) = home(&world)
                && let (Some(content), Some(assets)) = (l.content.take(), l.assets.take())
            {
                self.building = true;
                let (into, wake) = (self.loading.clone(), self.wake.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    let built = build(world, plot, Rc::new(content), Rc::new(assets), layers).await;
                    let mut l = into.borrow_mut();
                    match built {
                        Ok(scene) => l.scene = Some(scene),
                        Err(why) => l.error = Some(why),
                    }
                    drop(l);
                    wake();
                });
            }
            more
        };
        // Made on the GPU once the session's pipelines are (none is made in play).
        if let (Some((layouts, set)), true) = (pipelines, l.scene.is_some()) {
            if set.ready() {
                let (mut scene, maps, centre, reach) = l.scene.take().expect("there");
                scene.mirror_quality =
                    client_render::mirrors::Quality::of(&renderer.quality.settings, renderer.diag);
                let texels = (renderer.quality.settings.shadow_map_size as u32).clamp(1024, 4096);
                match Lot::new(
                    &renderer.gpu,
                    layouts,
                    set,
                    &scene,
                    &maps,
                    centre,
                    reach,
                    texels,
                ) {
                    Ok(lot) => {
                        web_sys::console::log_1(
                            &format!(
                                "[client] the lot: {} templates, {} copies, {} material slots, {} maps; GPU bytes {:?}",
                                scene.templates.len(),
                                scene.placed.len(),
                                scene.surfaces.len(),
                                maps.len(),
                                lot.bytes
                            )
                            .into(),
                        );
                        if !lot.missing.is_empty() {
                            web_sys::console::warn_1(
                                &format!("[client] maps drawn white: {:?}", lot.missing).into(),
                            );
                        }
                        self.lot = Some(lot);
                    }
                    Err(why) => {
                        web_sys::console::error_1(&format!("[client] the lot: {why}").into())
                    }
                }
            } else {
                // (The set fills on its own; look again next frame.)
                drop(l);
                return true;
            }
        }
        drop(l);
        if self.lot.is_none() {
            return more;
        }
        let (w, h, _) = renderer.render_size();
        let dt = if self.last.is_finite() {
            (now - self.last).clamp(0.0, 250.0)
        } else {
            0.0
        };
        self.last = now;
        let (camera, fog) = self.camera(held.0, dt, (w, h));
        let lot = self.lot.as_ref().expect("made");
        // The bench's walls (`__bench.pose` `walls`), else the game's default: cut away.
        let mirror_cam = held
            .0
            .and_then(|v| v["cam"].as_str())
            .is_some_and(|c| c.starts_with("mirror"));
        let walls = match held.0.and_then(|v| v["walls"].as_str()) {
            // (The mirror camera has the walls up, as `bench.ts` does: the cutaway drops the glass's wall.)
            _ if mirror_cam => WallMode::Up,
            Some("up") => WallMode::Up,
            Some("down") => WallMode::Down,
            _ => WallMode::Cutaway,
        };
        let light = Light {
            minute: held.1.map_or(self.minute, |h| h * 60.0),
            shading: self.shading,
            diag: renderer.diag,
            fog: Some(fog),
            walls,
            page: self.gallery.is_some(),
        };
        // (A camera still moving, the orbit's inertia: another frame.)
        let moving = self.now.as_ref().is_some_and(|(c, ..)| *c != camera);
        if !lot.same(&camera, &light, (w, h)) {
            renderer.gate.scene_changed();
        }
        self.now = Some((camera, light, (w, h)));
        if !self.reported {
            self.reported = true;
            link.to_shell(&client_web::worker::ToShell::Shown);
        }
        // (A bench build says what the lot drew in the page's title, for `tools/bench/rs-lot.mjs`.)
        #[cfg(feature = "bench")]
        {
            let m = &lot.mirrors;
            let said = serde_json::json!({ "lot": { "draws": [lot.draws.0, lot.draws.1],
                "mirrors": { "glasses": m.count(), "live": m.live(), "spot": m.spot(), "reflections": m.reflections, "draws": m.draws,
                "bytes": m.bytes() }, "bytes": [lot.bytes.0,
                lot.bytes.1, lot.bytes.2], "missing": lot.missing, "minute": light.minute, "frames": renderer.stats.frames,
                "eye": camera.eye, "near": camera.near, "far": camera.far } })
            .to_string();
            if said != self.said {
                link.to_shell(&client_web::worker::ToShell::Title(said.clone()));
                self.said = said;
            }
        }
        moving
    }

    /// The camera after `dt` ms: the bench's held pose (its path at `at` seconds, `debug/bench.ts` `before`), else
    /// the player's; with the haze it gives the frame (density, where it begins).
    fn camera(&mut self, held: Option<&Value>, dt: f64, (w, h): (u32, u32)) -> (Camera, [f32; 2]) {
        if let Some((alpha, beta, radius, target)) = self.pose {
            // The pages' camera: a 0.8 rad lens from 0.1 m.
            let eye = [
                target[0] + radius * alpha.cos() * beta.sin(),
                target[1] + radius * beta.cos(),
                target[2] + radius * alpha.sin() * beta.sin(),
            ];
            let camera = Camera {
                eye: eye.map(|x| x as f32),
                target: target.map(|x| x as f32),
                fov: 0.8,
                near: 0.1,
                far: 2000.0,
            };
            return (camera, [0.0, 0.0]);
        }
        let play = &mut self.play;
        play.update(dt / 1000.0, &NoWorld);
        play.frame(dt, &NoWorld);
        let spot = self.lot.as_ref().and_then(|l| l.mirrors.spot());
        if let (Some(v), Some((g, n))) = (
            held,
            spot.filter(|_| {
                held.is_some_and(|v| v["cam"].as_str().is_some_and(|c| c.starts_with("mirror")))
            }),
        ) {
            // `bench.ts`'s mirror camera: in front of the glass (α along its normal), swinging round it (`mirror`) or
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
        } else if let Some(v) = held {
            let (r, b, period) = if v["cam"] == "wide" {
                WIDE_PATH
            } else {
                ORBIT_PATH
            };
            let t = v["at"].as_f64().unwrap_or(0.0);
            let o = &v["orbit"];
            let c = self.centre;
            play.set_pose(&CameraPose {
                alpha: v["alpha"]
                    .as_f64()
                    .unwrap_or(START_ALPHA + 2.0 * PI * t / period),
                beta: o["beta"].as_f64().unwrap_or(b),
                radius: o["radius"].as_f64().unwrap_or(r),
                target: [
                    c[0] + o["tx"].as_f64().unwrap_or(0.0),
                    c[1],
                    c[2] + o["tz"].as_f64().unwrap_or(0.0),
                ],
            });
        }
        let f = play.apply(f64::from(w), f64::from(h.max(1)), &NoWorld);
        let cam = &play.camera;
        let (eye, target) = cam.drawn();
        let camera = Camera {
            eye: eye.map(|x| x as f32),
            target: target.map(|x| x as f32),
            fov: cam.lens().fov as f32,
            near: cam.near() as f32,
            far: cam.far() as f32,
        };
        (camera, [f.fog as f32, f.fog_from as f32])
    }

    /// Draws the lot into `frame`; false when there is nothing to draw yet.
    pub fn draw(&mut self, frame: &mut Frame) -> bool {
        match (&mut self.lot, &self.now) {
            (Some(lot), Some((camera, light, size))) => {
                lot.draw(frame, camera, light, *size);
                true
            }
            _ => false,
        }
    }
}
