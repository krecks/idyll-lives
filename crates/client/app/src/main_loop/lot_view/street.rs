//! The street round the viewed lot in the lot view (the glue to `client_render::street`): the town laid out and planned
//! for the lot being built, its slots the scene's first, its models' files fetched and made templates of the lot, all
//! with turns; drawn into the lot once it is made (`client_render::street::Street::attach`), and between builds
//! streamed in round the roaming camera in a big world (or with `?stream=1`).

use super::{Assets, bytes, house};
use super::{LotView, TOWN_FADE, town_chunks};
use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::protocol_world::WorldStructure;
use client_game::bridge::World;
use client_render::assets::model;
use client_render::frame::Renderer;
use client_render::lot::{Camera, Light, Scene};
use client_render::street::{LOT_HEDGE, Source, Street};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::house::{HouseLooks, HousePlanner};
use client_scene::look::LOOK;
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

/// What the street asks of the manifests and the content: the models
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

/// The street takes `world` on in place (New game's stage's edited town), lot `plot` in view: laid out again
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

impl LotView {
    /// The street's frame: its cutaway, far versions, lights and streaming, its town view, birds, cars and lights.
    pub(super) fn street_frame(
        &mut self,
        renderer: &mut Renderer,
        camera: &Camera,
        light: &Light,
        cut: (u32, bool, bool),
        (now, dt): (f64, f64),
        (stream_slice, upload): (f64, usize),
    ) {
        let lot = self.lot.as_mut().expect("made");
        if let Some(street) = self.street.clone() {
            let began = (renderer.gpu.hooks.now)();
            let mut s = street.borrow_mut();
            if self.street_cut != Some(cut) {
                self.street_cut = Some(cut);
                s.cut_lot(lot, cut.0, cut.1, cut.2);
                renderer.gate.scene_changed();
            }
            let o = &self.play.orbit.target;
            // (The eye's rule out of the town view only: `street::FAR_EYE`.)
            let eye = (self.town.0 <= 0.0).then(|| camera.eye.map(f64::from));
            let mut changed = s.frame(lot, o.x, o.z, eye);
            // (A group's mesh all in view is drawn whole, any other square by square: P2-FAR.)
            changed |= s.join(lot);
            let mut lit = Lighting::default();
            lighting_at(light.minute, &LOOK, &mut lit);
            // (The traffic lights' lit lenses by the lamps' level, `signals.setNight`.)
            self.signals.set_night(lit.lamps);
            let glow = client_scene::model_parts_b::hex_color(&LOOK.window_glow)
                .map(|c| c.max(0.0).powf(2.2));
            changed |= s.set_light(
                lot,
                &renderer.gpu,
                lit.lamps,
                glow,
                light.minute,
                self.weekday,
                now,
            );
            if self.stream && !self.builds.busy() {
                // (The menus' town draws every lot dressed: the whole town.)
                let menus = self.menus.as_ref().is_some_and(|m| m.on);
                s.set_chunks((!menus).then_some(self.roam.chunks.as_slice()));
                // (Planned in the roaming slice, uploaded within the frame's byte budget: no frame waits on it.)
                let clock = renderer.gpu.hooks.now;
                let until = clock() + stream_slice;
                let material = |key: &str| -> Option<MaterialEntry> {
                    serde_json::from_value(self.assets.as_ref()?.entries.get(key)?.clone()).ok()
                };
                let planned = s.plan(&material, &clock, &mut || clock() < until);
                if planned {
                    renderer.gate.scene_changed();
                }
                let streamed = s.stream(lot, &renderer.gpu, upload);
                changed |= streamed;
                if self.drawn_again.0 && !planned && !streamed {
                    self.drawn_again = (false, self.drawn_again.1 + 1, client_web::worker::now());
                }
                // (A burst of streaming, from the first frame that planned or uploaded to the first that did neither.)
                match (planned || streamed, self.streaming) {
                    (true, None) => self.streaming = Some(client_web::worker::now()),
                    (false, Some(began)) => {
                        self.streaming = None;
                        crate::debug::span("street: stream", began, || None);
                    }
                    _ => {}
                }
            } else if self.builds.busy() {
                // (A build planned the street for its lot: the groups that changed go up hidden meanwhile, so the
                // lot it makes only swaps them in.)
                s.prepare(lot, &renderer.gpu, upload);
            }
            // The town view by its blend (nothing at 0: the play camera draws
            // as it always has): the street's far LOD hidden and its small things from the full view, the contact
            // shading faded out, the far lots' houses (those of the chunks not streamed in) fading in, lit by the hour.
            {
                let (drawn, blend, datum) = self.town_draws(&mut s, renderer, now);
                changed |= drawn;
                // (The menus' town has no movers.)
                let menus = self.menus.as_ref().is_some_and(|m| m.on);
                changed |= self.birds_frame(&mut s, renderer, camera, dt, menus);
                changed |= self.town_houses(
                    &mut s,
                    renderer,
                    light,
                    (lit.lamps, glow),
                    (blend, datum),
                    menus,
                );
            }
            if changed {
                renderer.gate.scene_changed();
            }
            let ms = (renderer.gpu.hooks.now)() - began;
            self.street_ms = (
                self.street_ms.0.max(ms),
                self.street_ms.1 + u32::from(ms > 8.0),
            );
        }
    }

