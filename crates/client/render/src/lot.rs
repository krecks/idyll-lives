//! The lot: the simulation's lot meshes (floors, full and low walls), the placed things from their templates (a model
//! file baked once into meshes, a mesh a pipeline kind; the copies are instances), and the sun's map (`sun_shadow`),
//! drawn through the GPU-driven core (`gpu`) with the lit core (`wgsl/surface.wgsl`).
//!
//! `Scene` is the CPU side: materials (deduplicated into slots), templates and their placements; `Lot` is the GPU
//! side made from it: the core's meshes, instances and one region, the material table, the two map arrays, the
//! frame and post blocks and the scene targets. Before a frame, `plan` (the sun map's redraws put to the budgeter);
//! a frame: the frame block, the core's compute pass (the cull of the main view and the sun's two), the sun map
//! where it is drawn again, the main pass (opaque, then glass) into the multisampled scene, `present` to the canvas.
//!
//! The walls are drawn cut away as the low walls, and the full walls cast the sun's shadow only; every mesh is an
//! indexed batch (no surface row pulls clusters yet); the maps are one albedo and one normal array at 512² (the scene
//! layout binds one of each; ARM maps are layers of the normal array); the ground is a flat stand-in. The kinds:
//! opaque, cut-out, decal; glass, glow, film blended after.

mod build;
mod camera;
mod draw;
mod kinds;
mod maps;
mod scene;
mod side;
mod state;

pub use camera::{Camera, Light, look_at, mul, page_lighting, perspective};
use camera::{cross, dot, flat, page_clear};
use kinds::{KINDS, ROWS};
pub use kinds::{Kind, mat};
pub use maps::MaterialRow;
use maps::{blocks, levels, map_array, put_map, size_class};
pub(crate) use scene::wound;
pub use scene::{Part, Pieces, Placed, Scene, Surface, glow_extra, mesh_triangles, pieces};

use crate::assets::ktx2::Ktx2;
use crate::assets::model::{self, LoadedFile};
use crate::assets::sky::{self, SkyFile};
use crate::device::{Gpu, wgpu};
use crate::frame::{Diag, Frame};
use crate::gpu::cull::{self, View};
use crate::gpu::draws::{Path, Recorder, Target};
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::{CLUSTER_TRIS, Vertex};
use crate::gpu::{Config, Core};
use crate::lamp_shadow::LampShadow;
use crate::lamps;
use crate::mirrors::{self, Mirrors};
use crate::pipelines::{self, DEPTH, Key, Layouts, Pass, Set};
use crate::policy::lamp_shadows::LAYERS;
use crate::post::Post;
use crate::residents::{self, Residents};
use crate::rooms::{DIG_BELOW, DarkTiles, RoomMask, RoomMaskMap, room_rows, under_light};
use crate::sun_shadow::{self, SunShadow};
use crate::units::{FrameBlock, Mat4};
use bytemuck::{Pod, Zeroable};
use client_base::assets_types::MaterialEntry;
use client_base::render_types::{Shading, WallMode};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use client_scene::model_entry::{Align, MaterialOverride, ModelEntryX, entry_space, named_finish};
use client_scene::model_parts_a::{Floats, VData, copy_data, flip_faces, transform_data};
use client_scene::model_parts_b::{
    MirrorFace, data_box, file_mirror, fit_into, hex_color, mirror_surface, restyled_data,
};
use std::collections::HashMap;

