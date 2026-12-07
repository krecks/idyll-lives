//! The street round the viewed lot in the lot view (R-17's glue; `PlayCanvasRenderer.ts`'s `street.build` in
//! `buildWorld`): the town laid out and planned for the lot being built, its slots the scene's first, its models'
//! files fetched and made templates of the lot, all with turns; drawn into the lot once it is made
//! (`client_render::street::Street::attach`), and between builds streamed in round the roaming camera in a big world
//! (or with `?stream=1`, as today's `STREAM_FLAG`).

use super::{Assets, bytes, house};
use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::protocol_world::WorldStructure;
use client_game::bridge::World;
use client_render::assets::model;
use client_render::lot::Scene;
use client_render::street::{LOT_HEDGE, Source, Street};
use client_scene::house::{HouseLooks, HousePlanner};
use client_scene::model_entry::ModelEntryX;
use client_scene::street::{FOLIAGE, HEDGE, ObjectLook};
use std::cell::RefCell;
use std::rc::Rc;

/// The world as the street reads it: the house's copy (`house::structure`) with what the street needs beside it (the
/// fences, light poles, junctions, car parks, flats...).
pub(super) fn street_world(world: &World) -> WorldStructure {
    let mut w = house::structure(world);
    w.fences = world.fences.as_deref().cloned();
    w.staff = world.staff.as_deref().cloned();
    w.cars = world.cars.as_deref().cloned();
    w.pull_over_streets = world.pull_over_streets.as_deref().cloned();
    w.light_poles = world.light_poles.as_deref().cloned();
    w.taxi_bays = world.taxi_bays.as_deref().cloned();
    w.junctions = world.junctions.as_deref().cloned();
    w.parking = world.parking.as_deref().cloned();
    w.car_parks = world.car_parks.as_deref().cloned();
    w.flats = world.flats.as_deref().cloned();
    w
}

/// What the street asks of the manifests and the content (`PlayCanvasRenderer.ts`'s `StreetOptions`): the models
/// there are and their `vary`, the things on other lots as their models (the rides too, for now: `look`).
fn source(assets: Rc<Assets>, content: Rc<Content>, looks: HouseLooks) -> Source {
    let has = {
        let a = assets.clone();
        move |key: &str| a.entries.contains_key(key)
    };
    let vary = {
        let a = assets.clone();
        move |key: &str| {
            a.entries
                .get(key)
                .and_then(|e| e["vary"].as_f64())
                .unwrap_or(0.0)
        }
    };
    let fence_styles = content.fence_styles.clone();
    let look = move |def: &str| -> Option<ObjectLook> {
        // (Not the bikes and e-scooters: they go off with their riders, `rides.rs`.)
        if super::rides::rides(&content, def) {
            return None;
        }
        let d = content.object(def)?;
        let model = if d.model.is_empty() {
            format!("model.{def}")
        } else {
            d.model.clone()
        };
        let (w, h) = d.footprint.unwrap_or((1.0, 1.0));
        Some(ObjectLook {
            model,
            footprint: [w, h],
            stand_in: client_scene::model_entry::stand_in_of(&content, Some(d)),
        })
    };
    let mut planner = HousePlanner::new();
    planner.set_looks(looks);
    Source {
        has: Box::new(has),
        vary: Box::new(vary),
        look: Box::new(look),
        fence_styles,
        planner,
    }
}

