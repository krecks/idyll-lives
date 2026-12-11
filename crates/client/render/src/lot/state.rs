//! A lot's state set from outside: lamps, picture, placements, weather, sky, dig, rooms and glow.

use super::*;

impl Lot {
    /// The lamps lighting now (`lamps::light`): their records and the rooms' rows; the next frame draws.
    pub fn set_lamps(&mut self, gpu: &Gpu, lit: &lamps::Lit) {
        let n = lit.lamps.len().min(lamps::MANY);
        self.lamp_rows.clone_from(&lit.lamps);
        self.lamp_rows.truncate(n);
        self.lamp_lights.clone_from(&lit.light);
        self.lamp_lights.truncate(n);
        self.lamp_written.clone_from(&self.lamp_rows);
        if let Some(l) = &self.lamp {
            l.apply(&mut self.lamp_written, &self.lamp_lights);
        }
        gpu.queue
            .write_buffer(&self.own[2], 0, bytemuck::cast_slice(&self.lamp_written));
        gpu.queue
            .write_buffer(&self.own[1], 0, bytemuck::cast_slice(&lit.rooms));
        self.block.rooms.set_room_bounce(lamps::room_bounce());
        self.drawn = None;
    }

    /// The lamps' shadow layers: the maps group binds them, each layer's frame group is taken; the next frame
    /// draws.
    pub fn set_lamp_shadow(&mut self, gpu: &Gpu, lamp: LampShadow) {
        self.groups.lamps = (0..lamp.count())
            .filter_map(|k| lamp.frame_group(k).cloned())
            .collect();
        self.groups.maps = self.map_parts.group(
            gpu,
            self.sun.view(),
            Some(lamp.view()),
            self.post.contact_map(),
        );
        self.core.cull.generation += 1;
        self.lamp = Some(lamp);
        self.drawn = None;
    }

    /// The lot gives way to one built again (another lot in view, or a change that cannot be patched), which
    /// takes over what a session makes once: the sun's map and the lamps' layers (the budgeter's jobs are theirs:
    /// new ones a build would fill its 64), and the picture's own targets (`set_picture`). The rest is dropped.
    pub fn into_parts(self) -> (SunShadow, Option<LampShadow>, Picture) {
        let picture = Picture {
            post: self.post,
            targets: self.targets,
            side: self.side,
        };
        (self.sun, self.lamp, picture)
    }

    /// The last lot's picture targets in this one's place (before `set_lamp_shadow`): nothing the size of the
    /// picture is made again for a lot built again.
    pub fn set_picture(&mut self, gpu: &Gpu, picture: Picture) {
        (self.post, self.targets) = (picture.post, picture.targets);
        self.side = picture.side;
        if let Some(side) = &mut self.side {
            // (Its bundles hold the last lot's bind groups: recorded again.)
            side.stale();
        }
        let contact = self.post.contact_map();
        self.groups.maps = self.map_parts.group(gpu, self.sun.view(), None, contact);
        self.groups.caster_maps = self.map_parts.group(gpu, &self.no_sun, None, contact);
        self.core.cull.generation += 1;
        self.drawn = None;
    }

    /// The lamps' shadows changed (a fade, a layer taken): the next frame draws.
    pub fn lamps_changed(&mut self) {
        self.drawn = None;
    }

    /// Moves placement `placement` (of `Scene::placed`, or `add`) to `m` (column-major); the next frame draws it.
    pub fn set_placement(&mut self, placement: usize, m: &[f32; 16]) {
        let rows = InstanceRow::rows_of(m);
        let mut casts = false;
        for &id in &self.placed[placement] {
            // (The sun's map is told: the picture again for a still caster, what moves for a moving part.)
            self.sun.set_transform(&mut self.core, id, rows, false);
            casts |= self.core.instances.get(id).flags & flags::CASTS_LAMP != 0;
        }
        // (A moving part's layers again at the lamps' rate.)
        if let Some(lamp) = &mut self.lamp
            && casts
        {
            lamp.moved(false, self.now);
        }
        self.drawn = None;
    }

    /// Placement `placement` out of sight (or shown again) as its instances' own `HIDDEN`: a veil over it still
    /// hides it (a thing ridden off: `Contents::hide_ridden`).
    pub fn set_placement_hidden(&mut self, placement: usize, hidden: bool) {
        for (glass, _) in (self.mirror_of.iter().enumerate()).filter(|(_, p)| **p == placement) {
            self.mirrors.set_hidden(glass, hidden);
        }
        for &id in &self.placed[placement] {
            self.core.instances.set_hidden(id, hidden);
        }
        self.sun.moved(false);
        self.drawn = None;
    }