/// The two map arrays' sides (size classes): a map of at least the first goes into the big array (a larger
/// file from its level of that size), a smaller one into the small array. Any role in either: all are BC7.
pub const MAP_SIZES: [u32; 2] = [1024, 512];
/// A material row's layer in the small array has this bit (`MAP_SMALL` in `wgsl/surface.wgsl`).
pub const SMALL: u32 = 1 << 16;
/// The sky file's ambient harmonics (`web/public/assets/env/belfast_open_field.sky`, its header's `sh`, the
/// `.pcenv`'s): the lot's until `Lot::set_sky` gives the file's; the numbers the lit check uses.
pub const SKY_SH: [f32; 27] = [
    0.652261, 0.6652939, 0.6840204, -0.0002548, 0.00024, -0.0068002, 0.5658714, 0.6226198,
    0.7432353, -0.1016733, -0.1066037, -0.1130404, 0.0417731, 0.0410094, 0.0479896, -0.0790211,
    -0.0749315, -0.0720723, 0.0290797, 0.0206776, 0.0115093, -0.0270804, -0.0291205, -0.0356221,
    -0.0578669, -0.0628883, -0.0764026,
];
/// The phases of a pass (`gpu::draws`): the opaque things, the land (opaque too, but after both cores' other opaque
/// things: its pad mask discards, so only the depth test keeps what the street and the houses cover from being
/// shaded; then the lawn's blades, the sky, the clouds and the curtain, drawn directly), the water, the other blended
/// things.
const PHASES: usize = 4;
const GROUND_PHASE: usize = 1;
const WATER_PHASE: usize = 2;
const BLENDED_PHASE: usize = 3;
/// The views: the main view, the sun map's (`sun_shadow::VIEWS`: the still casters, what moves), then the depth
/// pre-pass (the main camera's, for contact shading), then the lamps' layers.
const MAIN: usize = 0;
const SUN: usize = 1;
const PRE: usize = SUN + sun_shadow::VIEWS;
const LAMP: usize = PRE + 1;
/// The mirrors' views follow the lamps' (`mirrors::SLOTS` of them, off while not drawn).
const MIRROR: usize = LAMP + LAYERS;
const VIEWS: usize = MIRROR + mirrors::SLOTS;

/// What the maps group is made of (made again when the contact map is a new texture).
struct MapParts {
    layout: wgpu::BindGroupLayout,
    /// The map arrays, by size class (`MAP_SIZES`).
    big_tex: wgpu::Texture,
    small_tex: wgpu::Texture,
    big: wgpu::TextureView,
    small: wgpu::TextureView,
    /// Map name -> packed layer id (`idx | [0, SMALL][class]`, 0 for fallback white).
    layers: HashMap<String, u32>,
    /// Non-zero layers currently uploaded in `[big, small]`.
    used: [u32; 2],
    /// Allocated layer counts in `[big, small]` (including layer 0 white).
    cap: [u32; 2],
    white: wgpu::TextureView,
    smp: wgpu::Sampler,
    lamp_maps: wgpu::TextureView,
    cmp: wgpu::Sampler,
    room_mask: wgpu::TextureView,
    /// The sky's pre-filtered reflections (`set_sky`; black until then).
    sky: wgpu::Texture,
    sky_view: wgpu::TextureView,
    /// The clouds' shadows' map (`sky::cloud_map`).
    clouds: wgpu::TextureView,
    /// The trees' cards' pictures and their sampler (`plants::bake`).
    cards: wgpu::TextureView,
    card_smp: wgpu::Sampler,
}

impl MapParts {
    fn group(
        &self,
        gpu: &Gpu,
        sun: &wgpu::TextureView,
        lamps: Option<&wgpu::TextureView>,
        contact: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        group(
            gpu,
            &self.layout,
            &[
                wgpu::BindingResource::TextureView(&self.big),
                wgpu::BindingResource::TextureView(&self.small),
                wgpu::BindingResource::Sampler(&self.smp),
                wgpu::BindingResource::TextureView(sun),
                wgpu::BindingResource::TextureView(lamps.unwrap_or(&self.lamp_maps)),
                wgpu::BindingResource::Sampler(&self.cmp),
                wgpu::BindingResource::TextureView(&self.room_mask),
                wgpu::BindingResource::TextureView(contact),
                wgpu::BindingResource::TextureView(&self.sky_view),
                wgpu::BindingResource::TextureView(&self.clouds),
                wgpu::BindingResource::TextureView(&self.cards),
                wgpu::BindingResource::Sampler(&self.card_smp),
            ],
        )
    }
}

