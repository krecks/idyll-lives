//! The player's input and what a frame does: the focus switch's times, the roaming camera's share and the bench's title.

use super::*;

impl LotView {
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
        // on the walls that drop (on the storey in view: those under it stand whole).
        let cut = (
            client_render::rooms::cut_bits(walls, camera.eye, camera.target),
            walls == WallMode::Down,
        );
        let storey = self.storey_shown.unwrap_or(0.0);
        if self.cut != Some((cut, storey))
            && let Some(c) = &mut self.contents
        {
            self.cut = Some((cut, storey));
            c.objects.cut_wall_items(cut.0, cut.1, storey, None);
            c.apply(lot);
        }
        // (The street's share of the lot stands on the ground: whole under an upper storey in view.)
        let ground = (cut.0, cut.1, client_base::storeys::walls_up(0.0, storey));
        self.street_frame(
            renderer,
            &camera,
            &light,
            ground,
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
}