    /// The glass that went with placement `from` goes with `to` (its thing placed again: `Contents::patch_objects`;
    /// placements are never reused, so `to` is no old one).
    pub fn move_mirrors(&mut self, from: usize, to: usize) {
        for p in self.mirror_of.iter_mut().filter(|p| **p == from) {
            *p = to;
        }
    }

    /// Whether a frame from `camera` with `light` at `size` would draw what was drawn last (nothing to draw).
    pub fn same(&self, camera: &Camera, light: &Light, size: (u32, u32)) -> bool {
        // (A reflection marked and not yet due wants its frame.)
        self.drawn == Some((*camera, *light, size)) && !self.mirrors.waiting()
    }

    /// Update the active weather state, invalidating cached frame equality only when changed.
    pub fn set_weather(&mut self, weather: client_base::weather::WeatherState) {
        if (self.weather.overcast - weather.overcast).abs() > 1e-4
            || (self.weather.rain - weather.rain).abs() > 1e-4
        {
            self.weather = weather;
            self.drawn = None;
        }
    }

    /// The sky's reflections and ambient from its file; the next frame draws.
    pub fn set_sky(&mut self, gpu: &Gpu, file: &SkyFile) {
        gpu.queue.write_texture(
            self.map_parts.sky.as_image_copy(),
            &file.atlas,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(sky::SIDE * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: sky::SIDE,
                height: sky::SIDE,
                depth_or_array_layers: 1,
            },
        );
        self.sky_sh = file.sh;
        self.drawn = None;
    }

    /// Every bundle recorded again by the next frame, from what its view sees then. (A bundle holds the batches near
    /// the views it was drawn from since it was recorded, `gpu::draws`: a fixed-step run starts from none.)
    pub fn rerecord(&mut self) {
        self.core.stale();
        if let Some(side) = &mut self.side {
            side.stale();
        }
        self.drawn = None;
    }

    /// The next frame draws whatever its camera and light (something drawn moved).
    pub fn touch(&mut self) {
        self.drawn = None;
    }

    /// The frame block's out of doors (the veil: `haze::LandHaze`), written with the next frame.
    pub fn outdoor_block(&mut self) -> &mut crate::units::OutdoorBlock {
        &mut self.block.outdoor
    }

    /// The main view as last drawn (the cull's planes): what the water in view is looked for in.
    pub fn main_view(&self) -> View {
        let [x, y, z, _] = self.block.eye;
        View::new(
            &flat(&self.block.view_proj),
            [x, y, z],
            flags::SHOWN,
            self.main_skip(),
            0,
        )
    }

    /// What the main view leaves out.
    pub(super) fn main_skip(&self) -> u32 {
        flags::HIDDEN
            | flags::CASTS_ONLY
            | if self.menus {
                flags::GAME
            } else {
                flags::MENUS
            }
    }

    /// The instances of placement `i` (`Scene::placed`'s order).
    pub fn placed(&self, i: usize) -> &[u32] {
        self.placed.get(i).map_or(&[], |v| v)
    }

    /// Instances `ids` hidden or shown (the thing picked up, and what stands on it: a bit, not a matrix).
    pub fn set_hidden(&mut self, ids: &[u32], hidden: bool) {
        for &id in ids {
            self.core.instances.set_hidden(id, hidden);
        }
        self.drawn = None;
    }

    /// Placement `placement` (of `Scene::placed`) out of sight whatever else hides or shows it (`veiled`: a storey
    /// above the one in view), or as it was told again: neither drawn nor casting meanwhile.
    pub fn set_veiled(&mut self, placement: usize, veiled: bool) {
        for (glass, _) in (self.mirror_of.iter().enumerate()).filter(|(_, p)| **p == placement) {
            self.mirrors.set_veiled(glass, veiled);
        }
        for &id in self.placed.get(placement).into_iter().flatten() {
            let flags = self.core.instances.get(id).flags;
            self.core.instances.set_veiled(id, veiled);
            if flags == self.core.instances.get(id).flags {
                continue;
            }
            if flags & flags::CASTS_SUN != 0 {
                self.sun.moved(false);
            }
            if let Some(lamp) = &mut self.lamp
                && flags & flags::CASTS_LAMP != 0
            {
                lamp.moved(true, self.now);
            }
            self.drawn = None;
        }
    }

