//! A lot made from its scene, and its templates and placements added to.

use super::*;

impl Lot {
    /// The lot of `scene` on `gpu`, drawn with the session's `set` (best made: `Set::ready`), its maps from `maps` (a
    /// name `Scene::maps` gives and its file, shared: the owner may keep a file read for the next lot). `centre`, `reach`: the sphere the lot is in; `sun`: the sun's map,
    /// its square set.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        scene: &Scene,
        maps: &[(String, std::rc::Rc<Ktx2>)],
        centre: [f32; 3],
        reach: f32,
        sun: SunShadow,
    ) -> Result<Lot, String> {
        if !gpu
            .features
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
        {
            // shortcut: the core's fallback binds its own group 1, the scene layout's data group; the surfaces need
            // a first-row read to draw without `indirect-first-instance` (an open point).
            return Err(
                "the lot is drawn with indirect-first-instance, which this GPU lacks".into(),
            );
        }
        if !gpu
            .features
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        {
            return Err(
                "the lot's maps are BC7, and this GPU has no texture-compression-bc".into(),
            );
        }
        let key = set.key;
        let steps = cull::STEPS
            .map(|(name, ..)| set.compute(pipelines::find_compute(name).expect("the cull's rows")));
        let parts = || scene.templates.iter().flatten();
        let mut core = Core::with(
            gpu,
            &Config {
                views: VIEWS as u32,
                phases: PHASES as u32,
                cluster_tris: CLUSTER_TRIS,
                // (Room for what is added in play: Build mode's previews, the thing in hand; `Lot::add`.)
                vertices: parts().map(|p| p.vertices.len() as u32).sum::<u32>() + ADDED_VERTICES,
                indices: parts().map(|p| p.indices.len() as u32).sum::<u32>() + ADDED_VERTICES * 3,
                instances: (scene.placed.len() as u32 * 2).max(64) + 256,
                first_instance: None,
            },
            cull::Cull::with(&gpu.device, VIEWS as u32, steps.clone()),
        );
        core.draws.share(PRE, MAIN);
        // A template's parts, each its mesh and kind (every one an indexed batch: no surface row pulls clusters).
        let mut meshes: Vec<Vec<(u32, Kind)>> = Vec::with_capacity(scene.templates.len());
        for parts in &scene.templates {
            let mut ids = Vec::with_capacity(parts.len());
            for part in parts.iter().filter(|p| !p.indices.is_empty()) {
                let id = core
                    .meshes
                    .add(gpu, None, &part.vertices, &part.indices, false, true)
                    .ok_or("the mesh buffers are full")?;
                if !part.cuts.is_empty() {
                    core.meshes.set_cuts(gpu, id, &part.cuts);
                }
                ids.push((id, part.kind));
            }
            meshes.push(ids);
        }
        // The region's sphere holds every member (the ground reaches past the lot).
        let radius = scene_radius(&core, &meshes, &scene.placed, centre, reach);
        let region = core
            .draws
            .add_region([centre[0], centre[1], centre[2], radius]);
        let placed = scene
            .placed
            .iter()
            .map(|p| {
                place(
                    &mut core,
                    region,
                    &meshes[p.template],
                    p.rows,
                    p.flags,
                    (p.colour, p.extra),
                )
            })
            .collect();

        // The maps: an array a size class, layer 0 white; each slot's maps at their layers (`SMALL`: in the small one).
        let mut missing = Vec::new();
        let mut names: [Vec<&String>; 2] = [Vec::new(), Vec::new()];
        let mut layers: HashMap<String, u32> = HashMap::new();
        for name in scene
            .surfaces
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal, &s.arm])
            .flatten()
        {
            if layers.contains_key(name) {
                continue;
            }
            let fits = maps
                .iter()
                .find(|(n, _)| n == name)
                .and_then(|(_, f)| size_class(f));
            let layer = match fits {
                Some(class) => {
                    names[class].push(name);
                    names[class].len() as u32 | [0, SMALL][class]
                }
                None => {
                    missing.push(name.clone());
                    0
                }
            };
            layers.insert(name.clone(), layer);
        }
        let used = [names[0].len() as u32, names[1].len() as u32];
        let cap = [used[0] + 1, used[1] + 1];
        let [(big_tex, big), (small_tex, small)] = [0, 1].map(|class| {
            let label = ["lot maps 1024", "lot maps 512"][class];
            map_array(gpu, MAP_SIZES[class], cap[class], label)
        });
        for (texture, names) in [&big_tex, &small_tex].into_iter().zip(&names) {
            for (at, name) in names.iter().enumerate() {
                let file = &maps
                    .iter()
                    .find(|(n, _)| n == *name)
                    .expect("found above")
                    .1;
                let put = put_map(gpu, texture, at as u32 + 1, file);
                debug_assert!(put, "{name} fits its array");
            }
        }
        let layer = |name: &Option<String>| name.as_ref().map_or(0, |n| layers[n]);
        let mut material_rows: Vec<MaterialRow> = scene
            .surfaces
            .iter()
            .map(|s| MaterialRow::of(s, layer(&s.albedo), layer(&s.normal), layer(&s.arm)))
            .collect();
        for (k, &(slot, uv)) in scene.cards.iter().enumerate() {
            let row = &mut material_rows[usize::from(slot)];
            (row.uv, row.layers[0]) = (uv, (k * crate::plants::cards::BANDS) as u32);
        }
        let (cards, card_view, card_smp, card_bytes) =
            crate::plants::bake::array(gpu, scene.cards.len());
        let maps_bytes: u64 = (0..2)
            .map(|class| {
                let per_layer: u64 = (0..levels(MAP_SIZES[class]))
                    .map(|l| u64::from(blocks(MAP_SIZES[class], l)).pow(2) * 16)
                    .sum();
                per_layer * u64::from(cap[class])
            })
            .sum::<u64>()
            + card_bytes;

        let storage = |label: &str, bytes: &[u8]| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(64).next_multiple_of(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        let mat_cap = material_rows.len().max(1);
        let surface_bytes = (mat_cap * size_of::<MaterialRow>()) as u64;
        let own0 = {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lot materials"),
                size: surface_bytes.max(64).next_multiple_of(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue
                .write_buffer(&buffer, 0, bytemuck::cast_slice(&material_rows));
            buffer
        };
        let surface_cap =
            (surface_bytes.max(64).next_multiple_of(16) as usize) / size_of::<MaterialRow>();
        // (Every room the open sky's without lamps until `set_lamps`; an empty arena: no residents yet.)
        let own = [
            own0,
            storage(
                "lot rooms",
                bytemuck::cast_slice(&room_rows(&Default::default())),
            ),
            storage(
                "lot lamps",
                bytemuck::cast_slice(&[lamps::LampRow::default(); lamps::MANY]),
            ),
            storage("lot arena", &[0; 16]),
        ];
        let uniform = |label: &str, size: usize| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame_buffer = uniform("frame block", size_of::<FrameBlock>());

        let texture = |format, side, label| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        // What the sun pass binds in the sun map's place (it cannot be read while it is drawn).
        let no_sun = texture(DEPTH, 1, "no sun map").create_view(&Default::default());
        let lamp_maps = texture(DEPTH, 1, "lamp maps").create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let mut block = FrameBlock::default();
        let mut room_map = RoomMaskMap::new(gpu);
        room_map.show(
            gpu,
            scene.rooms.as_ref(),
            scene.dark.as_ref(),
            &mut block.rooms,
        );
        let room_mask = room_map.view.clone();
        let smp = crate::assets::textures::sampler(&gpu.device, set.key.anisotropy);
        // The sun map's compare as `lit.wgsl` reads it: reversed-Z, lit where the surface is no farther.
        let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let post = Post::new(gpu, layouts, set, &LOOK)?;
        let sky = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky atlas"),
            size: wgpu::Extent3d {
                width: sky::SIDE,
                height: sky::SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // (No contact shading: a white texel.)
        let white = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("no contact"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let white_view = white.create_view(&Default::default());
        let map_parts = MapParts {
            sky_view: sky.create_view(&Default::default()),
            sky,
            layout: layouts.scene[2].clone(),
            big_tex,
            small_tex,
            big,
            small,
            layers,
            used,
            cap,
            white: white_view.clone(),
            smp,
            lamp_maps,
            cmp,
            room_mask,
            clouds: crate::sky::cloud_map(gpu),
            cards: card_view,
            card_smp,
        };
        let groups = Groups {
            frame: group(gpu, &layouts.scene[0], &[frame_buffer.as_entire_binding()]),
            maps: map_parts.group(gpu, sun.view(), None, post.contact_map()),
            caster_maps: map_parts.group(gpu, &no_sun, None, post.contact_map()),
            mirror_maps: map_parts.group(gpu, sun.view(), None, &white_view),
            lamps: Vec::new(),
            data: None,
        };
        let row = |name: &str, pass: Pass| pipelines::find(name, pass).map(|r| set.render(r));
        // (A pass draws the kinds it has a row for: the casters in the sun map and the pre-pass; the lamps' shadows
        // are cast by the opaque and the cut-out things.)
        let rows = |pass: Pass, of: &dyn Fn(Kind) -> bool| {
            KINDS.map(|k| of(k).then(|| row(ROWS[k as usize], pass)).flatten())
        };
        let pipes = [
            rows(Pass::Main, &|_| true),
            rows(Pass::Sun, &Kind::casts),
            // (The depth contact shading is made from: not the land, the lawn or the plants, which take none and are
            // left out of it; a fence's foot shades.)
            rows(Pass::Prepass, &|k| {
                key.prepass && matches!(k, Kind::Opaque | Kind::Cutout | Kind::House)
            }),
            rows(Pass::Mirror, &|_| true),
            rows(Pass::Lamp, &|k| {
                key.lamp_shadows
                    && matches!(
                        k,
                        Kind::Opaque | Kind::Cutout | Kind::Trunk | Kind::Foliage | Kind::Leaves
                    )
            }),
        ];
        // The glasses: each face of a copy's template, in the world; and the placement each is of.
        let (mirror_of, faces) = scene_mirrors(scene);
        let mirrors = Mirrors::new(gpu, layouts, set, key, &faces, scene.mirror_quality);
        let (geometry, rest) = core.bytes();
        let house_preview = pipelines::find("house_preview", Pass::Main).map(|r| set.render(r));
        let sky = row("sky", Pass::Main).map(|p| {
            (
                p,
                group(gpu, &layouts.lines, &[frame_buffer.as_entire_binding()]),
            )
        });
        Ok(Lot {
            core,
            residents: None,
            lawn: None,
            town: None,
            mix: None,
            weather: client_base::weather::WeatherState::default(),
            wind: 1.0,
            daylight: None,
            sky_reach: crate::units::SKY_RADIUS,
            stage: None,
            studio: None,
            clear: None,
            keep_depth: false,
            sky_sh: SKY_SH,
            region,
            placed,
            house_preview,
            key,
            pipes,
            mirrors,
            mirror_of,
            post,
            data_layout: layouts.scene[1].clone(),
            map_parts,
            surface_rows: material_rows,
            surface_cap,
            cards,
            groups,
            own,
            frame_buffer,
            sky,
            no_sun,
            sun,
            lamp: None,
            lamp_rows: Vec::new(),
            lamp_lights: Vec::new(),
            lamp_written: Vec::new(),
            lamp_scratch: Vec::new(),
            now: 0.0,
            targets: None,
            block,
            room_map,
            drawn: None,
            bytes: (geometry, maps_bytes, rest),
            draws: (0, 0),
            post_draws: (0, 0),
            missing,
            side: None,
            side_ms: [0.0; 2],
            side_data: None,
            cull_steps: steps,
            meshes,
            ground: None,
            outdoor: None,
            outdoor_draws: crate::sky::Outdoor::new(row("clouds", Pass::Main)),
            menus: false,
        })
    }

    /// A new copy of `scene`'s template `template` at `m` with `flags`; its placement.
    /// Uploads any needed maps in `surfaces`, growing the map array textures when needed.
    /// When `preserve` is false (studio model swap), existing layers are cleared without copying.
    fn ensure_maps(
        &mut self,
        gpu: &Gpu,
        surfaces: &[Surface],
        find_map: &dyn Fn(&str) -> Option<std::rc::Rc<crate::assets::ktx2::Ktx2>>,
        preserve: bool,
    ) {
        if !preserve {
            self.map_parts.layers.clear();
            self.map_parts.used = [0, 0];
            self.missing.clear();
        }
        let mut to_add: [Vec<std::rc::Rc<crate::assets::ktx2::Ktx2>>; 2] = [Vec::new(), Vec::new()];
        for name in surfaces
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal, &s.arm])
            .flatten()
        {
            if self.map_parts.layers.contains_key(name.as_str()) {
                continue;
            }
            let fits = find_map(name).and_then(|f| size_class(&f).map(|c| (c, f)));
            match fits {
                Some((class, file)) => {
                    let next = self.map_parts.used[class] + to_add[class].len() as u32 + 1;
                    let layer = next | [0, SMALL][class];
                    self.map_parts.layers.insert(name.clone(), layer);
                    to_add[class].push(file);
                }
                None => {
                    self.missing.push(name.clone());
                    self.map_parts.layers.insert(name.clone(), 0);
                }
            }
        }
        let mut rebound = false;
        let mut encoder = None::<wgpu::CommandEncoder>;
        for class in 0..2 {
            let needed = self.map_parts.used[class] + to_add[class].len() as u32 + 1;
            if needed > self.map_parts.cap[class] {
                let new_cap = if preserve {
                    (needed * 2).max(16)
                } else {
                    needed.max(16)
                };
                let size = MAP_SIZES[class];
                let label = ["lot maps 1024", "lot maps 512"][class];
                let (new_tex, new_view) = map_array(gpu, size, new_cap, label);
                let old_used = self.map_parts.used[class];
                if preserve && old_used > 0 {
                    let old_tex = if class == 0 {
                        &self.map_parts.big_tex
                    } else {
                        &self.map_parts.small_tex
                    };
                    let enc = encoder.get_or_insert_with(|| {
                        gpu.device.create_command_encoder(&Default::default())
                    });
                    for level in 0..levels(size) {
                        let b = blocks(size, level) * 4;
                        enc.copy_texture_to_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture: old_tex,
                                mip_level: level,
                                origin: wgpu::Origin3d { x: 0, y: 0, z: 1 },
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::TexelCopyTextureInfo {
                                texture: &new_tex,
                                mip_level: level,
                                origin: wgpu::Origin3d { x: 0, y: 0, z: 1 },
                                aspect: wgpu::TextureAspect::All,
                            },
                            wgpu::Extent3d {
                                width: b,
                                height: b,
                                depth_or_array_layers: old_used,
                            },
                        );
                    }
                }
                if class == 0 {
                    self.map_parts.big_tex = new_tex;
                    self.map_parts.big = new_view;
                } else {
                    self.map_parts.small_tex = new_tex;
                    self.map_parts.small = new_view;
                }
                self.map_parts.cap[class] = new_cap;
                rebound = true;
            }
            let tex = if class == 0 {
                &self.map_parts.big_tex
            } else {
                &self.map_parts.small_tex
            };
            let base = self.map_parts.used[class];
            for (i, file) in to_add[class].iter().enumerate() {
                let put = put_map(gpu, tex, base + i as u32 + 1, file);
                debug_assert!(put, "map fits its array");
            }
            self.map_parts.used[class] = base + to_add[class].len() as u32;
        }
        if let Some(enc) = encoder {
            gpu.queue.submit([enc.finish()]);
        }
        if rebound {
            let lamp = self.lamp.as_ref().map(LampShadow::view);
            self.groups.maps =
                self.map_parts
                    .group(gpu, self.sun.view(), lamp, self.post.contact_map());
            self.groups.caster_maps =
                self.map_parts
                    .group(gpu, &self.no_sun, None, self.post.contact_map());
            self.groups.mirror_maps =
                self.map_parts
                    .group(gpu, self.sun.view(), None, &self.map_parts.white);
            self.core.cull.generation += 1;
            self.rerecord();
        }
    }

    fn write_surfaces(&mut self, gpu: &Gpu, start_row: usize) {
        if self.surface_rows.len() > self.surface_cap {
            let new_cap = (self.surface_rows.len() * 2).max(64);
            let bytes = (new_cap * size_of::<MaterialRow>()) as u64;
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lot materials"),
                size: bytes.max(64).next_multiple_of(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue
                .write_buffer(&buffer, 0, bytemuck::cast_slice(&self.surface_rows));
            self.own[0] = buffer;
            self.surface_cap =
                (bytes.max(64).next_multiple_of(16) as usize) / size_of::<MaterialRow>();
            self.groups.data = None;
            self.side_data = None;
            self.rerecord();
        } else if start_row < self.surface_rows.len() {
            gpu.queue.write_buffer(
                &self.own[0],
                (start_row * size_of::<MaterialRow>()) as u64,
                bytemuck::cast_slice(&self.surface_rows[start_row..]),
            );
        }
    }

    /// Appends new surfaces and any unseen BC7 maps into the lot, returning the first assigned material slot.
    pub fn push_surfaces(
        &mut self,
        gpu: &Gpu,
        surfaces: &[Surface],
        find_map: &dyn Fn(&str) -> Option<std::rc::Rc<crate::assets::ktx2::Ktx2>>,
    ) -> u16 {
        let base = self.surface_rows.len() as u16;
        if surfaces.is_empty() {
            return base;
        }
        self.ensure_maps(gpu, surfaces, find_map, true);
        let start = self.surface_rows.len();
        for s in surfaces {
            let layer = |name: &Option<String>| {
                name.as_ref()
                    .and_then(|n| self.map_parts.layers.get(n).copied())
                    .unwrap_or(0)
            };
            self.surface_rows.push(MaterialRow::of(
                s,
                layer(&s.albedo),
                layer(&s.normal),
                layer(&s.arm),
            ));
        }
        self.write_surfaces(gpu, start);
        self.drawn = None;
        base
    }

    /// Adds a batch of templates into the lot's mesh pool atomically, returning their assigned indices.
    pub fn add_templates(
        &mut self,
        gpu: &Gpu,
        templates: &[Vec<Part>],
    ) -> Result<Vec<usize>, String> {
        let mut added = Vec::with_capacity(templates.len());
        for parts in templates {
            match add_template_meshes(&mut self.core, gpu, parts) {
                Some(ids) => added.push(ids),
                None => {
                    for rollback in added {
                        for (mesh, _) in rollback {
                            self.core.meshes.remove(mesh, None);
                        }
                    }
                    return Err("the mesh buffers are full".into());
                }
            }
        }
        let base = self.meshes.len();
        let indices = (base..base + added.len()).collect();
        self.meshes.extend(added);
        self.drawn = None;
        Ok(indices)
    }

    /// Replaces the single model in a studio lot (`ItemStudio`) without recreating pipelines, `Post`, `Core`, or `Sky`.
    #[allow(clippy::too_many_arguments)]
    pub fn replace_studio(
        &mut self,
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        scene: &Scene,
        maps: &[(String, std::rc::Rc<crate::assets::ktx2::Ktx2>)],
        centre: [f32; 3],
        reach: f32,
    ) -> Result<(), String> {
        let mut meshes = Vec::with_capacity(scene.templates.len());
        // Add new meshes before removing or remove old first? Removing old first returns space to free lists.
        for ids in self.placed.drain(..) {
            for id in ids {
                self.core.draws.unplace(self.region, id);
                self.core.instances.remove(id);
            }
        }
        for old in self.meshes.drain(..) {
            for (mesh, _) in old {
                self.core.meshes.remove(mesh, None);
            }
        }
        for parts in &scene.templates {
            match add_template_meshes(&mut self.core, gpu, parts) {
                Some(ids) => meshes.push(ids),
                None => {
                    for rollback in meshes {
                        for (mesh, _) in rollback {
                            self.core.meshes.remove(mesh, None);
                        }
                    }
                    return Err("the mesh buffers are full".into());
                }
            }
        }
        let radius = scene_radius(&self.core, &meshes, &scene.placed, centre, reach);
        self.core
            .draws
            .set_sphere(self.region, [centre[0], centre[1], centre[2], radius]);
        let placed = scene
            .placed
            .iter()
            .map(|p| {
                place(
                    &mut self.core,
                    self.region,
                    &meshes[p.template],
                    p.rows,
                    p.flags,
                    (p.colour, p.extra),
                )
            })
            .collect();
        self.meshes = meshes;
        self.placed = placed;

        self.ensure_maps(
            gpu,
            &scene.surfaces,
            &|name| maps.iter().find(|(k, _)| k == name).map(|(_, f)| f.clone()),
            false,
        );
        self.surface_rows.clear();
        for s in &scene.surfaces {
            let layer = |name: &Option<String>| {
                name.as_ref()
                    .and_then(|n| self.map_parts.layers.get(n).copied())
                    .unwrap_or(0)
            };
            self.surface_rows.push(MaterialRow::of(
                s,
                layer(&s.albedo),
                layer(&s.normal),
                layer(&s.arm),
            ));
        }
        self.write_surfaces(gpu, 0);

        if !scene.mirrors.is_empty() || !self.mirror_of.is_empty() {
            let (mirror_of, faces) = scene_mirrors(scene);
            self.mirror_of = mirror_of;
            self.mirrors = Mirrors::new(gpu, layouts, set, self.key, &faces, scene.mirror_quality);
        }
        self.drawn = None;
        Ok(())
    }

    /// What a template's placement draws (mirrors, meshes). Use `add_placement` for another copy of it.
    pub fn add_placement(&mut self, template: usize, m: &[f32; 16], flags: u32) -> usize {
        let ids = place(
            &mut self.core,
            self.region,
            &self.meshes[template],
            InstanceRow::rows_of(m),
            flags,
            (u32::MAX, 0),
        );
        self.placed.push(ids);
        if flags & flags::CASTS_SUN != 0 {
            self.sun.moved(false);
        }
        if let Some(lamp) = &mut self.lamp
            && flags & flags::CASTS_LAMP != 0
        {
            lamp.moved(true, self.now);
        }
        self.drawn = None;
        self.placed.len() - 1
    }

    /// Placement `placement` goes (its number is not used again).
    pub fn remove_placement(&mut self, placement: usize) {
        for id in std::mem::take(&mut self.placed[placement]) {
            if self.core.instances.get(id).flags & flags::CASTS_SUN != 0 {
                self.sun.moved(false);
            }
            if let Some(lamp) = &mut self.lamp
                && self.core.instances.get(id).flags & flags::CASTS_LAMP != 0
            {
                lamp.moved(true, self.now);
            }
            self.core.draws.unplace(self.region, id);
            self.core.instances.remove(id);
        }
        self.drawn = None;
    }
}
