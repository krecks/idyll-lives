//! `?gallery=1` and the dev pages: the models in a grid, their poses and clips.

use super::*;

/// `?gallery=1`: the dev gallery's models in a grid (its flags: `keys`, `cols`, `gap`, `ground=0`,
/// `alpha`, `beta`, `radius`, `target`), under the dev pages' stage light (`lot::page_lighting`), Classic unless
/// `look=soft`. In a `dev` build the
/// models' names (`labels=0`: none) and residents for scale (`scale=adult|child|all`). Not here: the game camera
/// (`camera=game`), far versions (`far`). `still` stops the wind (and the residents after their first second),
/// `daylight=` sets the leaves' daylight.
#[derive(Clone)]
pub(super) struct Gallery {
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
    pub(super) page: Option<crate::dev::Page>,
}

/// An orbit: alpha, beta, radius, target; the lens's field of view and near plane.
pub(super) type Pose = (f64, f64, f64, [f64; 3], f32, f32);

impl Gallery {
    pub(super) fn of(url: &str) -> Option<Gallery> {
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
pub(super) async fn gallery(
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
pub(super) async fn dev_page(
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