/// The street for the lot being built (`plot` of `world` in view): laid out (again only for another layout), its
/// chunks planned, its slots taken as `scene`'s first (the scene has none yet), its models' files fetched and their
/// templates made (near, and far where the street draws a far version), a turn given whenever `pace` says the slice
/// is spent (`spent`). None: stopped for a newer lot.
#[allow(clippy::too_many_arguments)]
pub(super) async fn build(
    street: &RefCell<Street>,
    world: &World,
    plot: [f64; 4],
    content: &Rc<Content>,
    assets: &Rc<Assets>,
    looks: &HouseLooks,
    scene: &mut Scene,
    spent: &dyn Fn() -> bool,
    pace: &impl AsyncFn() -> bool,
) -> Option<()> {
    let began = client_web::worker::now();
    let material = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    let focus = world
        .plots
        .iter()
        .find(|p| [p.x, p.z, p.w, p.d] == plot)
        .map_or(client_scene::street::NO_FOCUS, |p| p.id);
    {
        let mut s = street.borrow_mut();
        s.new_build();
        let (a, c, l) = (assets.clone(), content.clone(), looks.clone());
        s.set_world(Rc::new(street_world(world)), focus, move || source(a, c, l));
    }
    if pace().await {
        return None;
    }
    let clock = || js_sys::Date::now();
    while street
        .borrow_mut()
        .plan(&material, &clock, &mut || !spent())
    {
        if pace().await {
            return None;
        }
    }
    let (lod, keys) = {
        let s = street.borrow();
        s.register(scene);
        let mut keys: Vec<String> = s.models();
        // (The traffic lights' model with the street's, the first time a world has junctions: `signal_draw`.)
        if world.junctions.as_ref().is_some_and(|j| !j.is_empty()) {
            keys.push(client_render::signal_draw::SIGNAL_MODEL.to_string());
        }
        // (And the garden birds' five parts each: `birds::PART_KEY`.)
        keys.extend(client_scene::birds::bird_models());
        keys.retain(|k| !s.has_model(k) && !s.has_model(&super::birds::part_key(k, 0)));
        (s.options().lod, keys)
    };
    // The models' files the street has not made yet (a far version beside the full one where it draws one), each
    // fetched once; their parts made in this scene (its first slots the street's), then taken out of it.
    crate::debug::span("street: plan", began, || {
        Some(format!("{} models to make", keys.len()))
    });
    let models = client_web::worker::now();
    let templates = scene.templates.len();
    let mirrors = scene.mirrors.len();
    // (Every file not read yet fetched and read at once first: a lot seen for the first time, a street of new models.)
    let entries: Vec<(String, ModelEntryX)> = keys
        .into_iter()
        .filter_map(|key| {
            let e = assets.entries.get(&key)?;
            Some((key, serde_json::from_value(e.clone()).ok()?))
        })
        .collect();
    super::read_files(
        assets,
        entries.iter().flat_map(|(key, entry)| {
            let far = (!key.starts_with("model.bird."))
                .then(|| Some((format!("{key}|far"), entry.entry.far.clone()?)))
                .flatten();
            entry
                .entry
                .url
                .clone()
                .map(|u| (key.clone(), u))
                .into_iter()
                .chain(far)
        }),
    )
    .await;
    for (key, entry) in entries {
        let file_of = async |name: String, url: Option<String>| -> bool {
            if assets.files.borrow().contains_key(&name) {
                return true;
            }
            let Some(url) = url else {
                return false;
            };
            let copy = assets.copies.get(&url).cloned().unwrap_or(url);
            match bytes(&copy).await.and_then(|b| model::read(&b)) {
                Ok(file) => {
                    assets.files.borrow_mut().insert(name, file);
                    true
                }
                Err(why) => {
                    web_sys::console::warn_1(&format!("[client] street {name}: {why}").into());
                    false
                }
            }
        };
        let near = file_of(key.clone(), entry.entry.url.clone()).await;
        if key.starts_with("model.bird.") {
            if let (true, Some(file)) = (near, assets.files.borrow().get(&key)) {
                super::birds::make_parts(
                    &mut street.borrow_mut(),
                    scene,
                    &key,
                    &entry,
                    file,
                    &material,
                );
            }
            continue;
        }
        let far_key = format!("{key}|far");
        let far =
            entry.entry.far.is_some() && file_of(far_key.clone(), entry.entry.far.clone()).await;
        if pace().await {
            return None;
        }
        let files = assets.files.borrow();
        let mut make = |name: &str| {
            let t = scene.template(&entry, files.get(name)?, &material);
            Some(scene.templates[t].clone())
        };
        let far_parts = if far { make(&far_key) } else { None };
        if lod == 1
            && far_parts.is_some()
            && key == FOLIAGE[HEDGE]
            && let Some(full) = make(&key)
        {
            street.borrow_mut().set_model(LOT_HEDGE, full, None);
        }
        // (Low's far version everywhere: the full one only where there is none.)
        let (near_parts, far_parts) = match (lod, far_parts) {
            (1, Some(f)) => (Some(f), None),
            (_, f) => (if near { make(&key) } else { None }, f),
        };
        if let Some(n) = near_parts {
            street.borrow_mut().set_model(&key, n, far_parts);
        }
    }
    scene.templates.truncate(templates);
    scene.mirrors.truncate(mirrors);
    street.borrow_mut().adopt(scene);
    crate::debug::span("street: models", models, || None);
    Some(())
}

/// The street takes `world` on in place (New game's stage's edited town, U-07H), lot `plot` in view: laid out again
/// only for another layout; the chunks the edit changed are planned and uploaded by the frames' streaming.
pub(super) fn retake(
    street: &RefCell<Street>,
    world: &World,
    plot: Option<[f64; 4]>,
    (assets, content, looks): (&Rc<Assets>, &Rc<Content>, &HouseLooks),
    surface: Option<client_worldgen::built_surface::BuiltSurface<'static>>,
) {
    let focus = world
        .plots
        .iter()
        .find(|p| Some([p.x, p.z, p.w, p.d]) == plot)
        .map_or(client_scene::street::NO_FOCUS, |p| p.id);
    let (a, c, l) = (assets.clone(), content.clone(), looks.clone());
    street.borrow_mut().set_world_keeping(
        Rc::new(street_world(world)),
        focus,
        move || source(a, c, l),
        true,
        surface,
    );
}
