//! The frame's game side: the loads taken on, the simulation synced and its snapshot posed, the worlds it brings
//! taken, the next build started.

#[cfg(feature = "dev")]
use super::dev_page;
use super::{
    Loading, LotView, MAPS_READ, NEIGHBOURS_EVERY_MS, build, build_mode, gallery, home, house,
    lot_lamps, opening_alpha, overview, patch, play, plot_view, residents, seen_of, street,
    town_centre,
};
use client_base::assets_types::MaterialEntry;
use client_base::lens::{DEFAULT_ORBIT, LENS};
use client_base::protocol_build::ObjectPlacement;
use client_base::protocol_town::WorldSize;
use client_base::render_types::{CameraPose, ViewRect};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{storey_of_row, storey_row};
use client_game::bridge::{Delivery, FrameState, SimBridge, Status, World};
use client_render::contents::PlotView;
use client_render::frame::Renderer;
use client_render::ground::paths::Painter;
use client_render::world::jobs::{Running, Turns};
use client_render::world::ladder::{Now, Step, Why, Work};
use client_scene::focus::{PanWorld, StreamCamera, pan_bounds};
use client_scene::model_entry::ModelEntryX;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
impl LotView {
    /// The loads' errors and sky taken on, reduced motion set, the ground maps' painter made; whether to draw layers.
    pub(super) fn frame_settings(&mut self, l: &mut Loading, renderer: &Renderer) -> bool {
        if let Some(why) = l.error.take() {
            web_sys::console::error_1(&format!("[client] the lot: {why}").into());
        }
        // (Kept for the lots made later and the preview studios.)
        if let Some(sky) = l.sky.take() {
            if let Some(lot) = &mut self.lot {
                lot.set_sky(&renderer.gpu, &sky);
            }
            self.sky = Some(Rc::new(sky));
        }
        // Reduce motion, each frame: the setting changes live.
        let still = self.reduced_motion;
        if let Some(lot) = &mut self.lot {
            lot.wind = if still { 0.0 } else { self.wind };
            lot.outdoor_draws.calm = still;
        }
        if let Some(c) = &mut self.contents {
            (c.objects.reduced_motion, c.objects.motion.reduced_motion) = (still, still);
        }
        if let Some(life) = &mut self.life {
            life.set_reduced_motion(still);
        }
        (self.play.reduced_motion, self.build.interact.reduced_motion) = (still, still);
        let layers = renderer.quality.settings.finish_layers && !renderer.diag.has("nolayers");
        if self.painter.is_none() && self.gallery.is_none() {
            // The ground maps' path renderer, made with the session's pipelines (none in a drawn frame).
            let (painter, fill) = Painter::start(&renderer.gpu);
            wasm_bindgen_futures::spawn_local(fill);
            self.painter = Some(painter);
        }
        layers
    }