    /// The town view's street draws and its cars and traffic lights; whether they changed, the blend and the datum.
    fn town_draws(
        &mut self,
        s: &mut Street,
        renderer: &mut Renderer,
        now: f64,
    ) -> (bool, f64, f64) {
        let lot = self.lot.as_mut().expect("made");
        let mut changed = false;
        let diag = renderer.diag;
        let blend = if diag.has("notown") { 0.0 } else { self.town.0 };
        s.set_town_view(blend > 0.0);
        changed |= s.set_small_hidden(lot, &renderer.gpu, blend >= 1.0);
        lot.post.contact_share = 1.0 - blend;
        let datum = s.pad().unwrap_or(0.0);
        let land = self.ground.as_ref().map(|g| &g.layout);
        let ground = |x: f64, z: f64| land.map_or(0.0, |l| l.height_at(x, z));
        // The cars near, and those past the near drawing the town view's movers.
        changed |= self
            .cars
            .draw(lot, &renderer.gpu, s.plain_slot(), &ground, datum, now);
        // The traffic lights, their meshes up once the street has the model (`signal_draw`).
        {
            use client_render::signal_draw::{SIGNAL_MODEL, signal_parts};
            if !self.signal_draw.ready()
                && self.signals.count() > 0
                && let Some(assets) = &self.assets
                && let Some(entry) = assets
                    .entries
                    .get(SIGNAL_MODEL)
                    .and_then(|e| serde_json::from_value::<ModelEntryX>(e.clone()).ok())
                && let Some(meshes) = s.model_meshes(lot, &renderer.gpu, SIGNAL_MODEL)
                && let Some(file) = assets.files.borrow().get(SIGNAL_MODEL)
            {
                let material = |key: &str| -> Option<MaterialEntry> {
                    serde_json::from_value(assets.entries.get(key)?.clone()).ok()
                };
                let parts = signal_parts(&entry, file, &material, s.plain_slot());
                self.signals
                    .set_model(!meshes.1.is_empty(), parts[3].is_some());
                self.signal_draw
                    .set_meshes(lot, &renderer.gpu, meshes, &parts);
            }
            changed |= self.signal_draw.draw(
                lot,
                &renderer.gpu,
                &self.signals,
                std::mem::take(&mut self.signals_written),
                &ground,
                datum,
                renderer.quality.settings.street_shadows,
            );
        }
        (changed, blend, datum)
    }

    /// The town view's movers and far lots' houses, faded in by its blend; whether they changed.
    fn town_houses(
        &mut self,
        s: &mut Street,
        renderer: &Renderer,
        light: &Light,
        (lamps, glow): (f64, [f64; 3]),
        (blend, datum): (f64, f64),
        menus: bool,
    ) -> bool {
        use client_scene::street::town_buildings::lot_building;
        let lot = self.lot.as_mut().expect("made");
        let diag = renderer.diag;
        let land = self.ground.as_ref().map(|g| &g.layout);
        let ground = |x: f64, z: f64| land.map_or(0.0, |l| l.height_at(x, z));
        let mut changed = false;
        let movers: Vec<client_render::town_view::Mover> = if blend > 0.0 && !menus {
            use client_render::town_view::{Mover, MoverKind};
            self.cars
                .poses
                .cars
                .iter()
                .filter(|c| c.shown != 0 && !c.near)
                .map(|c| Mover {
                    kind: if c.taxi {
                        MoverKind::Taxi
                    } else {
                        MoverKind::Car
                    },
                    x: c.x,
                    y: ground(c.x, c.z),
                    z: c.z,
                    yaw: c.yaw,
                    colour: client_scene::model_parts_b::hex_color(c.paint_hex()),
                })
                .chain(
                    self.town_people
                        .iter()
                        .flat_map(|(x, z, yaw, body, rides)| {
                            // (A rider sits 0.55 m up on a bike of its own.)
                            let y = ground(*x, *z);
                            let at = |kind, y, colour| Mover {
                                kind,
                                x: *x,
                                y,
                                z: *z,
                                yaw: *yaw,
                                colour,
                            };
                            let lift = if *rides { 0.55 } else { 0.0 };
                            let body = client_scene::model_parts_b::hex_color(body);
                            [
                                Some(at(MoverKind::Person, y + lift, body)),
                                rides.then(|| at(MoverKind::Bike, y, [0.22, 0.22, 0.24])),
                            ]
                            .into_iter()
                            .flatten()
                        }),
                )
                .collect()
        } else {
            Vec::new()
        };
        let fade = if diag.has("notownbuildings") {
            0.0
        } else {
            (blend / TOWN_FADE).min(1.0)
        };
        if let Some(town) = &mut lot.town {
            town.set_fade(fade, client_render::town_view::night_glow(lamps, glow));
            if blend > 0.0 {
                town.set_time(light.minute, self.weekday);
                let houses = s.town_houses();
                let chunks = town_chunks(self.stream && !menus, &self.roam);
                if self
                    .town_lots
                    .as_ref()
                    .is_none_or(|(h, c)| !Rc::ptr_eq(h, &houses) || *c != chunks)
                {
                    town.set_lots(
                        houses
                            .iter()
                            .filter(|h| !s.chunk_drawn(h.chunk))
                            .flat_map(|h| lot_building(h, &ground, false))
                            .collect(),
                    );
                    self.town_lots = Some((houses, chunks));
                    changed = true;
                }
            }
            town.frame(
                &renderer.gpu,
                &movers,
                1.0 + client_render::town_view::MOVER_GROW * blend,
                datum,
            );
        }
        changed
    }
}
