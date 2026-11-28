//! The M0 scene (RUST-PLAN.md 8.1, R-05): the village save's home lot, lit by the game's clock in the Soft look,
//! until the session (G-10) plays a game. The content and the save are fetched and the game started in the sim
//! worker (A-03's bridge); once it runs, the home plot is the view, and the first world with its meshes is built
//! into the lot: the simulation's floors and walls, the things on the plot from their model files and finishes
//! (`client_render::lot`). The camera orbits the plot (drag, wheel), or takes the bench's held pose and hour.
//!
//! `?bench=<scene>` takes that bench save (`bench/<scene>.json.gz`), else `village`. The models and finishes come
//! from `../assets/` (`manifest.json` and its packs); the compressed copies (models, the GPU-ready maps) from
//! `optimized.json` beside it, or at `?opt=<url>` (the dev server serves only sources: `cargo assets`' output is
//! served from elsewhere then). A model without a file is left out, a map without a GPU-ready copy drawn white.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::lens::{BETA_LIMITS, DEFAULT_ORBIT, LENS, RADIUS_LIMITS, WALL_HEIGHT};
use client_base::protocol_build::ObjectPlacement;
use client_base::render_types::Shading;
use client_base::storeys::{StoreyLayout, object_centre, storey_of_row};
use client_base::url::Url;
use client_game::bridge::{SimBridge, Source, Status, World, merge_content};
use client_render::assets::{ktx2, model};
use client_render::frame::{Frame, Renderer};
use client_render::gpu::instances::flags;
use client_render::lot::{Camera, Light, Lot, Scene, Surface, mat};
use client_render::pipelines::{Layouts, Set};
use client_scene::math::{compose, quat_yaw_pitch_roll};
use client_scene::model_entry::{ModelEntryX, placement_variation};
use client_web::events::{Input, PointerKind};
use client_web::fetch::{fetch_bytes, fetch_text, gunzip};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::rc::Rc;