    /// The gallery's loads: its scene started once the manifests are in, its camera and dev page parts taken.
    pub(super) fn gallery_loading(&mut self, l: &mut Loading, layers: bool) {
        if let Some(g) = &self.gallery {
            // The gallery: its scene once the manifests are in.
            // (The previews page reads the content and the manifests, as the game does.)
            if let Some(content) = l.content.take() {
                self.content = Some(Rc::new(content));
            }
            if !self.building
                && let Some(assets) = l.assets.take()
            {
                self.building = true;
                let assets = Rc::new(assets);
                self.assets = Some(assets.clone());
                let (into, wake, g) = (self.loading.clone(), self.wake.clone(), g.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    #[cfg(feature = "dev")]
                    if let Some(page) = g.page.clone() {
                        let built = dev_page(page, assets).await;
                        let mut l = into.borrow_mut();
                        match built {
                            Ok((scene, pose, running, words)) => {
                                (l.scene, l.pose, l.running, l.words) =
                                    (Some(scene), Some(pose), Some(running), Some(words));
                            }
                            Err(why) => l.error = Some(why),
                        }
                        drop(l);
                        wake();
                        return;
                    }
                    let built = gallery(g, assets, layers).await;
                    let mut l = into.borrow_mut();
                    match built {
                        #[cfg(feature = "dev")]
                        Ok((scene, pose, (running, words))) => {
                            (l.scene, l.pose, l.running, l.words) =
                                (Some(scene), Some(pose), running, Some(words));
                        }
                        #[cfg(not(feature = "dev"))]
                        Ok((scene, pose, ())) => (l.scene, l.pose) = (Some(scene), Some(pose)),
                        Err(why) => l.error = Some(why),
                    }
                    drop(l);
                    wake();
                });
            }
            if let Some(pose) = l.pose.take() {
                self.pose = Some(pose);
            }
            #[cfg(feature = "dev")]
            if let Some(running) = l.running.take() {
                self.running = Some(running);
            }
            #[cfg(feature = "dev")]
            if let Some(words) = l.words.take() {
                self.words = Some(words);
            }
        }
    }

    /// The game's share of the frame (None before the simulation): whether another frame is wanted, whether things moved.
    pub(super) fn sim_frame(
        &mut self,
        l: &mut Loading,
        now: f64,
        renderer: &mut Renderer,
        layers: bool,
    ) -> Option<(bool, bool)> {
        let Some(bridge) = &l.bridge else {
            return None;
        };
        let delivery = self.sync_sim(bridge, l.opened.as_ref(), now, renderer, layers);
        // The things' motion from the snapshot (the camera's last eye: who is near).
        let eye = self
            .now
            .as_ref()
            .map_or(self.centre, |(c, ..)| c.eye.map(f64::from));
        self.traffic_view(renderer);
        let (moved, movers) = self.snapshot_frame(bridge, now, eye, renderer);
        self.swing_doors(&movers, now, renderer);
        self.take_items(&delivery);
        let relot = self.relay_step(&delivery, renderer);
        let more = bridge.alive() && self.lot.is_none();
        self.take_world(delivery, relot, now, renderer);
        self.take_loaded(l, renderer);
        self.start_build(now, renderer, layers);
        self.pace_build();
        Some((more, moved))
    }

    /// The simulation synced: the session, the story and the first view of the home told what came.
    fn sync_sim(
        &mut self,
        bridge: &SimBridge,
        opened: Option<&play::Opened>,
        now: f64,
        renderer: &Renderer,
        layers: bool,
    ) -> Delivery {
        let mut delivery = bridge.sync(now);
        // The game's session hears it (and is made, once the simulation is ready and the content is in).
        if self.gallery.is_none() {
            play::deliver(
                &mut self.game,
                &mut self.early,
                &self.content,
                bridge,
                &delivery,
                &self.setup,
                opened,
                now,
            );
        }
        // (A frozen bench: the game stands with the picture, so cars and taxis stay where they are. With a
        // session, the session holds it: `play_frame`.)
        if self.game.is_none()
            && bridge.status() == Status::Running
            && self.sim_frozen != renderer.frozen()
        {
            self.sim_frozen = renderer.frozen();
            let speed = if self.sim_frozen { 0.0 } else { 1.0 };
            bridge.send(client_base::protocol_command::Command::SetSpeed { speed });
        }
        if let Some(u) = delivery.ui.last() {
            self.weekday = u.weekday;
        }
        for u in &delivery.ui {
            self.story.hear(u);
        }
        if self.story.home.is_none()
            && let Some(world) = bridge.world()
            && let Some(h) = world.households.iter().find(|h| h.player)
        {
            self.story.home = Some(h.id);
            self.story.household.clone_from(&h.name);
        }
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
            let entry = world.households.iter().find(|h| h.player);
            let entry = entry.and_then(|h| world.plots.get(h.plot? as usize)?.entry);
            self.street_eye = entry.map(|[ex, ez]| {
                let alpha = (ez - self.centre[2]).atan2(ex - self.centre[0]);
                (alpha, [ex, 0.0, ez])
            });
            self.town_centre = town_centre(&world);
            // The camera roams the land: a big world's preset's far plane, the landscape's ring
            // (260 m round a world with a look, else 150). Over the plot's middle: a game
            // continued from a save at its opening angle (`opening_alpha`), a bench save's or a
            // state's at the default orbit's (the tools' pages pose from there).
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
            // (A New game's (no stored save yet) opens at the home's own angle: its warm-up ends with the home
            // framed again, the roaming camera not settled on it then.)
            let fresh = opened.is_some_and(|o| o.meta.id.is_empty());
            let opening = opened.and_then(|_| opening_alpha(&world, [x, z, w, d], big && !fresh));
            self.play.set_pose(&CameraPose {
                alpha: opening.unwrap_or(DEFAULT_ORBIT.alpha),
                beta: DEFAULT_ORBIT.beta,
                radius: DEFAULT_ORBIT.radius,
                target: self.centre,
            });
            // (A game started viewing this lot has its meshes already; one started viewing another, its world
            // waits for this view's.)
            let region = [x, z, x + w, z + d];
            if self.started_viewing.take() != Some(region) {
                if delivery.world.as_ref().is_some_and(|w| w.meshes.is_some()) {
                    delivery.world = None;
                }
                bridge.set_view(Some(region));
            }
            self.viewing = Some([x, z, w, d]);
            // The street streams its chunks round the camera in a big world; chunks within 300 m of where the
            // camera's target may go.
            self.stream = big || self.stream_flag;
            // The street: the preset's detail, shadows and far cut. (A stage's town remade in place keeps
            // its street: what the edit left alike is not planned again, `stage_restart`.)
            let q = &renderer.quality.settings;
            if self.street.is_none() {
                self.street = (!self.no_street).then(|| {
                    let mut street =
                        client_render::street::Street::new(client_render::street::Options {
                            lod: q.street_lod,
                            shadows: q.street_shadows,
                            far_cull: q.open_world.far_cull,
                            layers,
                        });
                    street.set_clock(renderer.gpu.hooks.now);
                    Rc::new(RefCell::new(street))
                });
            }
            let b = pan_bounds(&pan);
            self.roam.set_bounds(Some(client_scene::focus::Bounds {
                x0: b.x0 - 300.0,
                z0: b.z0 - 300.0,
                x1: b.x1 + 300.0,
                z1: b.z1 + 300.0,
            }));
            self.roam.stream_scale = renderer.quality.settings.open_world.stream;
        }
        delivery
    }

    /// The cars and the traffic lights taken from the world, viewed round the camera's target.
    fn traffic_view(&mut self, renderer: &Renderer) {
        // The cars where the snapshot has them: the world's, near the camera's target, in the chunks drawn.
        // (`?diag=nocars`: none, to measure what they cost.)
        if let Some(world) = &self.world
            && !renderer.diag.has("nocars")
            && let Some(list) = &world.cars
            && self.cars_of.as_ref().is_none_or(|c| !Rc::ptr_eq(c, list))
        {
            let infos: Vec<client_render::movers::CarInfo> = list
                .iter()
                .map(|c| client_render::movers::CarInfo {
                    body: c.body,
                    paint: c.paint,
                    age: c.age,
                    x: c.x,
                    z: c.z,
                    yaw: c.yaw,
                })
                .collect();
            self.stand_due |= self.cars.poses.build(&infos);
            self.cars_of = Some(list.clone());
        }
        if std::mem::take(&mut self.stand_due) {
            let (still, off) = self
                .world
                .as_ref()
                .and_then(|w| w.cars.as_deref())
                .map_or_else(Default::default, |list| self.stage_cars(list));
            self.cars.poses.stand(&still, off);
        }
        // (The menus' town draws every lot, round what its rig looks at, not the play camera's lot: `set_chunks`.)
        let o = &self.play.orbit.target;
        match &self.now {
            Some((c, ..)) if self.menus.as_ref().is_some_and(|m| m.on) => {
                self.cars
                    .poses
                    .set_view(None, f64::from(c.target[0]), f64::from(c.target[2]))
            }
            _ => self.cars.poses.set_view(
                self.stream.then_some(self.roam.chunks.as_slice()),
                o.x,
                o.z,
            ),
        }
        // The traffic lights' heads: the crosswalks once a world, the view as the cars' (none in
        // the menus' town, which draws no world layer; `?diag=nosignals`: none, to measure what they cost).
        if let Some(world) = &self.world
            && let Some(j) = &world.junctions
            && self.signals_of.as_ref().is_none_or(|o| !Rc::ptr_eq(o, j))
        {
            self.signals
                .set_crosswalks(client_scene::street::signals::crosswalk_rows(
                    &street::street_world(world),
                ));
            self.signals_of = Some(j.clone());
        }
        let menus = self.menus.as_ref().is_some_and(|m| m.on);
        let none: &[f64] = &[];
        self.signals.set_view(
            if menus || renderer.diag.has("nosignals") {
                Some(none)
            } else {
                self.stream.then_some(self.roam.chunks.as_slice())
            },
            o.x,
            o.z,
        );
    }

    /// The snapshot's frame: the things, residents, lamps' rooms, cars and lights posed; whether things moved, and the
    /// residents on the move.
    fn snapshot_frame(
        &mut self,
        bridge: &SimBridge,
        now: f64,
        eye: [f64; 3],
        renderer: &mut Renderer,
    ) -> (bool, Vec<f64>) {
        let mut moved = false;
        let (signals, signals_written) = (&mut self.signals, &mut self.signals_written);
        let street_shadows = renderer.quality.settings.street_shadows;
        let poses = &mut self.cars.poses;
        let (lot, contents) = (&mut self.lot, &mut self.contents);
        let (life, seen, plot) = (
            &mut self.life,
            &self.now,
            self.view.as_ref().map(|v| (v.plot, v.storey)),
        );
        let closed = self
            .view
            .as_ref()
            .map(|v| v.closed.clone())
            .unwrap_or_default();
        let town_on = self.town.0 > 0.0 && !renderer.diag.has("notown");
        let mut people = Vec::new();
        let mut movers = Vec::new();
        let street_now = self.street.clone();
        // Neighbours' houses only matter once their windows can glow (not in the menus' town), a few times a second.
        let menus = self.menus.as_ref().is_some_and(|m| m.on);
        let neighbours = self
            .street
            .as_ref()
            .filter(|_| !menus)
            .filter(|_| {
                self.lamps.as_ref().is_some_and(|l| {
                    l.night.is_some_and(|n| n.0 > 0.0)
                        && now - l.neighbours_at >= NEIGHBOURS_EVERY_MS
                })
            })
            .map(|s| (s.clone(), s.borrow().house_boxes()))
            .filter(|(_, b)| !b.is_empty());
        let storeys = self.view.as_ref().map(|v| v.layout);
        let (newest, world_rc) = (bridge.latest_step(), self.world.clone());
        let (lamps, world, content) = (
            &mut self.lamps,
            self.world.as_deref(),
            self.content.as_deref(),
        );
        let game = &mut self.game;
        if let Some((minute, speed)) = bridge.frame(now, |f, layout| {
            // (The session reads the newest snapshot in its own share of the frame.)
            if let Some(g) = game.as_mut() {
                g.keep(f.curr);
            }
            if let (Some(lot), Some(c)) = (lot.as_mut(), contents.as_mut()) {
                moved = c.update(lot, f.curr, layout, now, eye).changed;
            }
            // The residents posed for the frame (the camera as last drawn: who is near, who is in view).
            if let (Some(lot), Some(life), Some((camera, _, (w, h))), Some(plot)) =
                (lot.as_mut(), life.as_mut(), seen, plot)
            {
                if let Some(c) = contents.as_ref() {
                    life.moving(&c.objects.motion);
                }
                moved |= life.frame(
                    lot,
                    &renderer.gpu,
                    f,
                    layout,
                    (camera, *h),
                    *w as f32 / (*h).max(1) as f32,
                    (plot, &closed),
                    renderer.quality.settings.resident_radius,
                    // (The menus' town has no one about.)
                    renderer.diag.has("nosims") || menus,
                );
                if let (Some(c), Some(taken)) = (contents.as_mut(), life.rest_taken()) {
                    c.take_rest_props(lot, taken);
                }
                // (Bikes and e-scooters ridden off: not where they stand.)
                if let (Some(c), Some(ridden)) = (contents.as_mut(), life.ridden()) {
                    c.hide_ridden(lot, ridden);
                }
                // (And those left out by a place their riders are visiting: drawn there, on the street's ground.)
                if let (Some(c), Some(parked)) = (contents.as_mut(), life.parked()) {
                    let s = street_now.as_ref().map(|s| s.borrow());
                    let pad = s.as_ref().and_then(|s| s.pad()).unwrap_or(0.0);
                    let ground = |x: f64, z: f64| {
                        (s.as_ref())
                            .and_then(|s| s.level_at(x, z))
                            .map_or(0.0, |y| y - pad)
                    };
                    c.set_away(lot, parked, &ground);
                }
            }
            // Who is up and who asleep in which room: the lamps' fades. (Again only with another
            // snapshot shown, another world, or the neighbours due: else as last worked out.)
            let shown = newest.map(|s| (s, f.curr.as_ptr() as usize, f.curr.len()));
            if let (Some(state), Some(world), Some(content), Some(world_rc)) =
                (lamps.as_mut(), world, content, &world_rc)
                && (neighbours.is_some()
                    || shown.is_none()
                    || state.seen_of.as_ref().is_none_or(|(s, p, n, w)| {
                        Some((*s, *p, *n)) != shown || !Rc::ptr_eq(w, world_rc)
                    }))
            {
                state.seen_of = shown.map(|(s, p, n)| (s, p, n, world_rc.clone()));
                let (k, h) = (&layout.sim, &layout.header);
                let tag = |v: f32| layout.actions.get(v as usize).map(String::as_str);
                let count = f.curr.get(h.sim_count as usize).map_or(0, |&n| n as usize);
                let people = (0..count).filter_map(|i| {
                    let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
                    let at = |f_: f64| f.curr.get(o + f_ as usize).copied().unwrap_or(0.0);
                    if at(k.away) != 0.0 {
                        return None;
                    }
                    let asleep =
                        at(k.pose) == 2.0 && matches!(tag(at(k.action)), Some("sleep" | "nap"));
                    let stage = world.sims.get(i).and_then(|s| s.stage.as_deref());
                    let baby = content
                        .life_stages
                        .iter()
                        .any(|st| st.baby == Some(true) && Some(st.id.as_str()) == stage);
                    Some((f64::from(at(k.x)), f64::from(at(k.z)), asleep, baby))
                });
                let people: Vec<_> = people.collect();
                if let Some((street, boxes)) = &neighbours {
                    state.neighbours_at = now;
                    if state.houses.as_ref().is_none_or(|(b, _)| b != boxes) {
                        let grid = client_scene::box_grid::BoxGrid::new(boxes, 32.0);
                        state.houses = Some((boxes.clone(), grid));
                    }
                    let (boxes, grid) = state.houses.as_ref().expect("just set");
                    let up = client_render::policy::lamps::houses_up(&people, boxes, grid, |z| {
                        storeys
                            .as_ref()
                            .map_or(z, |l| z - storey_row(l, storey_of_row(l, z.floor())))
                    });
                    street.borrow_mut().set_up(&up);
                }
                client_render::policy::lamps::rooms_seen(
                    people,
                    &world.rooms,
                    (world.width, world.depth),
                    &mut state.dark,
                    &mut state.awake,
                );
            }
            // The residents on the move and where their way goes: the gates swing for them.
            moving_sims(&mut movers, f, layout);
            let h = &layout.header;
            // (How far past the newest snapshot a car driving may go, in steps.)
            // shortcut: the header's speed for today's `playbackRate`, the same at speeds 1 to 3.
            let rate = f
                .curr
                .get(h.speed as usize)
                .map_or(1.0, |&v| f64::from(v))
                .max(1.0);
            let ahead = (client_game::bridge::max_alpha(1000.0 / layout.ticks_per_second) - 1.0)
                * f.steps
                / rate;
            poses.pose(f.prev, f.curr, layout, f.alpha, f.steps, ahead);
            *signals_written |= signals.update(f.curr, layout, street_shadows);
            if let (true, Some(life)) = (town_on, life.as_ref()) {
                let far: Vec<(f64, f64)> = poses
                    .cars
                    .iter()
                    .filter(|c| c.shown != 0 && !c.near)
                    .map(|c| (c.x, c.z))
                    .collect();
                people = life.far_people(f, layout, &far);
            }
            (
                f.curr.get(h.minute as usize).copied(),
                f.curr.get(h.speed as usize).copied(),
            )
        }) {
            self.minute = minute.map_or(self.minute, f64::from);
            self.speed = speed.map_or(self.speed, f64::from);
        }
        self.town_people = people;
        (moved, movers)
    }

    /// The doors and gates swung for those going through.
    fn swing_doors(&mut self, movers: &[f64], now: f64, renderer: &mut Renderer) {
        let dt = ((now - std::mem::replace(&mut self.gates_at, now)) / 1000.0).clamp(0.0, 0.1);
        // The doors and gates swing for those going through, a hand out to each (posed next frame).
        let mut hand = vec![0f32; client_scene::characters::rig::MAX_CHARACTERS];
        let rate = self.speed.max(1.0);
        if let (Some(street), Some(lot)) = (&self.street, self.lot.as_mut())
            && street.borrow_mut().swing_gates(
                lot,
                &renderer.gpu,
                movers,
                rate,
                dt,
                &mut hand,
                &mut self.doors_heard,
            )
        {
            renderer.gate.scene_changed();
        }
        if let Some(lot) = self.lot.as_mut()
            && house::swing_doors(
                &mut self.doors,
                lot,
                movers,
                (rate, dt),
                &mut hand,
                &mut self.doors_heard,
            )
        {
            renderer.gate.scene_changed();
        }
        if let Some(life) = &mut self.life {
            life.door_hand = hand;
        }
        if let Some(life) = &self.life {
            renderer.stats.residents_ms = life.update_ms();
        }
    }

    /// The simulation's new items and switched-off lamps taken on.
    fn take_items(&mut self, delivery: &Delivery) {
        // New items from the simulation.
        if delivery.items.is_some() {
            self.items.clone_from(&delivery.items);
        }
        if let (Some(items), Some(lot), Some(c), Some(content), Some(view)) = (
            &delivery.items,
            self.lot.as_mut(),
            self.contents.as_mut(),
            &self.content,
            &self.view,
        ) {
            c.set_items(lot, items, content, view);
        }
        if let Some(off) = &delivery.lamps {
            let off: HashSet<u32> = off.iter().map(|&id| id as u32).collect();
            if let Some(state) = &mut self.lamps {
                state.levels.set_lamps_off(off.clone());
                state.dirty = true;
            }
            self.lamps_off = Some(off);
        }
    }

    /// The edited town's next part taken on in place; whether the stage's lots were laid again.
    fn relay_step(&mut self, delivery: &Delivery, renderer: &mut Renderer) -> bool {
        // The edited town taken on in place, its next part (all that is left when another world is in).
        // (The stage's lots laid again finish the last ones first, as a new world does.)
        let relot = std::mem::take(&mut self.relot);
        let fresh = relot
            || self.stage_draft.is_some()
            || self.viewed && delivery.world.as_ref().is_some_and(|w| w.meshes.is_some());
        while let Some(r) = &mut self.relaying {
            let done = r.step((&mut self.lot, &mut self.ground), &renderer.gpu);
            renderer.gate.scene_changed();
            if done {
                let world = r.world.clone();
                self.relaying = None;
                self.builds.adopt(seen_of(&world));
                self.sims_due = Some(world);
                self.remade += 1;
                self.drawn_again.0 = true;
            }
            if !fresh {
                break;
            }
        }
        relot
    }

    /// A world from the simulation (or the stage's draft) patched in, taken on in place or queued for its build.
    fn take_world(&mut self, delivery: Delivery, relot: bool, now: f64, renderer: &mut Renderer) {
        // A world from the simulation (they come only for the newest view; the first after `set_view` has the
        // plot's meshes): patched into what is on screen (a door opened, a crop grew: no build), or it waits
        // for its build (`world::ladder`).
        // (New game's stage: the simulation's town with the lots laid otherwise in it; taken on in place.)
        // (The stage's draft shown till its game's town is in; that one taken, should both come.)
        let delivered = (delivery.world.filter(|w| w.meshes.is_some())).filter(|_| !self.drafted);
        let draft = self.stage_draft.take().filter(|_| delivered.is_none());
        let is_draft = draft.is_some();
        if delivered.is_some() && self.stage.is_some() {
            self.stage_base.clone_from(&delivered);
        }
        if relot {
            self.relay = true;
            self.stage_last = None;
            if self.stage_base.is_none() {
                self.stage_base.clone_from(&self.world);
            }
        }
        if is_draft {
            self.relay = true;
        }
        let world = match delivered {
            None if draft.is_some() => draft,
            Some(w) if self.stage_lots.is_empty() => Some(w),
            Some(w) => Some(Rc::new(overview::spliced_again(
                &w,
                &self.stage_lots,
                self.stage_last.as_ref(),
            ))),
            None if relot => self
                .stage_base
                .as_ref()
                .map(|b| Rc::new(overview::spliced(b, &self.stage_lots))),
            None => None,
        };
        if let (Some(base), Some(w)) = (&self.stage_base, &world)
            && !self.stage_lots.is_empty()
        {
            self.stage_last = Some((base.clone(), w.clone()));
        }
        if let (true, Some(world)) = (self.viewed, world) {
            let view = self.viewing.map(|[x, z, w, d]| ViewRect { x, z, w, d });
            // (Which parts may not be shown open: another set builds the lot again.)
            let flats = self.viewing.map_or_else(String::new, |plot| {
                let ids: Vec<String> = (self.closed_now(&world, plot).iter())
                    .map(|p| p.plot.to_string())
                    .collect();
                ids.join(",")
            });
            let is = Now {
                flats: &flats,
                ..Now::default()
            };
            // (New game's stage's edited town: taken on in place where it can be, a part a frame, else built.)
            let (asked, mut take) = (std::mem::take(&mut self.relay), true);
            // (The lot in view is the last game's town's: a draft's stays it.)
            let was = self.stage_sim.as_ref().or(self.world.as_ref()).cloned();
            let relaid = asked
                .then(|| {
                    overview::relay_town(
                        &world,
                        view.as_ref(),
                        was.as_deref(),
                        (&self.builds, self.stream, self.lot_handed, is_draft),
                        (&mut self.lot, &mut self.ground, &self.street, &renderer.gpu),
                        (&self.assets, &self.content, &self.looks),
                    )
                })
                .flatten();
            if let Some(r) = relaid {
                // (The lot in view's things take the new game's numbers.)
                if let (false, Some(c), Some(was), Some(plot)) =
                    (is_draft, &mut self.contents, &was, self.viewing)
                {
                    c.renumber(&overview::renumbering(was, &world, plot));
                }
                if r.handed && !self.lot_handed {
                    // (Hidden with the storey shown again: `show_storey`.)
                    (self.lot_handed, self.storey_shown) = (true, None);
                }
                self.relaying = Some(r);
                renderer.gate.scene_changed();
            } else if is_draft {
                // (A draft that cannot be taken on in place is not built: the game's town comes soon.)
                (self.drafted, take) = (false, false);
            } else {
                // (One that could not be taken on in place is built whole.)
                if asked {
                    self.builds.clear();
                }
                let step = self.builds.place(world.clone(), seen_of(&world), view, &is);
                match step {
                    Step::Patch(things)
                        if patch(&mut self.contents, &self.content, &self.view, &things) =>
                    {
                        self.patched_things += things.len() as u32;
                        renderer.gate.scene_changed();
                    }
                    Step::Wait(Some(Why::ObjectCount | Why::Object { .. }))
                        if self.try_patch_objects(&world, now, renderer) =>
                    {
                        self.builds.finish_object_patch(seen_of(&world));
                        self.patched_things += 1;
                        renderer.gate.scene_changed();
                    }
                    _ => {}
                }
            }
            if take {
                if !is_draft {
                    self.stage_sim = Some(world.clone());
                }
                self.world = Some(world);
            }
        }
    }

    /// Attempts to apply non-structural object edits (buy/move/sell/rotate/recolor) directly onto the existing `Lot`.
    fn try_patch_objects(&mut self, world: &Rc<World>, now: f64, renderer: &mut Renderer) -> bool {
        if self.builds.building() || self.whole {
            return false;
        }
        let seen = seen_of(world);
        if !self.builds.sims_unchanged(&seen) {
            return false;
        }
        let (
            Some(lot),
            Some(contents),
            Some(view),
            Some(content),
            Some(assets),
            Some(base_scene),
            Some(built),
        ) = (
            self.lot.as_mut(),
            self.contents.as_mut(),
            self.view.as_ref(),
            self.content.as_ref(),
            self.assets.as_ref(),
            self.build.made_scene(),
            self.builds.built(),
        )
        else {
            return false;
        };
        if !same_stairs(&built.objects, &world.objects, view.plot, content) {
            return false;
        }
        let lot_world = client_scene::objects::LotWorld {
            width: world.width,
            depth: world.depth,
            storey_depth: world.storey_depth,
            rooms: &world.rooms,
            walls: &world.walls,
            objects: &world.objects,
        };
        let entry = |key: &str| -> Option<Rc<ModelEntryX>> {
            serde_json::from_value(assets.entries.get(key)?.clone()).ok()
        };
        let material = |key: &str| -> Option<MaterialEntry> {
            serde_json::from_value(assets.entries.get(key)?.clone()).ok()
        };
        let has_map_asset = |name: &str| assets.maps.contains_key(name);
        let find_map = |name: &str| MAPS_READ.with_borrow(|r| r.get(name).cloned());

        let Some(patched) = contents.patch_objects(
            &renderer.gpu,
            lot,
            &lot_world,
            &built.objects,
            base_scene,
            content,
            &entry,
            &assets.files.borrow(),
            &material,
            &find_map,
            &has_map_asset,
            view,
            renderer.quality.settings.ambient_range,
        ) else {
            return false;
        };
        let things: Vec<build_mode::Thing> = contents
            .objects
            .placed
            .iter()
            .filter_map(|p| {
                let placement = contents.placement_of(p.pop.matrices, p.pop.index)?;
                let templates = contents.templates_of(placement);
                if templates.is_empty() {
                    return None;
                }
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
                    templates: templates.to_vec(),
                    rect: [p.min_x, p.min_z, p.max_x - p.min_x, p.max_z - p.min_z],
                    storey: contents.storey_of(p.id).unwrap_or(0.0),
                    down: contents.down(p.id),
                    y0: p.y0,
                    bottom: p.bottom,
                    height: p.height,
                    matrix,
                })
            })
            .collect();
        self.build.patch_things(lot, world.clone(), things, patched);
        let held = self
            .game
            .as_ref()
            .and_then(|g| g.held.or(g.kept.map(|k| k.0)));
        self.build.hold(lot, Some(contents), held);

        let next_lamps = lot_lamps(world, view.plot, 0.0, content, &view.closed);
        let lamps_changed = self.lamps.as_ref().is_none_or(|state| {
            state.placed.lights != next_lamps.lights || state.placed.dimmed != next_lamps.dimmed
        });
        if lamps_changed {
            self.lamp_state(next_lamps, now);
        }
        true
    }

    /// The content and manifests kept, an ended build closed, the residents built again once due.
    fn take_loaded(&mut self, l: &mut Loading, renderer: &mut Renderer) {
        // The content and the manifests, once in, stay for every build.
        if self.assets.is_none()
            && l.content.is_some()
            && let Some(assets) = l.assets.take()
        {
            let content = l.content.take().expect("there");
            self.looks = Some(house::looks(&content, std::mem::take(&mut l.windows)));
            self.content = Some(Rc::new(content));
            self.assets = Some(Rc::new(assets));
        }
        // It ended without a scene: given up for the newer lot, or failed (what is on screen stays).
        if let Some(stopped) = l.ended.take() {
            self.next = None;
            if stopped {
                self.builds.give_up();
            } else {
                self.builds.failed();
            }
        }
        // The residents alone built again, once their set is in; done when they are back.
        if let Some(world) = &self.sims_due
            && self
                .life
                .as_mut()
                .is_none_or(|life| life.rebuild(world.clone(), self.wake.clone()))
        {
            (self.sims_due, self.sims_running) = (None, true);
        }
        if self.sims_running && self.life.as_ref().is_none_or(residents::Life::ready) {
            self.sims_running = false;
            self.builds.done(0.0);
            renderer.gate.scene_changed();
        }
    }

    /// The next build started off the frame, when none runs.
    fn start_build(&mut self, now: f64, renderer: &mut Renderer, layers: bool) {
        // The next build, when none runs.
        if let (Some(content), Some(assets), Some(looks)) =
            (&self.content, &self.assets, &self.looks)
            && let Some(started) = self.builds.start()
        {
            let world = started.world;
            let plot = started
                .view
                .map(|v| [v.x, v.z, v.w, v.d])
                .or_else(|| home(&world));
            let things = match &started.work {
                Work::Patch(things) | Work::Sims(things) => &things[..],
                Work::Build { .. } => &[],
            };
            if patch(&mut self.contents, &self.content, &self.view, things) {
                self.patched_things += things.len() as u32;
                renderer.gate.scene_changed();
            }
            if let Work::Sims(_) = started.work {
                self.sims_due = Some(world);
            } else if let (Work::Build { .. }, Some(plot)) = (&started.work, plot) {
                self.pacing.stop.set(false);
                // Streaming: the street's chunks round the camera as it is, so the
                // build plans those, not the whole town. The menus' town draws every lot dressed:
                // its build plans them all, in its slices, rather than the frames a few a turn after it.
                let whole = self.stage.is_some() || self.still;
                if let (true, Some(street)) = (self.stream && whole, &self.street) {
                    street.borrow_mut().set_chunks(None);
                } else if let (true, Some(street)) = (self.stream, &self.street) {
                    let (w, h, _) = renderer.render_size();
                    let o = &self.play.orbit;
                    let aspect = f64::from(w) / f64::from(h.max(1));
                    let cam = StreamCamera {
                        x: o.target.x,
                        z: o.target.z,
                        radius: o.radius,
                        alpha: o.alpha,
                        fov_h: 2.0 * ((self.play.camera.lens().fov / 2.0).tan() * aspect).atan(),
                    };
                    self.roam
                        .update(&cam, now, &mut |_, _, _| None, &mut |_| false);
                    street.borrow_mut().set_chunks(Some(&self.roam.chunks));
                }
                // The lot's view and world, in the last one's place once the lot is made. The residents: the
                // first lot's set stays for every lot (a new lot's GPU side is filled from it). New game's stage
                // has no one about: no set (its build and clips are most of a second).
                let life = (self.life.is_none() && self.stage.is_none()).then(|| {
                    residents::Life::start(
                        assets,
                        content.clone(),
                        world.clone(),
                        renderer.quality.settings.character_shadows,
                        self.wake.clone(),
                    )
                });
                let closed = Rc::new(self.closed_now(&world, plot));
                self.next = Some((
                    PlotView {
                        closed: closed.clone(),
                        ..plot_view(&world, plot, 0.0)
                    },
                    world.clone(),
                    life,
                ));
                let clock = renderer.gpu.hooks.now;
                let turns = Turns::new(self.frames.clone(), Rc::new(clock));
                let (into, wake, pacing) =
                    (self.loading.clone(), self.wake.clone(), self.pacing.clone());
                let (content, assets, looks) = (content.clone(), assets.clone(), looks.clone());
                let items = self.items.clone();
                let reach = (!self.standin).then_some(renderer.quality.settings.open_world.tiles);
                let nature = (renderer.quality.settings, renderer.diag);
                let street = self.street.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let started = clock();
                    let built = build(
                        world.clone(),
                        items,
                        plot,
                        content,
                        assets.clone(),
                        layers,
                        looks.clone(),
                        reach,
                        street,
                        nature,
                        closed,
                        &turns,
                        &pacing,
                    )
                    .await;
                    let mut l = into.borrow_mut();
                    match built {
                        Ok(Some((scene, things, star, land))) => {
                            l.scene = Some(scene);
                            (l.ground, l.plants) = land.unzip();
                            l.made = Some((world, plot, looks, assets, things, star));
                        }
                        Ok(None) => l.ended = Some(true),
                        Err(why) => (l.error, l.ended) = (Some(why), Some(false)),
                    }
                    l.paced = (clock() - started, turns.given.get(), turns.longest.get());
                    drop(l);
                    wake();
                });
            } else if let Work::Build { .. } = started.work {
                self.builds.failed();
            }
        }
    }

    /// The running build's slice this frame, and stopped when the roaming camera settled on another lot.
    fn pace_build(&mut self) {
        // The running build: its slice now (the first lot's behind the loading screen; a big world's in the
        // roaming one), and whether the roaming camera has settled on another lot meanwhile.
        let running = Running {
            covered: self.lot.is_none(),
            world: self.builds.building(),
            roaming: self.stream || self.focus_asked.is_some() || !self.focus_switches.is_empty(),
            ..Running::default()
        };
        // (New game's stage built again over itself, an edited town: the menus' longer slices, `AGAIN_SLICE_MS`.)
        let slice = match running.slice() {
            Some(_) if self.stage.is_some() && self.lot.is_some() => {
                client_render::world::jobs::AGAIN_SLICE_MS
            }
            s => s.unwrap_or(0.0),
        };
        self.pacing.slice.set(slice);
        if self.builds.superseded(slice) {
            self.pacing.stop.set(true);
        }
    }
}

