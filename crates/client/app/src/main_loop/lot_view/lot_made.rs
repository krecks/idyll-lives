//! The lot made on the GPU from its built scene, in the last one's place.

use super::{
    LampState, Levels, Loading, LotLamps, LotView, MadeOf, SHADOW_MARGIN, build_mode, land,
    plot_view,
};
use client_base::assets_types::MaterialEntry;
use client_base::lens::WALL_HEIGHT;
use client_base::render_types::ViewRect;
use client_game::bridge::World;
use client_render::frame::Renderer;
#[cfg(feature = "bench")]
use client_render::gpu::instances::flags;
use client_render::haze::LandHaze;
use client_render::lamp_shadow::LampShadow;
use client_render::lamps;
use client_render::lawn::{Lawn, LawnParts};
use client_render::lot::{Lot, Picture, Scene, Surface};
use client_render::pipelines::{Layouts, Set};
use client_render::sun_shadow::{Square, SunShadow};
use client_render::world::datum;
use std::collections::HashSet;
use std::rc::Rc;
impl LotView {
    /// The built scene made into the lot on the GPU, with its lights, land, street and Build mode's copy.
    pub(super) fn make_lot(
        &mut self,
        l: &mut Loading,
        pipes: &(Layouts, Set),
        now: f64,
        renderer: &mut Renderer,
        layers: bool,
    ) {
        let (layouts, set) = pipes;
        #[allow(unused_mut)]
        let (mut scene, maps, centre, reach, placed, mut contents, lawn, (storeys, garden, kept)) =
            l.scene.take().expect("there");
        scene.mirror_quality =
            client_render::mirrors::Quality::of(&renderer.quality.settings, renderer.diag);
        #[cfg(feature = "bench")]
        for thing in scene
            .placed
            .iter_mut()
            .filter(|p| p.flags & flags::CASTS_SUN != 0 && p.flags & flags::SHOWN != 0)
            // (After the floors, the first that casts and is shown.)
            .skip(1)
            .take(self.movers)
        {
            thing.flags |= flags::MOVER;
        }
        let made = l.made.take();
        let began = (renderer.gpu.hooks.now)();
        // A lot built again takes the last one's place in this frame, with what a session makes once: the
        // sun's map, the lamps' layers, the picture's targets (`Lot::into_parts`).
        let (mut sun, mut lamp, picture) = self.lot_carry(renderer);
        // The datum: the viewed lot's pad on a land the town follows.
        // shortcut: no land surface is built in the client yet, so the pad is unknown and the datum 0;
        // with one, `datum::of(Some(surface.pad_y(plot)))` here and the lot's placements through `Datum::lift`.
        // (The street is drawn lower by the pad meanwhile, the lot at 0, as today's lowered world:
        // `Street::pad`; once the lot is lifted by the datum, the street goes back to its game heights.)
        let pad = datum::of(None);
        if self.datum.apply(pad).is_some() {
            self.play.apply_datum(pad);
        }
        // The sun's map round the plot (the plot's half diagonal and a margin), drawn again.
        sun.set_square(match &made {
            Some((world, [x, z, w, d], ..)) => {
                let view = ViewRect {
                    x: *x,
                    z: *z,
                    w: *w,
                    d: *d,
                };
                let y = self.datum.drawn();
                self.shadow
                    .built(Some(&view), world.width, world.depth, y, None)
            }
            None => Square {
                centre,
                radius: reach - (WALL_HEIGHT - SHADOW_MARGIN) as f32,
                relief: 0.0,
            },
        });
        // (The residents' quilts, blobs and ring take a slot without maps.)
        let plain = scene.surface(Surface::plain(0.88, 0.0));
        match Lot::new(
            &renderer.gpu,
            layouts,
            set,
            &scene,
            &maps,
            centre,
            reach,
            sun,
        ) {
            Ok(mut lot) => {
                self.fit_lot(&mut lot, pipes, renderer, lawn, picture, plain);
                self.lamp_state(placed, now);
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
                let mut lot = lot;
                if renderer.quality.settings.lamp_shadows > 0.0 {
                    let shadow = lamp.take().unwrap_or_else(|| {
                        LampShadow::new(
                            &renderer.gpu,
                            &mut renderer.budget,
                            &renderer.quality.settings,
                            lamps::MANY,
                            &layouts.scene[0],
                        )
                    });
                    lot.set_lamp_shadow(&renderer.gpu, shadow);
                }
                if let (Some(c), Some(items), Some(content), Some(view)) =
                    (&mut contents, &self.items, &self.content, &self.view)
                {
                    c.set_items(&mut lot, items, content, view);
                }
                self.hand_made(
                    &mut lot,
                    made,
                    scene,
                    (l.paced, began),
                    pipes,
                    renderer,
                    layers,
                );
                self.land_onto(&mut lot, l, pipes, renderer);
                self.dress_lot(&mut lot, pipes, renderer);
                self.street_cut = None;
                self.cut = None;
                self.lot = Some(lot);
                self.lot_handed = false;
                self.remade += 1;
                self.contents = contents;
                // (Every storey is on it: `show_storey` leaves the one in view and those under it, below.)
                (self.storeys, self.storey_shown) = (storeys, None);
                self.doors = kept.doors;
                // (The lot before's door sounds not heard at this one's places.)
                self.doors_heard.clear();
                // (The doves' ridge is the new house's: the birds settle again.)
                self.ridge = kept.ridge;
                (self.lids, self.lids_at) = (kept.lids, None);
                self.roofs = kept.roofs;
                self.birds_for = None;
                (self.garden, self.birds_for) = (Rc::new(garden), None);
            }
            Err(why) => {
                self.next = None;
                self.builds.failed();
                web_sys::console::error_1(&format!("[client] the lot: {why}").into())
            }
        }
    }