/// The bench's camera paths (`debug/bench.ts` `PATHS`): radius, tilt, seconds a turn.
const ORBIT_PATH: (f64, f64, f64) = (24.0, 0.9, 40.0);
const WIDE_PATH: (f64, f64, f64) = (80.0, 0.95, 90.0);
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
    /// The player's orbit (alpha, beta, radius) and the drag under way.
    orbit: (f64, f64, f64),
    drag: Option<(f64, f64)>,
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
    // The walls cut away (the low walls) are what is seen; the full walls cast the sun's shadow.
    sim(
        "material.floor",
        &meshes.floors,
        flags::SHOWN | flags::CASTS_SUN,
    );
    sim("material.wall", &meshes.walls_low, flags::SHOWN);
    sim("material.wall", &meshes.walls, flags::CASTS_SUN);
    let [x, z, w, d] = plot;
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
    let mut m = [0.0; 16];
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
        let v = placement_variation(vary, o.x, o.z);
        let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
        let yaw = o.rot * PI / 2.0 + o.turn.unwrap_or(0.0) * PI / 180.0 + v.turn;
        let q = quat_yaw_pitch_roll(yaw, 0.0, 0.0);
        compose(
            v.size,
            v.size,
            v.size,
            &q,
            cx,
            o.lift.unwrap_or(0.0),
            cz,
            &mut m,
        );
        scene.place(template, &m, flags::SHOWN | flags::CASTS_SUN);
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
            orbit: (
                DEFAULT_ORBIT.alpha,
                DEFAULT_ORBIT.beta,
                DEFAULT_ORBIT.radius,
            ),
            drag: None,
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

    /// The player's orbit: a left drag turns and tilts, the wheel zooms.
    pub fn event(&mut self, event: &Input) {
        match *event {
            Input::Pointer {
                kind: PointerKind::Down,
                x,
                y,
                button: 0,
                ..
            } => self.drag = Some((x, y)),
            Input::Pointer {
                kind: PointerKind::Move,
                x,
                y,
                buttons,
                ..
            } if buttons & 1 != 0 => {
                if let Some((x0, y0)) = self.drag.replace((x, y)) {
                    let (a, b, r) = self.orbit;
                    let b = (b - (y - y0) * 0.005).clamp(BETA_LIMITS[0], BETA_LIMITS[1]);
                    self.orbit = (a - (x - x0) * 0.005, b, r);
                }
            }
            Input::Pointer {
                kind: PointerKind::Up | PointerKind::Cancel,
                ..
            } => self.drag = None,
            Input::Wheel { dy, .. } => {
                let (a, b, r) = self.orbit;
                self.orbit = (
                    a,
                    b,
                    (r * (dy * 0.001).exp()).clamp(RADIUS_LIMITS[0], RADIUS_LIMITS[1]),
                );
            }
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
                let (scene, maps, centre, reach) = l.scene.take().expect("there");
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
        let Some(lot) = &self.lot else {
            return more;
        };
        let camera = self.camera(held.0);
        let light = Light {
            minute: held.1.map_or(self.minute, |h| h * 60.0),
            shading: self.shading,
            diag: renderer.diag,
            page: self.gallery.is_some(),
        };
        let (w, h, _) = renderer.render_size();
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
            let said = serde_json::json!({ "lot": { "draws": [lot.draws.0, lot.draws.1], "bytes": [lot.bytes.0,
                lot.bytes.1, lot.bytes.2], "missing": lot.missing, "minute": light.minute, "frames": renderer.stats.frames,
                "eye": camera.eye } })
            .to_string();
            if said != self.said {
                link.to_shell(&client_web::worker::ToShell::Title(said.clone()));
                self.said = said;
            }
        }
        false
    }

    /// The camera: the bench's held pose (its path at `at` seconds, `debug/bench.ts` `before`), else the player's.
    fn camera(&self, held: Option<&Value>) -> Camera {
        if let Some((alpha, beta, radius, target)) = self.pose {
            // The pages' camera: a 0.8 rad lens from 0.1 m.
            let eye = [
                target[0] + radius * alpha.cos() * beta.sin(),
                target[1] + radius * beta.cos(),
                target[2] + radius * alpha.sin() * beta.sin(),
            ];
            return Camera {
                eye: eye.map(|x| x as f32),
                target: target.map(|x| x as f32),
                fov: 0.8,
                near: 0.1,
                far: 2000.0,
            };
        }
        let (alpha, beta, radius, [tx, tz]) = match held {
            Some(v) => {
                let (r, b, period) = if v["cam"] == "wide" {
                    WIDE_PATH
                } else {
                    ORBIT_PATH
                };
                let t = v["at"].as_f64().unwrap_or(0.0);
                let o = &v["orbit"];
                (
                    v["alpha"]
                        .as_f64()
                        .unwrap_or(START_ALPHA + 2.0 * PI * t / period),
                    o["beta"].as_f64().unwrap_or(b),
                    o["radius"].as_f64().unwrap_or(r),
                    [
                        o["tx"].as_f64().unwrap_or(0.0),
                        o["tz"].as_f64().unwrap_or(0.0),
                    ],
                )
            }
            None => (self.orbit.0, self.orbit.1, self.orbit.2, [0.0; 2]),
        };
        let target = [self.centre[0] + tx, self.centre[1], self.centre[2] + tz];
        // The arc camera: target + radius × (cos α sin β, cos β, sin α sin β).
        let eye = [
            target[0] + radius * alpha.cos() * beta.sin(),
            target[1] + radius * beta.cos(),
            target[2] + radius * alpha.sin() * beta.sin(),
        ];
        Camera {
            eye: eye.map(|x| x as f32),
            target: target.map(|x| x as f32),
            fov: LENS.fov as f32,
            near: (radius * LENS.near_share).max(LENS.near) as f32,
            far: LENS.far as f32,
        }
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
