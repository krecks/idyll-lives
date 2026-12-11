//! A lot drawn: its targets, the plan before a frame and the views of a frame.

use super::*;

impl Lot {
    /// The scene targets at `size`, made when it changes.
    fn targets(&mut self, gpu: &Gpu, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let make = |format, samples| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some("scene"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let picture = make(self.key.scene, 1);
        if self.post.resize(gpu, size, &picture) {
            // The contact map is a new texture: the maps groups again, and the bundles that bind them recorded again.
            let contact = self.post.contact_map();
            let lamps = self.lamp.as_ref().map(LampShadow::view);
            self.groups.maps = self.map_parts.group(gpu, self.sun.view(), lamps, contact);
            self.groups.caster_maps = self.map_parts.group(gpu, &self.no_sun, None, contact);
            self.core.cull.generation += 1;
        }
        // (With one sample the scene is drawn straight into the picture `present` reads.)
        let (colour, resolved) = if self.key.samples > 1 {
            (make(self.key.scene, self.key.samples), Some(picture))
        } else {
            (picture, None)
        };
        self.targets = Some(Targets {
            size,
            colour,
            resolved,
            depth: make(DEPTH, self.key.samples),
        });
    }

    /// Before the renderer's frame: the sun map's redraw for the light's way now, put to the budgeter (which keeps
    /// frames coming until it is drawn).
    pub fn plan(&mut self, budget: &mut crate::budget::Budget, light: &Light) {
        let mut lit = Lighting::default();
        lighting_at(light.minute, &LOOK, &mut lit);
        let d = &lit.sun_direction;
        self.sun
            .plan(budget, [-d.x as f32, -d.y as f32, -d.z as f32]);
    }

    /// The frame: the lot from `camera` lit as `light` says, the scene at `size` (the render size), shown on the
    /// canvas. Passes `compute` (the cull), `sun still` and `sun movers` (the map, where drawn again), `main`
    /// (opaque, then glass) and `present`.
    pub fn draw(&mut self, frame: &mut Frame, camera: &Camera, light: &Light, size: (u32, u32)) {
        self.draw_with(frame, camera, light, size, |_| 0);
    }

    /// `draw`, with `over` drawing into the main pass after the blended things (the overlays: films, the thing
    /// in hand's red copy, handles); it says how many draws it made.
    pub fn draw_with(
        &mut self,
        frame: &mut Frame,
        camera: &Camera,
        light: &Light,
        size: (u32, u32),
        over: impl FnOnce(&mut wgpu::RenderPass) -> u32,
    ) {
        self.draw_top(frame, camera, light, size, over, None);
    }

    /// `draw_with`, with `top` (the interface) in pass 14. An interface-only frame over an unchanged lot
    /// composes the kept picture again with the interface over it, and draws nothing else.
    pub fn draw_top(
        &mut self,
        frame: &mut Frame,
        camera: &Camera,
        light: &Light,
        size: (u32, u32),
        over: impl FnOnce(&mut wgpu::RenderPass) -> u32,
        top: Option<&mut dyn crate::post::Top>,
    ) {
        let canvas = frame.view;
        if frame.kind == crate::frame::Kind::Interface && self.same(camera, light, size) {
            let draws = self.post.finish_with(frame, canvas, top);
            frame.drew(draws);
            self.post_draws.1 = draws;
            return;
        }
        self.draw_full(frame, canvas, camera, light, size, over, top);
    }

    /// `draw_with`, the picture shown on `canvas` in place of the frame's (a preview's texture, `size` its own).
    pub fn draw_into(
        &mut self,
        frame: &mut Frame,
        canvas: &wgpu::TextureView,
        camera: &Camera,
        light: &Light,
        size: (u32, u32),
        over: impl FnOnce(&mut wgpu::RenderPass) -> u32,
    ) {
        self.draw_full(frame, canvas, camera, light, size, over, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_full(
        &mut self,
        frame: &mut Frame,
        canvas: &wgpu::TextureView,
        camera: &Camera,
        light: &Light,
        size: (u32, u32),
        over: impl FnOnce(&mut wgpu::RenderPass) -> u32,
        top: Option<&mut dyn crate::post::Top>,
    ) {
        let gpu = frame.gpu;
        self.now = frame.now;
        let mut lit = Lighting::default();
        if light.page {
            lit = self.stage.clone().unwrap_or_else(page_lighting);
        } else {
            lighting_at(light.minute, &LOOK, &mut lit);
            if self.weather.overcast > 0.001 {
                let oc = self.weather.overcast;
                use client_base::noise::lerp;
                lit.sun_intensity *= 1.0 - 0.58 * oc;
                let st = 0.30 * oc;
                lit.sun_color.r = lerp(lit.sun_color.r, 0.86, st);
                lit.sun_color.g = lerp(lit.sun_color.g, 0.90, st);
                lit.sun_color.b = lerp(lit.sun_color.b, 0.96, st);
                lit.sky_intensity *= 1.0 + 0.22 * oc;
                let kt = 0.45 * oc;
                lit.sky_color.r = lerp(lit.sky_color.r, 0.58, kt);
                lit.sky_color.g = lerp(lit.sky_color.g, 0.65, kt);
                lit.sky_color.b = lerp(lit.sky_color.b, 0.74, kt);
                lit.env_intensity *= 1.0 - 0.18 * oc;
            }
        }
        // (Scaled in the hour's light itself: the rooms' and the lamps' shares follow.)
        if let Some([sun, sky, env]) = self.mix {
            lit.sun_intensity *= sun;
            lit.sky_intensity *= sky;
            lit.env_intensity *= env;
        }
        let b = &mut self.block;
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let (proj, view) = (
            perspective(camera.fov, aspect, camera.near, camera.far),
            look_at(camera.eye, camera.target),
        );
        b.view_proj = mul(&proj, &view);
        let [x, y, z] = camera.eye;
        b.eye = [x, y, z, frame.wind_s as f32];
        b.set_light(&lit, &LOOK, None);
        b.set_extra(self.studio.as_ref().filter(|_| light.page));
        b.plants[0] = self.wind;
        if let Some(d) = self.daylight {
            b.sky[3] = d;
        }
        b.outdoor.set_light(&lit);
        b.outdoor.set_reach(self.sky_reach);
        self.outdoor_draws
            .frame(b, frame.shown_ms, &lit, light.page, self.outdoor.is_some());
        if !light.page && self.weather.overcast > 0.001 {
            b.cloud[3] = (b.cloud[3] * (1.0 + 0.35 * self.weather.overcast as f32)).min(0.55);
        }
        if let Some([density, from]) = light.fog {
            b.fog[3] = density;
            b.haze[0] = from;
        }
        b.set_sky(&self.sky_sh);
        b.set_size(size.0, size.1);
        b.set_shading(light.shading);
        b.set_diag(light.diag);
        b.rooms.set_walls(light.walls, camera.eye, camera.target);
        b.rooms.set_room_day(lit.lamps);
        b.rooms
            .set_under_light(under_light(&lit, b.rooms.under[3] > 0.5));
        // The sun map: what it draws in this frame, and its fit.
        let sun = [b.sun_dir[0], b.sun_dir[1], b.sun_dir[2]];
        let cores: Vec<&Core> = std::iter::once(&self.core).chain(&self.side).collect();
        let [still, movers] = self.sun.begin(frame, &cores, sun);
        let (sun_proj, texels, half, strength) = self.sun.block();
        b.set_sun_map(sun_proj, texels, half, strength);
        if light.page {
            // The pages: the fill from straight above, no haze, no fade at the sun map's edge.
            b.hemi = [0.0, 1.0, 0.0, 0.0];
            b.fog[3] = 0.0;
            b.sun_map[2] = 0.0;
        }
        frame.write(&self.frame_buffer, 0, bytemuck::bytes_of(&self.block));
        // The lamps' layers: what they draw in this frame, and the records with their shadows as they are now.
        let mut layers = [View::new(&[0.0; 16], [0.0; 3], 0, 0, cull::view::OFF); LAYERS];
        if let Some(lamp) = &mut self.lamp {
            layers = lamp.begin(frame, &self.lamp_rows, &self.lamp_lights, &self.block);
            let mut rows = std::mem::take(&mut self.lamp_scratch);
            rows.clone_from(&self.lamp_rows);
            lamp.apply(&mut rows, &self.lamp_lights);
            if rows != self.lamp_written {
                frame.write(&self.own[2], 0, bytemuck::cast_slice(&rows));
                std::mem::swap(&mut rows, &mut self.lamp_written);
            }
            self.lamp_scratch = rows;
        }
        // The mirrors (pass 7): which reflections draw now, their frame blocks and the glasses'.
        let told = self.drawn.is_some_and(|(_, l, _)| {
            (l.shading, l.diag, l.walls, l.page)
                == (light.shading, light.diag, light.walls, light.page)
        });
        self.mirrors.frame(
            gpu,
            frame.now,
            (&view, &proj),
            camera.eye,
            size,
            (light.minute, !told),
            self.residents.as_ref().map(Residents::mirror),
        );
        self.mirrors
            .write(frame, &self.block, &self.block.view_proj);
        self.targets(gpu, size);
        self.post.set(
            frame,
            &lit,
            &LOOK,
            light.diag,
            size,
            camera.near,
            camera.far,
            light
                .page
                .then(|| self.studio.as_ref().map_or(1.0, |s| s.contrast)),
        );

        if let Some(lawn) = &mut self.lawn {
            lawn.frame(frame, camera.eye, &flat(&self.block.view_proj), self.wind);
        }
        let main = View::new(
            &flat(&self.block.view_proj),
            camera.eye,
            flags::SHOWN,
            self.main_skip(),
            0,
        );
        let [l0, l1, l2, l3] = layers;
        // (The pre-pass sees what the main view sees: its bundles are its own, its lists the main view's
        // (`Draws::share`), so the cull leaves it out.)
        let pre = View {
            flags: main.flags | cull::view::OFF,
            ..main
        };
        let views = [main, still, movers, pre, l0, l1, l2, l3];
        let [m0, m1] = self.mirrors.views();
        let views = [
            views[0], views[1], views[2], views[3], views[4], views[5], views[6], views[7], m0, m1,
        ];
        let (residents, lawn) = (self.residents.as_ref(), self.lawn.as_ref());
        // (The side core's uploads first; its cull in the same compute pass.)
        if let Some(side) = &mut self.side {
            let t0 = (gpu.hooks.now)();
            side.upload(&gpu.device, &views, |buffer, offset, data| {
                frame.write(buffer, offset, data)
            });
            self.side_ms[0] = self.side_ms[0].max((gpu.hooks.now)() - t0);
        }
        let side = self.side.as_ref();
        self.core.compute(frame, &views, |pass| {
            if let Some(r) = residents {
                r.dispatch(pass);
            }
            // (The blades' cull: in the frame's one compute pass.)
            if let Some(l) = lawn {
                l.dispatch(pass);
            }
            if let Some(side) = side {
                side.dispatch(pass);
            }
        });
        if let Some(r) = &mut self.residents {
            r.dispatched();
        }
        let generation = self.core.generation();
        if self.groups.data.as_ref().map(|d| d.0) != Some(generation) {
            let visible = self
                .core
                .cull
                .visible
                .as_ref()
                .expect("made by the cull's upload");
            let entries = [
                self.core.instances.table.buffer.as_entire_binding(),
                visible.as_entire_binding(),
                self.own[0].as_entire_binding(),
                self.own[1].as_entire_binding(),
                self.own[2].as_entire_binding(),
                // (The residents' arena once they have one: its making moves the core's generation on.)
                self.residents
                    .as_ref()
                    .and_then(Residents::arena)
                    .unwrap_or(&self.own[3])
                    .as_entire_binding(),
            ];
            self.groups.data = Some((generation, group(gpu, &self.data_layout, &entries)));
        }
        if let Some(side) = &self.side {
            let generation = side.generation();
            if self.side_data.as_ref().map(|d| d.0) != Some(generation) {
                let visible = side
                    .cull
                    .visible
                    .as_ref()
                    .expect("made by the cull's upload");
                let entries = [
                    side.instances.table.buffer.as_entire_binding(),
                    visible.as_entire_binding(),
                    self.own[0].as_entire_binding(),
                    self.own[1].as_entire_binding(),
                    self.own[2].as_entire_binding(),
                    self.residents
                        .as_ref()
                        .and_then(Residents::arena)
                        .unwrap_or(&self.own[3])
                        .as_entire_binding(),
                ];
                self.side_data = Some((generation, group(gpu, &self.data_layout, &entries)));
            }
        }
        let Lot {
            core,
            pipes,
            groups,
            targets,
            post,
            key,
            sun,
            mirrors,
            lamp,
            residents,
            sky,
            ground,
            lawn,
            town,
            outdoor,
            outdoor_draws,
            side,
            side_data,
            side_ms,
            ..
        } = self;
        let targets = targets.as_ref().expect("made");
        let rec = Rec {
            pipes,
            groups,
            mirrors,
            residents: residents.as_ref(),
            data: &groups.data.as_ref().expect("made").1,
            key: *key,
            ground: ground.as_ref(),
            outdoor: outdoor.as_ref(),
        };
        // The side core's draws beside the core's, with its own data group (`Lot::side`).
        let side_rec = side_data.as_ref().map(|(_, data)| Rec {
            pipes,
            groups,
            mirrors,
            residents: residents.as_ref(),
            data,
            key: *key,
            ground: ground.as_ref(),
            outdoor: outdoor.as_ref(),
        });
        let mut side = side.as_mut().zip(side_rec.as_ref());
        let mut both = |core: &mut Core,
                        side: &mut Option<(&mut Core, &Rec)>,
                        pass: &mut wgpu::RenderPass,
                        view: usize,
                        phase: usize| {
            let mut issued = core.draw(&gpu.device, pass, view, phase, &rec);
            if let Some((s, r)) = side {
                let t0 = (gpu.hooks.now)();
                let more = s.draw(&gpu.device, pass, view, phase, *r);
                side_ms[1] = side_ms[1].max((gpu.hooks.now)() - t0);
                issued.draws += more.draws;
                issued.bundles += more.bundles;
                issued.rerecorded += more.rerecorded;
            }
            issued
        };
        let mut rerecorded = 0;
        sun.draw(frame, |pass, view| {
            let issued = both(core, &mut side, pass, SUN + view, 0);
            rerecorded += issued.rerecorded;
            issued
        });
        let sun_draws = sun.draws.0 + sun.draws.1;
        // Pass 6: the lamps' layers drawn in this frame.
        let mut lamp_draws = 0;
        if let Some(lamp) = lamp {
            lamp.draw(frame, |pass, k| {
                let issued = core.draw(&gpu.device, pass, LAMP + k, 0, &rec);
                rerecorded += issued.rerecorded;
                issued
            });
            lamp_draws = lamp.draws;
        }
        let clear = if let Some(c) = self.clear {
            c
        } else if light.page {
            page_clear(lit.exposure)
        } else {
            crate::units::clear_colour(&lit)
        };
        // (The views that show the colour itself draw it encoded: `fog.wgsl` `shown`.)
        let clear = if self.block.look[2] >= 4.0 {
            clear.map(|c| c.max(0.0).powf(1.0 / 2.2))
        } else {
            clear
        };
        // Pass 7: the reflections drawn now, each into its glass's rectangle.
        let (mut mirror_draws, mut last) = (0, None);
        for s in mirrors.drawing() {
            let mut pass = mirrors.pass(frame, s, clear);
            let mut draws = 0;
            for phase in 0..PHASES {
                let issued = both(core, &mut side, &mut pass, MIRROR + s, phase);
                rerecorded += issued.rerecorded;
                draws += issued.draws;
            }
            mirror_draws += draws;
            last = Some(draws);
        }
        // Passes 9 and 10: the depth pre-pass (1×, stored: the occlusion reads it), then contact shading.
        let mut pre_draws = 0;
        if let Some(depth) = post.prepass_depth().filter(|_| post.prepass_due()) {
            let mut pass = frame.pass(
                "prepass",
                wgpu::RenderPassDescriptor {
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            let issued = both(core, &mut side, &mut pass, PRE, 0);
            rerecorded += issued.rerecorded;
            pre_draws += issued.draws;
        }
        post.contact(frame);
        let main_draws = {
            let mut pass = frame.pass(
                "main",
                wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.colour,
                        depth_slice: None,
                        resolve_target: targets.resolved.as_ref(),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: clear[0],
                                g: clear[1],
                                b: clear[2],
                                a: 1.0,
                            }),
                            store: if targets.resolved.is_some() {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: if self.keep_depth {
                                wgpu::StoreOp::Store
                            } else {
                                wgpu::StoreOp::Discard
                            },
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            let mut draws = 0;
            for phase in 0..PHASES {
                let issued = both(core, &mut side, &mut pass, MAIN, phase);
                rerecorded += issued.rerecorded;
                draws += issued.draws;
                if phase == GROUND_PHASE {
                    // (The lawn and the glasses are opaque: after the opaque things, before the blended ones.)
                    if let Some(l) = lawn {
                        draws += l.draw(&mut pass, [&groups.frame, rec.data, &groups.maps], false);
                    }
                    if let Some(t) = town {
                        draws += t.draw(&mut pass, &groups.frame, &groups.maps);
                    }
                    draws += mirrors.glass(&mut pass);
                    // The sky where nothing nearer is (not on the dev pages' stage), then its clouds' band and the
                    // landscape's curtain, before the water and the other blended things.
                    if let Some((pipeline, frame_group)) = sky.as_ref().filter(|_| !light.page) {
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, frame_group, &[]);
                        pass.draw(0..crate::units::SKY_VERTICES, 0..1);
                        draws += 1;
                        let scene = [&groups.frame, rec.data, &groups.maps];
                        draws +=
                            outdoor_draws.draw(&mut pass, frame_group, scene, outdoor.as_ref());
                    }
                }
            }
            draws + over(&mut pass)
        };
        if let Some(d) = last {
            mirrors.draws = d;
        }
        let post_draws = post.finish_with(frame, canvas, top);
        frame.drew(main_draws + sun_draws + lamp_draws + pre_draws + post_draws + mirror_draws);
        frame.views_drew(lamp_draws, pre_draws, mirror_draws);
        for _ in 0..rerecorded {
            frame.rerecorded();
        }
        self.draws = (main_draws, sun_draws);
        self.post_draws = (pre_draws, post_draws);
        self.drawn = Some((*camera, *light, size));
    }
}