    /// What a lot built again takes of the last one (its sun map, lamps' layers, picture's targets), else a new sun map.
    fn lot_carry(
        &mut self,
        renderer: &mut Renderer,
    ) -> (SunShadow, Option<LampShadow>, Option<Picture>) {
        match self.lot.take() {
            Some(last) => {
                let (sun, lamp, picture) = last.into_parts();
                (sun, lamp, Some(picture))
            }
            None => (
                SunShadow::new(
                    &renderer.gpu,
                    &mut renderer.budget,
                    &renderer.quality.settings,
                    // (The previews page shades nothing: no sun map, whose redraws would take the heavy
                    // slot the pictures' jobs wait for.)
                    if self.previews_page() {
                        client_render::frame::Diag::from_names(
                            renderer.diag.names().chain(["noshadows"]),
                        )
                    } else {
                        renderer.diag
                    },
                ),
                None,
                None,
            ),
        }
    }

    /// The new lot's lawn, picture, sky, view and residents.
    fn fit_lot(
        &mut self,
        lot: &mut Lot,
        (layouts, set): &(Layouts, Set),
        renderer: &Renderer,
        lawn: Option<LawnParts>,
        picture: Option<Picture>,
        plain: u16,
    ) {
        lot.lawn = lawn.map(|parts| {
            Lawn::new(
                &renderer.gpu,
                layouts,
                set,
                parts,
                renderer.quality.settings.grass,
            )
        });
        if let Some(picture) = picture {
            lot.set_picture(&renderer.gpu, picture);
        }
        if let Some(sky) = &self.sky {
            lot.set_sky(&renderer.gpu, sky);
        }
        if let Some((view, world, life)) = self.next.take() {
            self.view = Some(view);
            match (life, &mut self.life) {
                (Some(mut life), _) => {
                    life.set_detail(self.watch.rect.filter(|_| self.stream));
                    self.life = Some(life);
                }
                // The residents go on in the new lot, in its world (built again if they differ).
                (None, Some(life)) => life.moved(world, &self.wake),
                _ => {}
            }
        }
        #[cfg(feature = "dev")]
        let dev_residents = self.running.is_some();
        #[cfg(not(feature = "dev"))]
        let dev_residents = false;
        if self.gallery.is_none() || dev_residents {
            client_render::residents::attach(lot, &renderer.gpu, set, plain);
        }
        #[cfg(feature = "dev")]
        if let Some(running) = &self.running {
            running.stage(lot);
        }
    }

    /// The lamps' state for the new lot's lights.
    fn lamp_state(&mut self, placed: LotLamps, now: f64) {
        let mut levels = Levels::new(lamps::night_exposure());
        levels.set_dimmed(placed.dimmed.clone());
        if let Some(off) = &self.lamps_off {
            levels.set_lamps_off(off.clone());
        }
        self.lamps = Some(LampState {
            order: Vec::new(),
            placed,
            levels,
            night: None,
            dirty: true,
            last: now,
            dark: HashSet::new(),
            awake: HashSet::new(),
            neighbours_at: f64::NEG_INFINITY,
            seen_of: None,
            houses: None,
        });
    }