/// The bind groups a view's bundles take.
struct Groups {
    frame: wgpu::BindGroup,
    maps: wgpu::BindGroup,
    /// The same with stand-in sun and lamp maps, for the passes that draw them.
    caster_maps: wgpu::BindGroup,
    /// The same with no contact shading, for the reflections (the main view's map is not their picture).
    mirror_maps: wgpu::BindGroup,
    /// The lamps' layers' frame blocks (`LampShadow::frame_group`).
    lamps: Vec<wgpu::BindGroup>,
    /// Made again when the core's buffers are (`Core::generation`).
    data: Option<(u32, wgpu::BindGroup)>,
}

/// The scene's targets at the render size.
struct Targets {
    size: (u32, u32),
    /// Multisampled (or, with one sample, the resolved picture itself).
    colour: wgpu::TextureView,
    resolved: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
}

/// A lot's targets that are the picture's size, not the lot's: the post chain's and the scene's (`Lot::into_parts`).
pub struct Picture {
    post: Post,
    targets: Option<Targets>,
    /// The side core (`Lot::side`): the street goes on drawing in the next lot.
    side: Option<Core>,
}

/// Room for vertices added in play (`Lot::add`); indices three times as many.
const ADDED_VERTICES: u32 = 65_536;

/// What `Lot::add` added: its meshes and instances.
#[derive(Default, Debug)]
pub struct Added {
    pub meshes: Vec<u32>,
    pub instances: Vec<u32>,
}

/// What a bundle is recorded with.
struct Rec<'a> {
    pipes: &'a [[Option<wgpu::RenderPipeline>; 17]; 5],
    groups: &'a Groups,
    mirrors: &'a Mirrors,
    residents: Option<&'a Residents>,
    data: &'a wgpu::BindGroup,
    key: Key,
    /// The ground's group 3, bound where the ground draws: the main view and the pre-pass.
    ground: Option<&'a wgpu::BindGroup>,
    /// The water's and the clouds' group 3, bound in the water's phase.
    outdoor: Option<&'a wgpu::BindGroup>,
}

impl Recorder for Rec<'_> {
    fn target(&self, view: usize) -> Target {
        let main = view == MAIN;
        let mirror = view >= MIRROR;
        Target {
            colour: if mirror {
                Some(mirrors::FORMAT)
            } else {
                main.then_some(self.key.scene)
            },
            depth: Some(DEPTH),
            samples: if main || mirror { self.key.samples } else { 1 },
        }
    }

    fn pipeline(
        &self,
        view: usize,
        phase: usize,
        pipeline: u32,
        path: Path,
    ) -> Option<&wgpu::RenderPipeline> {
        let pass = match view {
            PRE => 2,
            MIRROR.. => 3,
            LAMP.. => 4,
            _ => view.min(SUN),
        };
        // (The residents' kinds are their own: their blended phase is the lot's last.)
        if pipeline >= residents::KEY {
            let phase = match phase {
                GROUND_PHASE | WATER_PHASE => return None,
                BLENDED_PHASE => 1,
                p => p,
            };
            return self.residents?.pipeline(pass, phase, pipeline, path);
        }
        // Phase 0: opaque, cut-out and decals; then the land; then the water; then glass, glows and films (the main view only).
        let of = match KINDS.get(pipeline as usize) {
            Some(Kind::Ground) => GROUND_PHASE,
            Some(Kind::Water) => WATER_PHASE,
            Some(k) if k.blended() => BLENDED_PHASE,
            _ => 0,
        };
        if path != Path::Indexed || of != phase {
            return None;
        }
        self.pipes[pass].get(pipeline as usize)?.as_ref()
    }

    fn bind<'a>(
        &'a self,
        view: usize,
        phase: usize,
        _path: Path,
        bundle: &mut wgpu::RenderBundleEncoder<'a>,
    ) {
        let frame = if view >= MIRROR {
            self.mirrors.group(view - MIRROR)
        } else {
            match view.checked_sub(LAMP) {
                Some(k) => &self.groups.lamps[k],
                None => &self.groups.frame,
            }
        };
        bundle.set_bind_group(0, frame, &[]);
        bundle.set_bind_group(1, self.data, &[]);
        let maps = match view {
            MAIN | PRE => &self.groups.maps,
            v if v >= MIRROR => &self.groups.mirror_maps,
            _ => &self.groups.caster_maps,
        };
        bundle.set_bind_group(2, maps, &[]);
        // (Group 3: the water's outdoor group in its phase, else the ground's.)
        let three = if phase == WATER_PHASE {
            self.outdoor
        } else {
            self.ground
        };
        if let (MAIN | PRE, Some(g)) = (view, three) {
            bundle.set_bind_group(3, g, &[]);
        }
    }
}