    /// Flag `bit` of placement `placement`'s instances set or cleared (a shading package's: `rooms::flags::WALLS_UP`).
    pub fn set_placement_flag(&mut self, placement: usize, bit: u32, on: bool) {
        for &id in self.placed.get(placement).into_iter().flatten() {
            if self.core.instances.set_flag(id, bit, on) {
                self.core.draws.flags_changed(id);
                self.drawn = None;
            }
        }
    }

    /// The ground dug away over `rect` (x0, z0, x1, z1; None: nothing) above `DIG_BELOW` (`applyDig`): the land's
    /// tiles and slabs, the lawn and its blades, the stand-in under them. `under`: the basement is in view, inside
    /// `rect` is underground (its light worked out each frame: `under_light`), and the picture's grade and bloom are
    /// the basement's (`Post::underground`).
    pub fn set_dig(&mut self, rect: Option<[f32; 4]>, under: bool) {
        let on = rect.is_some();
        self.block
            .rooms
            .set_dig(rect.unwrap_or_default(), on, DIG_BELOW, under && on);
        self.post.underground = under && on;
        self.drawn = None;
    }

    /// The rooms of the storeys shown from now on (`Scene::rooms`: another storey in view) and their windowless tiles
    /// (`Scene::dark`: those of the storey in view).
    pub fn set_rooms(&mut self, gpu: &Gpu, rooms: Option<&RoomMask>, dark: Option<DarkTiles>) {
        if self
            .room_map
            .show(gpu, rooms, dark.as_ref(), &mut self.block.rooms)
        {
            self.drawn = None;
        }
    }

    /// Instances `ids` moved to `m` (column-major): the thing in hand, a pop.
    pub fn set_matrix(&mut self, ids: &[u32], m: &[f32; 16]) {
        let rows = InstanceRow::rows_of(m);
        for &id in ids {
            self.core.instances.set_transform(id, rows);
        }
        self.drawn = None;
    }

    /// A glow's placement at its brightness (`colour`), its strength past 1 (`extra`, `glow_extra`), or hidden.
    pub fn set_glow(&mut self, placement: usize, colour: u32, extra: u32, hidden: bool) {
        for &id in &self.placed[placement] {
            self.core.instances.set_colour(id, colour);
            self.core.instances.set_extra(id, extra);
            self.core.instances.set_hidden(id, hidden);
        }
        self.drawn = None;
    }

    /// Material slot `slot`'s glow (linear, added before the look: `mat::EMISSIVE`'s slots, the lit window glass).
    pub fn set_emissive(&mut self, gpu: &Gpu, slot: u16, rgb: [f32; 3]) {
        let at = usize::from(slot) * size_of::<MaterialRow>()
            + std::mem::offset_of!(MaterialRow, emissive);
        gpu.queue.write_buffer(
            &self.own[0],
            at as u64,
            bytemuck::bytes_of(&[rgb[0], rgb[1], rgb[2], 0.0f32]),
        );
        self.drawn = None;
    }

    /// Build mode's wall hole (`rooms.rs` `set_hole`): the house drawn by `house_preview` (whose fragments in it are
    /// dropped) while there is one.
    pub fn set_hole(&mut self, hole: Option<([f32; 4], f32, f32, f32)>) {
        let had = self.block.rooms.hole_span[0] > 0.0;
        self.block.rooms.set_hole(hole);
        if had != hole.is_some()
            && let Some(p) = &mut self.house_preview
        {
            let house = &mut self.pipes[MAIN][Kind::House as usize];
            if let Some(h) = house {
                std::mem::swap(h, p);
            }
            // (The bundles bind the pipeline: recorded again.)
            self.core.cull.generation += 1;
        }
        self.drawn = None;
    }

    /// GPU bytes as they are now (geometry, the rest): `bytes` is what the lot was made with.
    pub fn bytes_now(&self) -> (u64, u64) {
        self.core.bytes()
    }

    /// The maps' group as the main view binds it (the cards' bake draws with it).
    pub(crate) fn maps_group(&self) -> &wgpu::BindGroup {
        &self.groups.maps
    }

    /// The main pass's depth as last drawn (`keep_depth`), and its samples.
    pub fn depth(&self) -> Option<(&wgpu::TextureView, u32)> {
        let t = self.targets.as_ref()?;
        Some((&t.depth, self.key.samples))
    }

    /// The frame block's buffer (the overlays' group 0: `layout=lines`).
    pub fn frame_buffer(&self) -> &wgpu::Buffer {
        &self.frame_buffer
    }
}