/// Whether stairs on the viewed plot stayed identical between `a` and `b` (ignoring id shifts).
fn same_stairs(
    a: &[Rc<ObjectPlacement>],
    b: &[Rc<ObjectPlacement>],
    plot: [f64; 4],
    content: &client_base::content_index::Content,
) -> bool {
    let collect = |list: &[Rc<ObjectPlacement>]| {
        let mut out: Vec<_> = list
            .iter()
            .filter(|o| {
                o.x >= plot[0]
                    && o.x < plot[0] + plot[2]
                    && content.object(&o.def).and_then(|d| d.stairs) == Some(true)
            })
            .map(|o| {
                (
                    o.def.clone(),
                    o.x.to_bits(),
                    o.z.to_bits(),
                    o.w.to_bits(),
                    o.d.to_bits(),
                    o.rot.to_bits(),
                    o.turn.map(f64::to_bits),
                    o.offset.map(|p| [p[0].to_bits(), p[1].to_bits()]),
                    o.size.map(|p| [p[0].to_bits(), p[1].to_bits()]),
                    o.tall.map(f64::to_bits),
                    o.colors.clone(),
                )
            })
            .collect();
        out.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        out
    };
    collect(a) == collect(b)
}

/// The residents on the move in the snapshot: x, z, where their way goes and their index, five numbers each.
fn moving_sims(movers: &mut Vec<f64>, f: &FrameState, layout: &SnapshotLayout) {
    let k = &layout.sim;
    let count = f
        .curr
        .get(layout.header.sim_count as usize)
        .map_or(0, |&n| n as usize);
    for i in 0..count {
        let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
        let at = |f_: f64| f64::from(f.curr.get(o + f_ as usize).copied().unwrap_or(0.0));
        if at(k.away) != 0.0 || at(k.moving) == 0.0 {
            continue;
        }
        let (x, z) = (at(k.x), at(k.z));
        // (A layout without the way ahead: where they are, so only a gateway they are in opens.)
        let (ax, az) = match (k.ahead_x, k.ahead_z) {
            (Some(ax), Some(az)) => (at(ax), at(az)),
            _ => (x, z),
        };
        movers.extend([x, z, ax, az, i as f64]);
    }
}