/// The lot on the GPU.
pub struct Lot {
    pub(crate) core: Core,
    /// The residents' GPU side (`residents::sync` keeps it): their skin pass runs before the cull, their
    /// arena is the data group's, their kinds' pipelines are theirs.
    pub residents: Option<Residents>,
    /// The lawn round the lot: its blades and, without a ground of tiles, its stand-in ground, drawn
    /// after the opaque things in the pre-pass and the main pass.
    pub lawn: Option<crate::lawn::Lawn>,
    /// The town view's buildings and movers (`town_view.rs`): drawn after the opaque things in the main pass
    /// only; handed from lot to lot by its owner.
    pub town: Option<crate::town_view::TownView>,
    /// `?lightmix=sun,sky,env` (`units::light_mix`): the hour's sun, sky fill and environment scaled, to compare
    /// them one by one with reference pictures. The session's: set once.
    pub mix: Option<[f64; 3]>,
    /// Current weather state (Clear at default).
    pub weather: client_base::weather::WeatherState,
    /// How strongly the wind moves the plants (`wgsl/wind.wgsl`): 1 as made, 0 still (Reduce motion, `?still`).
    pub wind: f32,
    /// The daylight the plants' tint takes (`?daylight=` on the gallery), not the hour's.
    pub daylight: Option<f32>,
    /// The sky's dome's radius (m): `SKY_RADIUS`, moved out in the town view (`sky_reach`).
    pub sky_reach: f32,
    /// A preview's own light in place of the dev pages' stage (`Light::page`; the studios).
    pub stage: Option<Lighting>,
    /// A preview studio's lights past `stage`'s sun and its contrast (with `Light::page`).
    pub studio: Option<crate::units::StudioLights>,
    /// A preview's clear colour in place of the sky's (black, its coverage taken from the depth it keeps).
    pub clear: Option<[f64; 3]>,
    /// The main pass's depth is kept for `depth` (the previews read their coverage from it).
    pub keep_depth: bool,
    /// The sky's ambient harmonics (`set_sky`).
    sky_sh: [f32; 27],
    /// The house drawn with Build mode's wall hole (`set_hole`), swapped in while a hole is shown.
    house_preview: Option<wgpu::RenderPipeline>,
    key: Key,
    pipes: [[Option<wgpu::RenderPipeline>; 17]; 5],
    /// The mirrors' reflections, and the placement each glass is of.
    pub mirrors: Mirrors,
    mirror_of: Vec<usize>,
    /// The post chain: the pre-pass's target, contact shading, bloom, the picture onto the canvas.
    pub post: Post,
    data_layout: wgpu::BindGroupLayout,
    map_parts: MapParts,
    /// CPU mirror of `own[0]` (`MaterialRow`s) and its allocated capacity in rows.
    surface_rows: Vec<MaterialRow>,
    surface_cap: usize,
    /// The trees' cards' pictures (`plants::bake` writes them; four layers a card of `Scene::cards`).
    pub(crate) cards: wgpu::Texture,
    groups: Groups,
    /// The data group's buffers that are the lot's own: materials, rooms, lamps, arena.
    pub(crate) own: [wgpu::Buffer; 4],
    frame_buffer: wgpu::Buffer,
    /// The sky's dome (`wgsl/sky.wgsl` `sky`) and the frame block bound for it: drawn after the opaque things.
    sky: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
    no_sun: wgpu::TextureView,
    /// The sun's shadow map: what moves or changes tells it (`SunShadow::wrote`, `posed`, `moved`).
    pub sun: SunShadow,
    /// The lamps' shadow layers (`set_lamp_shadow`; none: no lamp casts).
    pub lamp: Option<LampShadow>,
    /// The lamps' records as `set_lamps` gave them, each one's interior light, and as last written (shadows in).
    lamp_rows: Vec<lamps::LampRow>,
    lamp_lights: Vec<usize>,
    lamp_written: Vec<lamps::LampRow>,
    lamp_scratch: Vec<lamps::LampRow>,
    /// The last frame's time (ms): what the lamps' layers' rate is counted from.
    now: f64,
    targets: Option<Targets>,
    pub(crate) block: FrameBlock,
    /// The room mask as shown (`set_rooms` shows another storey's rooms and windowless tiles).
    room_map: RoomMaskMap,
    /// What was last drawn: an equal frame needs no drawing.
    drawn: Option<(Camera, Light, (u32, u32))>,
    /// GPU bytes: geometry, maps, the rest.
    pub bytes: (u64, u64, u64),
    /// Draw commands of the last frame: main view, sun map.
    pub draws: (u32, u32),
    /// Draw commands of the last frame's depth pre-pass and post passes.
    pub post_draws: (u32, u32),
    /// Maps that could not be used (no file given, not square, under the small array's size): drawn without.
    pub missing: Vec<String>,
    /// The side core (`side`: the street's groups), its data group, the cull's steps it is made with.
    pub(crate) side: Option<Core>,
    /// The most ms a frame's side core took: its uploads (its regions' batches made again with them), and one view's
    /// draws (its bundles recorded again with them): the bench's.
    pub side_ms: [f64; 2],
    side_data: Option<(u32, wgpu::BindGroup)>,
    cull_steps: [wgpu::ComputePipeline; 5],
    /// Per template its meshes and kinds; the lot's region; per placement its instances (empty: removed).
    pub(crate) meshes: Vec<Vec<(u32, Kind)>>,
    region: u32,
    placed: Vec<Vec<u32>>,
    /// The ground's group 3 (`ground::Ground::attach`); the bundles are recorded again when it is replaced.
    pub(crate) ground: Option<wgpu::BindGroup>,
    /// The water's and the clouds' group 3 (`water::Water::attach`), and what of the sky is drawn besides its
    /// dome: the clouds' band, the curtain; the clouds' shadows and the water's clock (`sky::Outdoor`).
    pub(crate) outdoor: Option<wgpu::BindGroup>,
    pub outdoor_draws: crate::sky::Outdoor,
    /// The menus' town is shown: the main view draws what has `flags::MENUS` in place of what has `flags::GAME`.
    pub menus: bool,
}