    /// The world the lot was made of on screen: lit afresh, the roaming camera's focus, Build mode's copy made.
    #[allow(clippy::too_many_arguments)]
    fn hand_made(
        &mut self,
        lot: &mut Lot,
        made: Option<MadeOf>,
        scene: Scene,
        (paced, began): ((f64, u32, f64), f64),
        (layouts, set): &(Layouts, Set),
        renderer: &Renderer,
        layers: bool,
    ) {
        if let Some((world, plot, looks, assets, things, star)) = made {
            // The world is on screen: the next ones are patched into it; lit afresh; the roaming
            // camera's focus is this lot (`roam.setFocus`).
            self.builds.done(0.0);
            self.light.again();
            let index = world
                .plots
                .iter()
                .position(|p| [p.x, p.z, p.w, p.d] == plot)
                .map(|i| i as f64);
            self.roam.set_focus(index);
            let (ms, turns, longest) = paced;
            self.build_ms = (ms, turns, longest, (renderer.gpu.hooks.now)() - began);
            #[cfg(any(feature = "bench", feature = "dev"))]
            crate::hooks::spans::record(
                "world build",
                began,
                self.build_ms.3,
                Some(format!("{ms:.1} ms of the thread, {turns} turns")),
            );
            let files = (assets.clone(), self.wake.clone());
            let material = move |key: &str| -> Option<MaterialEntry> {
                serde_json::from_value(assets.entries.get(key)?.clone()).ok()
            };
            let made = build_mode::Made {
                files,
                world,
                plot,
                view: self
                    .view
                    .clone()
                    .unwrap_or_else(|| plot_view(&World::default(), plot, 0.0)),
                looks,
                material: Box::new(material),
                layers,
                scene,
                things,
                star,
            };
            self.build.made(&renderer.gpu, layouts, set, lot, made);
        }
    }

    /// The land's ground, water and plants onto the new lot.
    fn land_onto(
        &mut self,
        lot: &mut Lot,
        l: &mut Loading,
        (layouts, set): &(Layouts, Set),
        renderer: &Renderer,
    ) {
        if let (Some((mut ground, mut water, clouds)), Some(painter)) =
            (l.ground.take(), &self.painter)
        {
            ground.attach(lot, &renderer.gpu, layouts, painter);
            if !self.nowater {
                water.attach(lot, &renderer.gpu, layouts, &clouds);
                let (sheet, ponds, wet) = water.drawn();
                web_sys::console::log_1(
                    &format!(
                        "[client] water: sheet {sheet}, {ponds} tiles with ponds, {wet} squares wet"
                    )
                    .into(),
                );
                self.water = Some(water);
            }
            self.ground = Some(ground);
            self.haze = LandHaze::default();
            land::street_on_land(self.ground.as_ref(), self.street.as_deref());
        }
        self.plants = l.plants.take().map(|mut plants| {
            plants.attach(lot, &renderer.gpu);
            plants.start_bake(&renderer.gpu, layouts, set, lot);
            web_sys::console::log_1(
                &format!(
                    "[client] the land's plants placed: {} instances, {} cards",
                    plants.instances,
                    plants.cards.len()
                )
                .into(),
            );
            plants
        });
    }

    /// The new lot's outdoor draws, the street and the town view's drawing onto it.
    fn dress_lot(&mut self, lot: &mut Lot, (layouts, set): &(Layouts, Set), renderer: &Renderer) {
        // The clouds' shadows (the preset's, not `noclouds`) and the water flowing (not `noflow`).
        lot.outdoor_draws.shadows =
            renderer.quality.settings.cloud_shadows && !renderer.diag.has("noclouds");
        lot.outdoor_draws.flowing = !renderer.diag.has("noflow");
        lot.mix = self.mix;
        lot.daylight = self.daylight;
        // (No side core handed on: the cars go up on the new one.)
        if !lot.has_side() {
            self.cars.forget();
            self.signal_draw.forget();
            if let Some(b) = &mut self.birds {
                b.view.forget();
            }
        }
        // The street into the new lot, in this frame.
        if let Some(street) = &self.street {
            let t0 = (renderer.gpu.hooks.now)();
            let mut s = street.borrow_mut();
            s.attach(lot, &renderer.gpu);
            web_sys::console::log_1(
                &format!(
                    "[client] the street: {:?}, attached in {:.1} ms; the lot's GPU bytes now {:?}",
                    s.stats(),
                    (renderer.gpu.hooks.now)() - t0,
                    lot.bytes_now()
                )
                .into(),
            );
        }
        // The town view's drawing, handed on from the lot before.
        if self.street.is_some() {
            lot.town = self.lot.as_mut().and_then(|o| o.town.take()).or_else(|| {
                Some(client_render::town_view::TownView::new(
                    &renderer.gpu,
                    layouts,
                    set,
                ))
            });
            self.town_lots = None;
        }
    }
}