/// The instances of a copy of a template (`meshes`) at `rows` in `region`. (Only what `Kind::casts` casts the sun's shadow.)
pub(crate) fn place(
    core: &mut Core,
    region: u32,
    meshes: &[(u32, Kind)],
    rows: [[f32; 4]; 3],
    f: u32,
    (colour, extra): (u32, u32),
) -> Vec<u32> {
    meshes
        .iter()
        .map(|&(mesh, kind)| {
            // (Only the opaque, the cut-out and the house cast the sun's shadow; the lamps', what the owner says of them.)
            let f = if kind.casts() {
                f
            } else {
                f & !(flags::CASTS_SUN | flags::CASTS_LAMP)
            };
            let mut row = InstanceRow::new(rows, mesh, f);
            (row.colour, row.extra) = (colour, extra);
            let id = core.instances.add(row);
            core.draws.place(region, kind as u32, id);
            id
        })
        .collect()
}

/// `parts` as meshes and instances of `core`'s `region` at `m` with `flags` (only what casts keeps the casting
/// flags). None when there is no room (all taken back).
fn add_parts(
    core: &mut Core,
    gpu: &Gpu,
    region: u32,
    parts: &[Part],
    m: &[f32; 16],
    flags: u32,
) -> Option<Added> {
    let mut added = Added::default();
    let rows = InstanceRow::rows_of(m);
    for part in parts.iter().filter(|p| !p.indices.is_empty()) {
        let Some(mesh) = core
            .meshes
            .add(gpu, None, &part.vertices, &part.indices, false, true)
        else {
            remove_parts(core, region, added);
            return None;
        };
        if !part.cuts.is_empty() {
            core.meshes.set_cuts(gpu, mesh, &part.cuts);
        }
        let f = if part.kind.casts() {
            flags
        } else {
            flags & !(flags::CASTS_SUN | flags::CASTS_LAMP)
        };
        let id = core.instances.add(InstanceRow::new(rows, mesh, f));
        core.draws.place(region, part.kind as u32, id);
        added.meshes.push(mesh);
        added.instances.push(id);
    }
    Some(added)
}

/// What `add_parts` added, gone; whether a caster went.
fn remove_parts(core: &mut Core, region: u32, added: Added) -> bool {
    let mut casts = false;
    for id in added.instances {
        casts |= core.instances.get(id).flags & flags::CASTS_SUN != 0;
        core.draws.unplace(region, id);
        core.instances.remove(id);
    }
    for mesh in added.meshes {
        core.meshes.remove(mesh, None);
    }
    casts
}

fn scene_mirrors(scene: &Scene) -> (Vec<usize>, Vec<(bool, [f64; 16])>) {
    let mirror_of: Vec<usize> = (scene.placed.iter().enumerate())
        .flat_map(|(i, p)| {
            (scene.mirrors.iter()).filter_map(move |(t, _)| (*t == p.template).then_some(i))
        })
        .collect();
    let faces: Vec<(bool, [f64; 16])> = scene
        .placed
        .iter()
        .flat_map(|p| {
            let mut m = [0.0f64; 16];
            for (r, row) in p.rows.iter().enumerate() {
                for (c, x) in row.iter().enumerate() {
                    m[c * 4 + r] = f64::from(*x);
                }
            }
            m[15] = 1.0;
            scene
                .mirrors
                .iter()
                .filter(move |(t, _)| *t == p.template)
                .map(move |(_, f)| {
                    let mut world = [0.0; 16];
                    client_scene::math::multiply(&f.matrix, &m, &mut world);
                    (f.round, world)
                })
        })
        .collect();
    (mirror_of, faces)
}

fn scene_radius(
    core: &Core,
    meshes: &[Vec<(u32, Kind)>],
    placed: &[Placed],
    centre: [f32; 3],
    reach: f32,
) -> f32 {
    let mut radius = reach;
    for p in placed {
        let row = InstanceRow::new(p.rows, 0, 0);
        for &(mesh, _) in &meshes[p.template] {
            let s = core.meshes.row(mesh).sphere;
            let pt = row.point([s[0], s[1], s[2]]);
            let d = (0..3)
                .map(|k| (pt[k] - centre[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            radius = radius.max(d + s[3] * row.scale2().sqrt());
        }
    }
    radius
}

/// `added` must stay aligned with `core`'s `region`; returns `None` when `meshes` is full and cleans up what was added.
fn add_template_meshes(core: &mut Core, gpu: &Gpu, parts: &[Part]) -> Option<Vec<(u32, Kind)>> {
    let mut ids = Vec::with_capacity(parts.len());
    for part in parts.iter().filter(|p| !p.indices.is_empty()) {
        let Some(id) = core
            .meshes
            .add(gpu, None, &part.vertices, &part.indices, false, true)
        else {
            for (mesh, _) in ids {
                core.meshes.remove(mesh, None);
            }
            return None;
        };
        if !part.cuts.is_empty() {
            core.meshes.set_cuts(gpu, id, &part.cuts);
        }
        ids.push((id, part.kind));
    }
    Some(ids)
}

impl Lot {}

/// A bind group of `resources` in binding order.
fn group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
/// A sun map for a test's lot: a square of `reach` round `centre`.
#[cfg(test)]
pub(crate) fn test_sun(
    renderer: &mut crate::frame::Renderer,
    centre: [f32; 3],
    reach: f32,
) -> SunShadow {
    let mut sun = SunShadow::new(
        &renderer.gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::default(),
    );
    sun.set_square(sun_shadow::Square {
        centre,
        radius: reach,
        relief: 0.0,
    });
    sun
}

#[cfg(test)]
mod tests;
