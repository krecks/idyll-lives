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

/// How a part is drawn: the pipeline it takes (its key in the core's batches; the blended ones draw in this order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Opaque = 0,
    Cutout = 1,
    /// A contact shadow (`wgsl/overlay.wgsl`): blended before the glass, casts nothing.
    Contact = 2,
    /// The house's own contact shadows (along its walls' feet and corners), with the wall-cut stream.
    HouseContact = 3,
    Glass = 4,
    /// A house mesh with its wall-cut stream (`Part::cuts`): cut by the wall mode in view.
    House = 5,
    /// Lit, drawn a little towards the eye over what it lies on (road paint); casts nothing.
    Decal = 6,
    /// Unlit, added on top (a lamp's shade, a screen); casts nothing.
    Glow = 7,
    /// Unlit, blended by its alpha (Build mode's films); casts nothing.
    Film = 8,
    /// The house's panes in walls that follow the cutaway: glass with the wall-cut stream (a pane goes with its wall).
    HouseGlass = 9,
    /// A plant's bark (`wgsl/wind.wgsl` `trunk`): bends in the wind.
    Trunk = 10,
    /// Leaves on an opaque finish (`foliage`): the wind, its flutter and the leaves' tint.
    Foliage = 11,
    /// Leaves cut out (`leaves`: leaf cards), as `Foliage`.
    Leaves = 12,
    /// The landscape's ground (`ground`: `wgsl/ground.wgsl`, the ground layout's group 3): the main view and the
    /// pre-pass only; casts nothing.
    Ground = 13,
    /// The landscape's water (`water`: `wgsl/water.wgsl`, the outdoor layout's group 3): the main view only,
    /// blended in a phase of its own after the sky and before the other blended things; casts nothing.
    Water = 14,
    /// A pool of lamplight on the ground (`overlay.wgsl` `light_pool`): unlit, added, its falloff from its UVs; casts nothing.
    Pool = 15,
    /// A tree's impostor card (`wgsl/impostor.wgsl`, `plants`): the main view only; casts nothing.
    Impostor = 16,
}

impl Kind {
    /// Drawn after the opaque things, blended.
    pub(crate) fn blended(self) -> bool {
        !matches!(
            self,
            Kind::Opaque
                | Kind::Cutout
                | Kind::House
                | Kind::Decal
                | Kind::Trunk
                | Kind::Foliage
                | Kind::Leaves
                // (The land is opaque: drawn after the glass, which writes its depth, nothing of it showed through a
                // window, and the contact shadows drawn before it were lost under it. `GROUND_PHASE`.)
                | Kind::Ground
                | Kind::Impostor
        )
    }

    /// In the sun map.
    pub fn casts(self) -> bool {
        matches!(
            self,
            Kind::Opaque | Kind::Cutout | Kind::House | Kind::Trunk | Kind::Foliage | Kind::Leaves
        )
    }

    /// A finished part's kind on finish `key`: the plants' finishes (those the wind moves) take theirs.
    fn of_finish(self, key: &str) -> Kind {
        match (client_scene::nature::wind_kind(key), self) {
            (Some(w), Kind::Opaque) if w[1] > 0.0 => Kind::Foliage,
            (Some(_), Kind::Opaque) => Kind::Trunk,
            (Some(_), Kind::Cutout) => Kind::Leaves,
            _ => self,
        }
    }
}

const KINDS: [Kind; 17] = [
    Kind::Opaque,
    Kind::Cutout,
    Kind::Contact,
    Kind::HouseContact,
    Kind::Glass,
    Kind::House,
    Kind::Decal,
    Kind::Glow,
    Kind::Film,
    Kind::HouseGlass,
    Kind::Trunk,
    Kind::Foliage,
    Kind::Leaves,
    Kind::Ground,
    Kind::Water,
    Kind::Pool,
    Kind::Impostor,
];
// (The residents' pipeline keys start past the lot's kinds.)
const _: () = assert!(KINDS.len() as u32 <= crate::residents::KEY);
/// The rows of `wgsl/surface.wgsl` and `overlay.wgsl` the kinds are drawn with.
const ROWS: [&str; 17] = [
    "object",
    "object_cutout",
    "contact_shadow",
    "house_contact",
    "glass",
    "house",
    "decal",
    "glow",
    "film",
    "house_glass",
    "trunk",
    "foliage",
    "leaves",
    "ground",
    "water",
    "light_pool",
    "impostor",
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

/// The material row's flags (`MAT_*` in `wgsl/surface.wgsl`).
pub mod mat {
    /// An untextured opaque finish: a metal's reflection never goes down.
    pub const PLAIN: u32 = 1;
    /// Roughness and metalness from the vertex colour's alpha (`encodeFinish`: a street's plain finishes in one draw).
    pub const FINISH_IN_ALPHA: u32 = 2;
    /// Wallpaper's stripes and limed wood over the surface's maps (`SurfacePattern`).
    pub const STRIPES: u32 = 4;
    pub const WHITEWASH: u32 = 8;
    /// UVs are the mesh's local x and z in metres (`projection: 'xz'`, flat meshes made with 0..1 UVs).
    pub const PLANAR_UV: u32 = 16;
    /// Plain PBR whatever the look and the diag view (the dev pages' lawn).
    pub const CLASSIC: u32 = 32;
    /// Its emissive is set in play (`Lot::set_emissive`: the street's lit window glass): a slot of its own, never
    /// shared with an equal surface without it. The shaders do not read the bit.
    pub const EMISSIVE: u32 = 64;
    /// A tree's card (`plants::Plants::reserve_cards`): a slot of its own, its `layers.x` the first of its pictures'
    /// layers in the cards' array, its `uv` the card's size and heights. The shaders do not read the bit.
    pub const CARD: u32 = 128;
}

/// A material slot: its maps (by name: what `Lot::new` is given the files of) and scalars.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub albedo: Option<String>,
    pub normal: Option<String>,
    /// The packed AO (R), roughness (G) and metalness (B) map: its channels times the scalars.
    pub arm: Option<String>,
    /// Repeats a unit of UV (the manifest's `uvScale`).
    pub uv_scale: f32,
    pub roughness: f32,
    pub metal: f32,
    pub normal_strength: f32,
    /// The entry's colour (linear), times the maps and the vertex colour.
    pub colour: [f32; 3],
    /// The alpha a cut-out is cut at (0: not a cut-out finish).
    pub cutout: f32,
    /// A finish's layers: the sheen's colour (linear; black: none) and roughness; the clear coat and its roughness.
    pub sheen: [f32; 4],
    pub coat: [f32; 2],
    /// `mat::*`.
    pub flags: u32,
}

/// sRGB (a manifest colour) to linear, as the look decodes it.
fn linear(hex: &str) -> [f32; 3] {
    hex_color(hex).map(|c| c.max(0.0).powf(2.2) as f32)
}

impl Surface {
    /// A surface without maps (a model file's own material: its colour in the vertex colours).
    pub fn plain(roughness: f64, metal: f64) -> Surface {
        Surface {
            albedo: None,
            normal: None,
            arm: None,
            uv_scale: 1.0,
            roughness: roughness as f32,
            metal: metal as f32,
            normal_strength: 0.0,
            colour: [1.0; 3],
            cutout: 0.0,
            sheen: [0.0; 4],
            coat: [0.0; 2],
            flags: 0,
        }
    }

    /// A manifest material: its colour, albedo, normal and ARM maps, tiling, roughness and
    /// metalness (the entry's, else 1 and 1 over an ARM map, 0.8 and 0 without), cut-out, planar UVs; an untextured
    /// opaque one is a plain finish; its layers (sheen, clear coat: `layer`) where `layers` (the preset's
    /// `finishLayers`), else it is the surface under them. Map names are the entry's texture URLs as given (make them
    /// absolute first).
    pub fn of(entry: &MaterialEntry, layers: bool) -> Surface {
        let textures = client_base::assets_registry::material_textures(entry);
        let arm = textures
            .as_ref()
            .and_then(|t| t.arm.clone())
            .filter(|a| !a.is_empty());
        let packed = arm.is_some();
        let plain = textures.is_none() && entry.alpha.unwrap_or(1.0) >= 1.0;
        let planar = entry.projection == Some(client_base::assets_types::Projection::Xz);
        let sheen = match (&entry.sheen_color, entry.sheen_roughness) {
            (Some(c), Some(r)) if layers => {
                let [r0, g, b] = linear(c);
                [r0, g, b, r as f32]
            }
            _ => [0.0; 4],
        };
        let coat = match entry.clearcoat {
            Some(c) if layers && c > 0.0 => {
                [c as f32, entry.clearcoat_roughness.unwrap_or(0.0) as f32]
            }
            _ => [0.0; 2],
        };
        Surface {
            albedo: textures.as_ref().map(|t| t.texture.clone()),
            normal: textures.and_then(|t| t.normal).filter(|n| !n.is_empty()),
            arm,
            uv_scale: entry.uv_scale.unwrap_or(1.0) as f32,
            roughness: entry.roughness.unwrap_or(if packed { 1.0 } else { 0.8 }) as f32,
            metal: entry.metallic.unwrap_or(if packed { 1.0 } else { 0.0 }) as f32,
            normal_strength: entry.normal_strength.unwrap_or(1.0) as f32,
            colour: linear(&entry.color),
            cutout: entry
                .cutout
                .filter(|_| entry.texture.is_some())
                .unwrap_or(0.0) as f32,
            sheen,
            coat,
            flags: if plain { mat::PLAIN } else { 0 } | if planar { mat::PLANAR_UV } else { 0 },
        }
    }
}

/// One mesh of a template, drawn by one kind.
#[derive(Clone)]
pub struct Part {
    pub kind: Kind,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// A house mesh's wall-cut stream, one a vertex (`Kind::House`; empty for the others).
    pub cuts: Vec<[u8; 4]>,
}

/// The triangles of `parts`' heaviest material.
pub fn mesh_triangles(parts: &[Part]) -> usize {
    let mut by_slot: HashMap<u16, usize> = HashMap::new();
    for p in parts {
        for t in p.indices.as_chunks::<3>().0 {
            *by_slot.entry(p.vertices[t[0] as usize].slot).or_default() += 1;
        }
    }
    by_slot.into_values().max().unwrap_or(0)
}

/// A copy of a template.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub template: usize,
    /// The transform's rows (`InstanceRow::rows_of`).
    pub rows: [[f32; 4]; 3],
    pub flags: u32,
    /// The instance's colour (sRGB, RGBA8 little-endian) and `extra` (`glow_extra`).
    pub colour: u32,
    pub extra: u32,
}

/// What the lot is made of, before the GPU: material slots, templates, placements.
#[derive(Clone, Default)]
pub struct Scene {
    /// The finishes' layers are drawn (the preset's `finishLayers`, not `?diag=nolayers`): what `template` makes its
    /// finishes with.
    pub layers: bool,
    pub surfaces: Vec<Surface>,
    pub templates: Vec<Vec<Part>>,
    pub placed: Vec<Placed>,
    /// The rooms of the lot in view and its windowless tiles (`rooms.rs`; None: no mask, every room lit as the garden).
    pub rooms: Option<RoomMask>,
    pub dark: Option<DarkTiles>,
    /// The templates' mirror glass (template, face in its space; `mirrors.rs`), and how the reflections are drawn
    /// (the preset's; count 0: none).
    pub mirrors: Vec<(usize, MirrorFace)>,
    pub mirror_quality: crate::mirrors::Quality,
    /// The trees' impostor cards (`plants`): a slot's material row takes these for its `uv` (half the card, its
    /// middle's height, the pictures' two heights: `wgsl/impostor.wgsl`).
    pub cards: Vec<(u16, [f32; 4])>,
}

/// A triangle list wound so each front's edges cross against its normal (fronts counter-clockwise on screen in the
/// game's left-handed space, as the pipelines take them), whatever the source's winding.
pub(crate) fn wound(vertices: &[Vertex], indices: &mut [u32]) {
    for t in indices.as_chunks_mut::<3>().0 {
        let p = |i: u32| vertices[i as usize].position;
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let edge = cross(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n: [f32; 3] = std::array::from_fn(|k| {
            t.iter()
                .map(|&i| f32::from(vertices[i as usize].normal[k]))
                .sum()
        });
        if dot(edge, n) > 0.0 {
            t.swap(1, 2);
        }
    }
}

/// sRGB from linear 0..1 (glTF base colours and the files' baked shading are linear; vertex colours are sRGB).
fn srgb(linear: f64) -> f64 {
    linear.max(0.0).powf(1.0 / 2.2)
}

/// A model file's shown pieces as a build has them: each (its index in the file, its override, its data and its
/// grown-in full data) in the build's model space, and that space (the file's vertices times it: the entry's
/// `scale`, `rotationY` and `offset`, then `fit`).
pub struct Pieces {
    pub list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)>,
    pub space: [f64; 16],
}

/// The shown pieces of `file` for `entry` (`buildFromFile`'s first steps): hidden ones left out, moved into the
/// entry's space, fitted.
pub fn pieces(
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
) -> Pieces {
    let overrides = entry.extras.materials.as_ref();
    let has = |key: &str| finish(key).is_some();
    let override_for = |name: &str| -> Option<MaterialOverride> {
        overrides
            .and_then(|o| o.get(name).cloned())
            .or_else(|| named_finish(name, Some(&has)))
            .or_else(|| overrides.and_then(|o| o.get("*").cloned()))
    };
    let mut space = [0.0; 16];
    entry_space(entry, &mut space);
    let moved = |data: &VData| {
        let mut data = copy_data(data);
        transform_data(&mut data, &space);
        data
    };
    let mut list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)> = Vec::new();
    for (i, p) in file.pieces.iter().enumerate() {
        let ov = override_for(&p.material_name);
        if ov.as_ref().is_none_or(|o| o.hide != Some(true)) {
            list.push((i, ov, moved(&p.data), p.full.as_ref().map(moved)));
        }
    }
    if let (Some(fit), false) = (entry.extras.fit, list.is_empty()) {
        let mut datas: Vec<VData> = list.iter().map(|p| p.2.clone()).collect();
        let align = entry.extras.align.unwrap_or(Align::Centre);
        let fitted = fit_into(
            &mut datas,
            fit,
            align,
            entry.entry.offset.unwrap_or([0.0; 3]),
        );
        for (p, d) in list.iter_mut().zip(datas) {
            p.2 = d;
            if let Some(full) = &mut p.3 {
                transform_data(full, &fitted);
            }
        }
        let before = space;
        client_scene::math::multiply(&before, &fitted, &mut space);
    }
    Pieces { list, space }
}

impl Scene {
    /// The slot of `surface` (one slot for equal surfaces).
    pub fn surface(&mut self, surface: Surface) -> u16 {
        let at = self
            .surfaces
            .iter()
            .position(|s| *s == surface)
            .unwrap_or_else(|| {
                self.surfaces.push(surface);
                self.surfaces.len() - 1
            });
        at as u16
    }

    /// Every map the slots name, each once.
    pub fn maps(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self
            .surfaces
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal, &s.arm])
            .flatten()
        {
            if !out.contains(m) {
                out.push(m.clone());
            }
        }
        out
    }

    /// A template of one mesh drawn by `kind` (the house's parts: `client_scene::house`); None if empty.
    pub fn mesh(&mut self, kind: Kind, vertices: Vec<Vertex>, indices: Vec<u32>) -> Option<usize> {
        (!indices.is_empty()).then(|| self.single(kind, vertices, indices))
    }

    /// `mesh` of the house's wall parts drawn as a house mesh with `cuts` (one a vertex): cut by the wall mode in view.
    /// `kind`: `House`, or its panes (`HouseGlass`) or contact shadows (`HouseContact`).
    pub fn house_part(
        &mut self,
        kind: Kind,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        cuts: Vec<[u8; 4]>,
    ) -> Option<usize> {
        assert_eq!(cuts.len(), vertices.len(), "a cut a vertex");
        let t = self.mesh(kind, vertices, indices)?;
        self.templates[t][0].cuts = cuts;
        Some(t)
    }

    fn single(&mut self, kind: Kind, vertices: Vec<Vertex>, mut indices: Vec<u32>) -> usize {
        wound(&vertices, &mut indices);
        self.templates.push(vec![Part {
            kind,
            vertices,
            indices,
            cuts: Vec::new(),
        }]);
        self.templates.len() - 1
    }

    /// A flat rectangle `[hx, hz]` metres either side of (x, z) at height `y`, its UVs in metres.
    pub fn ground(
        &mut self,
        [x, y, z]: [f32; 3],
        [hx, hz]: [f32; 2],
        surface: u16,
        colour: [u8; 4],
    ) -> usize {
        let corner = |dx: f32, dz: f32| Vertex {
            position: [x + dx, y, z + dz],
            normal: [0, 32767, 0],
            slot: surface,
            colour,
            uv: [x + dx, z + dz],
        };
        let vertices = vec![
            corner(-hx, -hz),
            corner(hx, -hz),
            corner(hx, hz),
            corner(-hx, hz),
        ];
        self.single(Kind::Opaque, vertices, vec![0, 1, 2, 0, 2, 3])
    }

    /// A template of a whole model file as `buildFromFile` builds it at rest (`pieces`, then `template_of`); its mirror glass (`mirrors`: the pieces of a `mirror` override and the mirror parts, as `buildModel` finds them) is found here.
    pub fn template(
        &mut self,
        entry: &ModelEntryX,
        file: &LoadedFile,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    ) -> usize {
        let p = pieces(entry, file, finish);
        let at = self.templates.len();
        self.add_mirrors(at, entry, &p);
        self.template_of(file, &p, None, finish)
    }

    /// Template `at`'s mirror glass: the pieces of a `mirror` override and the mirror parts, as `buildModel` finds them.
    pub fn add_mirrors(&mut self, at: usize, entry: &ModelEntryX, p: &Pieces) {
        let faces = p.list.iter().filter_map(|(_, ov, data, _)| {
            let side = ov.as_ref()?.mirror?;
            Some(file_mirror(data, &data_box(&data.positions), side))
        });
        let parts = entry
            .extras
            .parts
            .iter()
            .flatten()
            .filter(|p| p.mirror.is_some());
        let faces: Vec<_> = faces.chain(parts.map(mirror_surface)).collect();
        self.mirrors.extend(faces.into_iter().map(|f| (at, f)));
    }

    /// A template of a model file's `pieces` at rest (only those of
    /// moving part `part` with `Some`; -1: the still body): each piece in its override's finish (`finish(key)`, a
    /// manifest material) or in its file material (base colour, roughness, metalness; blended or cut out as the file
    /// says), merged into one mesh a kind. Not here yet: the entry's primitive `parts`, a player's resizing and
    /// colours, glows, mirrors, far versions.
    pub fn template_of(
        &mut self,
        file: &LoadedFile,
        pieces: &Pieces,
        part: Option<i32>,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    ) -> usize {
        let pieces = pieces
            .list
            .iter()
            .filter(|p| part.is_none_or(|k| file.pieces[p.0].part == k))
            .cloned();
        let mut by_kind: Vec<Part> = Vec::new();
        for (i, ov, data, full) in pieces {
            let source = &file.pieces[i];
            let material = source.material.and_then(|m| file.materials.get(m));
            let pbr = material.and_then(|m| m.pbr_metallic_roughness.as_ref());
            let factor = pbr.and_then(|p| p.base_color_factor).unwrap_or([1.0; 4]);
            let base = [0, 1, 2].map(|k| srgb(factor[k]));
            let finished = ov
                .as_ref()
                .and_then(|o| Some((o, finish(o.finish.as_deref()?)?)));
            let (surface, kind, data) = match finished {
                Some((ov, entry)) => {
                    let mut surface = Surface::of(&entry, self.layers);
                    let textured = surface.albedo.is_some();
                    surface.roughness = ov.roughness.map_or(surface.roughness, |r| r as f32);
                    surface.metal = ov.metallic.map_or(surface.metal, |m| m as f32);
                    let alpha = entry.alpha.unwrap_or(1.0);
                    let data = restyled_data(&data, base, ov, alpha, full.as_ref(), textured);
                    let kind = if alpha < 1.0 {
                        Kind::Glass
                    } else if surface.cutout > 0.0 {
                        Kind::Cutout
                    } else {
                        Kind::Opaque
                    }
                    .of_finish(ov.finish.as_deref().unwrap_or_default());
                    (surface, kind, data)
                }
                None => {
                    let ov = ov.unwrap_or_default();
                    // (glTF's defaults: fully rough and metal.)
                    let roughness = ov
                        .roughness
                        .or(pbr.and_then(|p| p.roughness_factor))
                        .unwrap_or(1.0);
                    let metal = ov
                        .metallic
                        .or(pbr.and_then(|p| p.metallic_factor))
                        .unwrap_or(1.0);
                    let tint = ov.color.as_deref().map_or([1.0; 3], hex_color);
                    let kind = match material.and_then(|m| m.alpha_mode.as_deref()) {
                        Some("BLEND") => Kind::Glass,
                        Some("MASK") => Kind::Cutout,
                        _ => Kind::Opaque,
                    };
                    // The file's vertex colour is its baked shading, linear: as sRGB, times the base colour.
                    let count = data.positions.len() / 3;
                    let shade = data.colors.as_ref().filter(|c| c.len() >= count * 4);
                    let colours = (0..count * 4)
                        .map(|j| {
                            let (k, baked) = (j % 4, shade.map_or(1.0, |c| c.get(j)));
                            (if k == 3 {
                                baked * factor[3]
                            } else {
                                srgb(baked) * base[k] * tint[k]
                            }) as f32
                        })
                        .collect();
                    let mut own = data;
                    own.colors = Some(Floats::F32(colours));
                    // (The triangles turned back after the bake turned them.)
                    flip_faces(&mut own.indices);
                    (Surface::plain(roughness, metal), kind, own)
                }
            };
            let slot = self.surface(surface);
            let at = by_kind
                .iter()
                .position(|p| p.kind == kind)
                .unwrap_or_else(|| {
                    by_kind.push(Part {
                        kind,
                        vertices: Vec::new(),
                        indices: Vec::new(),
                        cuts: Vec::new(),
                    });
                    by_kind.len() - 1
                });
            let part = &mut by_kind[at];
            let first = part.vertices.len() as u32;
            part.vertices.extend(model::vertices(&data, slot));
            part.indices.extend(data.indices.iter().map(|i| first + i));
        }
        self.templates.push(by_kind);
        self.templates.len() - 1
    }

    /// The box `template`'s vertices take up, in its own space (low corner, high corner).
    pub fn bounds(&self, template: usize) -> ([f32; 3], [f32; 3]) {
        let mut b = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for v in self.templates[template].iter().flat_map(|p| &p.vertices) {
            for k in 0..3 {
                b.0[k] = b.0[k].min(v.position[k]);
                b.1[k] = b.1[k].max(v.position[k]);
            }
        }
        b
    }

    /// A copy of `template` at `m` (column-major, `client_scene::math`'s layout).
    pub fn place(&mut self, template: usize, m: &[f64; 16], flags: u32) {
        self.place_tinted(template, m, flags, u32::MAX, 0);
    }

    /// A copy with its instance colour (an instance-coloured thing, a car's paint with `flags::TINT_WHITE`, a glow's
    /// strength) and `extra` (`glow_extra`).
    pub fn place_tinted(
        &mut self,
        template: usize,
        m: &[f64; 16],
        flags: u32,
        colour: u32,
        extra: u32,
    ) {
        self.placed.push(Placed {
            template,
            rows: InstanceRow::rows_of(&m.map(|x| x as f32)),
            flags,
            colour,
            extra,
        });
    }
}

/// An instance row's `extra` for a glow `strength` times its colour (past 1: a lamp's glass at `LAMP_GLASS`), over the
/// slot offset in `extra`'s low bits (`wgsl/surface.wgsl` `glow_strength`).
pub fn glow_extra(extra: u32, strength: f32) -> u32 {
    (extra & 0xffff) | (((strength.max(1.0) * 256.0).round() as u32).min(0xffff) << 16)
}

/// A material's row (`Material` in `lib/bind.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MaterialRow {
    pub layers: [u32; 4],
    pub uv: [f32; 4],
    pub rough_metal: [f32; 4],
    pub emissive: [f32; 4],
    pub colour: [f32; 4],
    pub sheen: [f32; 4],
    pub coat: [f32; 4],
}

impl MaterialRow {
    /// `s`'s row with its maps at layers `albedo`, `normal`, `arm` (0: none, the arrays' white layer).
    pub fn of(s: &Surface, albedo: u32, normal: u32, arm: u32) -> MaterialRow {
        let [r, g, b] = s.colour;
        MaterialRow {
            layers: [albedo, normal, arm, s.flags],
            uv: [s.uv_scale, s.uv_scale, 0.0, 0.0],
            rough_metal: [
                s.roughness,
                s.metal,
                if normal == 0 { 0.0 } else { s.normal_strength },
                s.cutout,
            ],
            emissive: [0.0; 4],
            colour: [r, g, b, 1.0],
            sheen: s.sheen,
            coat: [s.coat[0], s.coat[1], 0.0, 0.0],
        }
    }
}

/// A BC7 block of opaque white (mode 6, every endpoint 127 with its p-bit 1): layer 0 of each array.
const WHITE_BLOCK: [u8; 16] = [
    0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0, 0, 0, 0, 0, 0, 0,
];

fn levels(size: u32) -> u32 {
    32 - size.leading_zeros()
}

/// Blocks a side of level `level` of a `size`² map.
fn blocks(size: u32, level: u32) -> u32 {
    (size >> level).max(1).div_ceil(4)
}

fn put_level(gpu: &Gpu, texture: &wgpu::Texture, level: u32, layer: u32, data: &[u8]) {
    let b = blocks(texture.width(), level);
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(b * 16),
            rows_per_image: Some(b),
        },
        wgpu::Extent3d {
            width: b * 4,
            height: b * 4,
            depth_or_array_layers: 1,
        },
    );
}

/// A `size`² BC7 array of `layers` layers and its view, layer 0 white.
fn map_array(gpu: &Gpu, size: u32, layers: u32, label: &str) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: levels(size),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bc7RgbaUnorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    for level in 0..levels(size) {
        let data: Vec<u8> = (0..blocks(size, level).pow(2))
            .flat_map(|_| WHITE_BLOCK)
            .collect();
        put_level(gpu, &texture, level, 0, &data);
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

/// The map array a file goes into (its place in `MAP_SIZES`): the biggest it fills. None for what `put_map` cannot
/// take (not square, not a power of two, not BC7, no level chain down to a texel) or what is under the small array.
fn size_class(file: &Ktx2) -> Option<usize> {
    let ok = file.format == wgpu::TextureFormat::Bc7RgbaUnorm
        && file.width == file.height
        && file.width.is_power_of_two()
        && file.levels.len() >= levels(file.width) as usize;
    MAP_SIZES.iter().position(|&s| ok && file.width >= s)
}

/// A square BC7 file into `layer` from its level that is the array's size; false where it has none.
fn put_map(gpu: &Gpu, texture: &wgpu::Texture, layer: u32, file: &Ktx2) -> bool {
    let size = texture.width();
    if file.format != wgpu::TextureFormat::Bc7RgbaUnorm
        || file.width != file.height
        || file.width < size
        || !file.width.is_power_of_two()
    {
        return false;
    }
    let skip = (file.width / size).ilog2() as usize;
    if file.levels.len() < skip + levels(size) as usize {
        return false;
    }
    for level in 0..levels(size) {
        put_level(
            gpu,
            texture,
            level,
            layer,
            &file.levels[skip + level as usize],
        );
    }
    true
}

/// a · b (column-major).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|x| x / l)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The game's left-handed view: x right, y up, z forward.
pub fn look_at(eye: [f32; 3], target: [f32; 3]) -> Mat4 {
    let f = unit([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let up = if f[1].abs() > 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = unit(cross(up, f));
    let u = cross(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(f, eye), 1.0],
    ]
}

/// Reversed-Z: 1 at `near`, 0 at `far`.
pub fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

fn flat(m: &Mat4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4])
}

/// The camera a frame is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical field of view (radians), near and far (m).
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

/// What a frame is lit and shown with besides the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The game's minute of the day.
    pub minute: f64,
    pub shading: Shading,
    pub diag: Diag,
    /// The haze's density and where it begins (m from the eye): the camera's (`client_scene::camera::CameraFrame`,
    /// the town view thins it and moves it out). None: the look's, from the eye.
    pub fog: Option<[f32; 2]>,
    /// Walls up, cut away or down.
    pub walls: WallMode,
    /// The dev pages' stage instead of the clock (`page_lighting`: the gallery's light).
    pub page: bool,
}

/// The dev pages' stage (as the gallery has it): a sun of 3.2 shining down `[-0.45, -1, 0.35]`,
/// the sky's fill 0.55 white from straight above and the lawn's green from below, the environment at 0.9, no haze,
/// exposure 1.1 and ACES only (no vignette, contrast or curves), a sun map with no fade at its edge.
pub fn page_lighting() -> Lighting {
    let rgb = |r, g, b| client_scene::environment::RGB { r, g, b };
    let n = (0.45f64 * 0.45 + 1.0 + 0.35 * 0.35).sqrt();
    Lighting {
        sun_direction: client_scene::environment::XYZ {
            x: -0.45 / n,
            y: -1.0 / n,
            z: 0.35 / n,
        },
        sun_intensity: 3.2,
        sun_color: rgb(1.0, 0.96, 0.88),
        sky_intensity: 0.55,
        sky_color: rgb(1.0, 1.0, 1.0),
        ground_color: rgb(0.32, 0.36, 0.25),
        env_intensity: 0.9,
        exposure: 1.1,
        night: 0.0,
        sun_up: 1.0,
        lamps: 0.0,
        ..Lighting::default()
    }
}

/// The pages' clear colour, `(0.62, 0.77, 0.9)` on screen: the linear colour the image processing at `exposure`
/// shows as that.
fn page_clear(exposure: f64) -> [f64; 3] {
    const IN: [[f64; 3]; 3] = [
        [0.59719, 0.35458, 0.04823],
        [0.07600, 0.90834, 0.01566],
        [0.02840, 0.13383, 0.83777],
    ];
    const OUT: [[f64; 3]; 3] = [
        [1.60475, -0.53108, -0.07367],
        [-0.10208, 1.10813, -0.00605],
        [-0.00327, -0.07276, 1.07602],
    ];
    let mul = |m: &[[f64; 3]; 3], v: [f64; 3]| m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]);
    let shown = |c: [f64; 3]| {
        let v = mul(&IN, c.map(|x| x * exposure));
        let fit = v.map(|v| {
            (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.4329510) + 0.238081)
        });
        mul(&OUT, fit).map(|x| x.clamp(0.0, 1.0).powf(1.0 / 2.2))
    };
    let want = [0.62, 0.77, 0.9];
    let mut c = want.map(|x: f64| x.powf(2.2));
    for _ in 0..40 {
        let got = shown(c);
        c = std::array::from_fn(|k| c[k] * (want[k] / got[k].max(1e-6)).powf(2.2));
    }
    c
}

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

    /// Whether a frame from `camera` with `light` at `size` would draw what was drawn last (nothing to draw).
    pub fn same(&self, camera: &Camera, light: &Light, size: (u32, u32)) -> bool {
        // (A reflection marked and not yet due wants its frame.)
        self.drawn == Some((*camera, *light, size)) && !self.mirrors.waiting()
    }

    /// Update the active weather state, invalidating cached frame equality only when changed.
    pub fn set_weather(&mut self, weather: client_base::weather::WeatherState) {
        if (self.weather.overcast - weather.overcast).abs() > 1e-4
            || (self.weather.rain - weather.rain).abs() > 1e-4
            || self.weather.kind != weather.kind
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
    fn main_skip(&self) -> u32 {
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

    /// A template's `parts` added in play at `m` with `flags` (Build mode's previews built for real, the thing in
    /// hand): their meshes and instances, made with the lot's material slots (`slot` in the vertices). None when
    /// there is no room left.
    pub fn add(&mut self, gpu: &Gpu, parts: &[Part], m: &[f32; 16], flags: u32) -> Option<Added> {
        let added = add_parts(&mut self.core, gpu, self.region, parts, m, flags);
        self.drawn = None;
        added
    }

    /// What `add` added, gone.
    pub fn remove(&mut self, added: Added) {
        remove_parts(&mut self.core, self.region, added);
        self.drawn = None;
    }

    /// The side core: what outlives a lot (the street's draw groups), in regions of its own, drawn in the
    /// lot's passes with the lot's material slots and handed to the next lot with the picture (`into_parts`). Made
    /// on first use.
    pub fn side(&mut self, gpu: &Gpu) -> &mut Core {
        self.side_with(gpu, [1 << 20, 3 << 20, 4096])
    }

    /// `side`, made (if it is not yet) with room for `[vertices, indices, instances]`: what its owner will put in it,
    /// so its buffers seldom grow (a buffer grown makes every bundle of the side core recorded again).
    pub fn side_with(&mut self, gpu: &Gpu, [vertices, indices, instances]: [u32; 3]) -> &mut Core {
        self.drawn = None;
        let steps = &self.cull_steps;
        self.side.get_or_insert_with(|| {
            let mut side = Core::with(
                gpu,
                &Config {
                    views: VIEWS as u32,
                    // (Drawn in every phase of the lot's passes, as the core: with fewer, a later phase indexed the next view's bundles,
                    // past the end at the last mirror.)
                    phases: PHASES as u32,
                    cluster_tris: CLUSTER_TRIS,
                    vertices,
                    indices,
                    instances,
                    first_instance: None,
                },
                cull::Cull::with(&gpu.device, VIEWS as u32, steps.clone()),
            );
            side.draws.share(PRE, MAIN);
            side
        })
    }

    /// The side core's generation (bumped when a buffer of it grows: every bundle of it is recorded again) and its
    /// GPU bytes (geometry, the rest), for the bench.
    pub fn side_stats(&self) -> Option<(u32, (u64, u64))> {
        self.side.as_ref().map(|s| (s.generation(), s.bytes()))
    }

    /// The bench's census of the draw commands: every view's commands as its bundles were last recorded, each as
    /// (core: 0 the lot's, 1 the side's; view; phase; pipeline key; region; its row of that core's indirect
    /// arguments; why it is in its bundle: `Draws::census`), and a copy of each core's indirect arguments on its way back (`Readback::take`: five words a
    /// row, the second the instances the cull left the command). A view not drawn in the last frame (the sun's
    /// picture, a lamp's layer, a mirror between its turns) has the counts of its last cull.
    pub fn census(&self, gpu: &Gpu) -> (Vec<crate::gpu::Readback>, Vec<[u32; 7]>) {
        let cores: Vec<&Core> = std::iter::once(&self.core).chain(&self.side).collect();
        let mut commands = Vec::new();
        for (c, core) in cores.iter().enumerate() {
            for v in 0..VIEWS {
                commands.extend(core.census(v).into_iter().map(
                    |[phase, pipeline, region, row, why]| {
                        [c as u32, v as u32, phase, pipeline, region, row, why]
                    },
                ));
            }
        }
        (cores.iter().map(|c| c.read(gpu, false)).collect(), commands)
    }

    /// A view's name in the census, and a pipeline key's (its kind).
    pub fn census_names(view: u32, pipeline: u32) -> (String, String) {
        let v = view as usize;
        let view = match v {
            MAIN => "main".to_string(),
            PRE => "pre".to_string(),
            _ if v >= MIRROR => format!("mirror {}", v - MIRROR),
            _ if v >= LAMP => format!("lamp {}", v - LAMP),
            _ if v == SUN => "sun still".to_string(),
            _ => "sun movers".to_string(),
        };
        let kind = match KINDS.get(pipeline as usize) {
            Some(k) => format!("{k:?}"),
            None => format!("resident {}", pipeline.saturating_sub(residents::KEY)),
        };
        (view, kind)
    }

    /// Whether the side core is made (handed on by the last lot, or used already).
    pub fn has_side(&self) -> bool {
        self.side.is_some()
    }

    /// `parts` into region `region` of the side core (`side`) at `m` with `flags`: their meshes and instances. A
    /// still caster tells the sun's map. None when there is no room (the buffers grow: never, in practice).
    pub fn side_add(
        &mut self,
        gpu: &Gpu,
        region: u32,
        parts: &[Part],
        m: &[f32; 16],
        flags: u32,
    ) -> Option<Added> {
        let added = add_parts(self.side(gpu), gpu, region, parts, m, flags);
        if flags & flags::CASTS_SUN != 0 {
            self.sun.moved(false);
        }
        added
    }

    /// Runs of the triangles of side instance `whole`'s mesh (`runs`: index ranges of `part`, which `side_add` made
    /// it of) as meshes of their own in `region`, each an instance like it: culled by its own sphere, none with
    /// vertices or indices of its own (`Meshes::add_run`). To be taken away with the mesh, or before.
    pub fn side_runs(
        &mut self,
        gpu: &Gpu,
        region: u32,
        whole: u32,
        part: &Part,
        runs: &[std::ops::Range<u32>],
    ) -> Added {
        let side = self.side(gpu);
        let like = *side.instances.get(whole);
        let mut added = Added::default();
        for run in runs {
            let corners = part.indices[run.start as usize..run.end as usize]
                .iter()
                .map(|i| part.vertices[*i as usize].position);
            let sphere = crate::gpu::meshes::sphere(corners);
            let mesh = side
                .meshes
                .add_run(like.mesh, run.start, run.end - run.start, sphere);
            let id = side.instances.add(InstanceRow { mesh, ..like });
            side.draws.place(region, part.kind as u32, id);
            added.meshes.push(mesh);
            added.instances.push(id);
        }
        if like.flags & flags::CASTS_SUN != 0 && !runs.is_empty() {
            self.sun.moved(false);
        }
        added
    }

    /// Side instances `hide` hidden and `show` shown, where both draw the same triangles (a street group's mesh
    /// whole or square by square): the sun's map is not told, its picture stands.
    pub fn side_swap(&mut self, hide: &[u32], show: &[u32]) {
        let Some(side) = &mut self.side else {
            return;
        };
        for (ids, hidden) in [(hide, true), (show, false)] {
            for &id in ids {
                if (side.instances.get(id).flags & flags::HIDDEN != 0) != hidden {
                    side.instances.set_hidden(id, hidden);
                }
            }
        }
        self.drawn = None;
    }

    /// What `side_add` added to `region`, gone.
    pub fn side_remove(&mut self, region: u32, added: Added) {
        let Some(side) = &mut self.side else {
            return;
        };
        if remove_parts(side, region, added) {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Copies of the side core's meshes `meshes` (a model's, each drawn by its kind) in `region` at `copies`
    /// (column-major), with `flags`: their instances, copy by copy. A still caster tells the sun's map.
    pub fn side_place(
        &mut self,
        gpu: &Gpu,
        region: u32,
        meshes: &[(u32, Kind)],
        copies: &[[f32; 16]],
        flags: u32,
    ) -> Vec<u32> {
        let side = self.side(gpu);
        let mut ids = Vec::with_capacity(copies.len() * meshes.len());
        for m in copies {
            ids.extend(place(
                side,
                region,
                meshes,
                InstanceRow::rows_of(m),
                flags,
                (u32::MAX, 0),
            ));
        }
        if flags & flags::CASTS_SUN != 0 && !copies.is_empty() {
            self.sun.moved(false);
        }
        ids
    }

    /// Instances `ids` of `side_place` gone from `region`.
    pub fn side_unplace(&mut self, region: u32, ids: &[u32]) {
        let Some(side) = &mut self.side else {
            return;
        };
        let mut casts = false;
        for &id in ids {
            casts |= side.instances.get(id).flags & flags::CASTS_SUN != 0;
            side.draws.unplace(region, id);
            side.instances.remove(id);
        }
        if casts {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Instances `ids` of the core (`side`: of the side core) raised by `dy` m, the sun's map told: what the world
    /// draws, when the datum it is drawn lower by moves (`applyDatum`).
    pub fn lift(&mut self, side: bool, ids: &[u32], dy: f32) {
        let core = match (side, &mut self.side) {
            (false, _) => &mut self.core,
            (true, Some(s)) => s,
            (true, None) => return,
        };
        for &id in ids {
            let mut rows = core.instances.get(id).rows;
            rows[1][3] += dy;
            self.sun.set_transform(core, id, rows, false);
        }
        self.drawn = None;
    }

    /// Side instances `ids` moved to `rows` (the cars): the sun's map told as `set_placement` does. True when
    /// one moved.
    pub fn side_move(&mut self, ids: &[u32], rows: [[f32; 4]; 3]) -> bool {
        let Some(side) = &mut self.side else {
            return false;
        };
        let mut moved = false;
        for &id in ids {
            if side.instances.get(id).rows != rows {
                self.sun.set_transform(side, id, rows, false);
                moved = true;
            }
        }
        if moved {
            self.drawn = None;
        }
        moved
    }

    /// How many side instances were hidden or shown since the side core's last upload (a caller's "did it change").
    pub fn side_flips(&self) -> usize {
        self.side.as_ref().map_or(0, |s| s.instances.flips.len())
    }

    /// Side instances `ids` hidden or shown. A still caster tells the sun's map.
    pub fn side_hidden(&mut self, ids: &[u32], hidden: bool) {
        let Some(side) = &mut self.side else {
            return;
        };
        let mut casts = false;
        for &id in ids {
            let row = side.instances.get(id);
            if (row.flags & flags::HIDDEN != 0) != hidden {
                casts |= row.flags & flags::CASTS_SUN != 0;
                side.instances.set_hidden(id, hidden);
            }
        }
        if casts {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Flag `bit` of side instance `id` set as each says (`flags::IN_RUN`, `IN_TOWN`: left out by the cameras, kept
    /// by the sun's map, which is not told: it draws what it drew).
    pub fn side_flags(&mut self, ids: impl IntoIterator<Item = (u32, bool)>, bit: u32) {
        let Some(side) = &mut self.side else {
            return;
        };
        for (id, on) in ids {
            if side.instances.set_flag(id, bit, on) {
                side.draws.flags_changed(id);
            }
        }
        self.drawn = None;
    }

    /// Side instances `ids` at their brightness (`colour`, sRGB RGBA8) and strength past it (`extra`,
    /// `glow_extra`): the street's lamp glass and pools by the hour.
    pub fn side_tint(&mut self, ids: &[u32], colour: u32, extra: u32) {
        let Some(side) = &mut self.side else {
            return;
        };
        for &id in ids {
            side.instances.set_colour(id, colour);
            side.instances.set_extra(id, extra);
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

    /// Vertices `first..` of side mesh `mesh` written again (as many as given; the same count, the same indices): a
    /// set of window panes taken into the lit glass or out of it, a bit a set, no batch or bundle made again.
    pub fn side_rewrite(&mut self, gpu: &Gpu, mesh: u32, first: u32, vertices: &[Vertex]) {
        let Some(side) = &mut self.side else {
            return;
        };
        let row = side.meshes.row(mesh);
        debug_assert!(first + vertices.len() as u32 <= row.vertex_count);
        let at = row.base_vertex + first;
        side.meshes.write_vertices(&gpu.queue, at, vertices);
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

    /// The scene targets at `size`, made when it changes.
    fn targets(&mut self, gpu: &Gpu, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let make = |format, samples| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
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
                let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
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
mod tests {
    use super::*;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::pipelines::How;

    /// A quad 1 m a side facing -z (the camera), its four corners' colours `c` (left bottom, right bottom, right top,
    /// left top), uv 0..1.
    fn quad(slot: u16, c: [[u8; 4]; 4]) -> (Vec<Vertex>, Vec<u32>) {
        let at = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        let v = (0..4)
            .map(|i| Vertex {
                position: [at[i][0], at[i][1], 0.0],
                normal: [0, 0, -32767],
                slot,
                colour: c[i],
                uv: [at[i][0] + 0.5, 0.5 - at[i][1]],
            })
            .collect();
        (v, vec![0, 1, 2, 0, 2, 3])
    }

    fn at(x: f64, y: f64, z: f64) -> [f64; 16] {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15], m[12], m[13], m[14]) = (1.0, 1.0, 1.0, 1.0, x, y, z);
        m
    }

    /// The surface features drawn side by side on this machine's GPU (Medium: MSAA 4, alpha to coverage) and read back
    /// from the canvas: each against the same thing without it.
    #[test]
    fn the_surface_features_draw() {
        let (w, h) = (960, 540);
        let Some(mut renderer) = renderer(w, h) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let surface = |scene: &mut Scene, f: &dyn Fn(&mut Surface)| {
            let mut s = Surface::plain(0.8, 0.0);
            f(&mut s);
            scene.surface(s)
        };
        let lawn = surface(&mut scene, &|_| {});
        let ground = scene.ground([0.0; 3], [30.0; 2], lawn, [90, 140, 60, 255]);
        scene.place(ground, &at(0.0, 0.0, 0.0), flags::SHOWN);
        // (A thing: its template from `make(slot)`, the surface `f`, placed at (x, y) on the row facing the camera.)
        let mut spots: Vec<(f64, f64)> = Vec::new();
        let mut thing = |scene: &mut Scene,
                         kind: Kind,
                         f: &dyn Fn(&mut Surface),
                         make: &dyn Fn(u16) -> (Vec<Vertex>, Vec<u32>),
                         (x, y): (f64, f64),
                         (flag, colour, extra): (u32, u32, u32)| {
            let slot = surface(scene, f);
            let (v, i) = make(slot);
            let t = scene.single(kind, v, i);
            scene.place_tinted(t, &at(x, y, 0.0), flags::SHOWN | flag, colour, extra);
            spots.push((x, y));
            spots.len() - 1
        };
        let ball_of = |colour: [u8; 4]| {
            move |slot: u16| {
                let (mut v, i) = ball(16, 1.0, colour);
                v.iter_mut().for_each(|v| v.slot = slot);
                (v, i)
            }
        };
        let plain_quad = |colour: [u8; 4]| move |slot: u16| quad(slot, [colour; 4]);
        let none = (0, u32::MAX, 0);
        let blue = u32::from_le_bytes([0, 0, 255, 255]);
        let row = |i: usize, top: bool| ((i as f64 - 4.0) * 1.4, if top { 2.6 } else { 1.0 });
        // Top row: tint-white on white and on red; stripes and without; whitewash and without; plain metal and not.
        let tint_white = thing(
            &mut scene,
            Kind::Opaque,
            &|_| {},
            &ball_of([255; 4]),
            row(0, true),
            (flags::TINT_WHITE, blue, 0),
        );
        let tint_red = thing(
            &mut scene,
            Kind::Opaque,
            &|_| {},
            &ball_of([200, 40, 40, 255]),
            row(1, true),
            (flags::TINT_WHITE, blue, 0),
        );
        let grey = [128, 128, 128, 255];
        let striped = thing(
            &mut scene,
            Kind::Opaque,
            &|s| s.flags = mat::STRIPES,
            &plain_quad(grey),
            row(2, true),
            none,
        );
        let unstriped = thing(
            &mut scene,
            Kind::Opaque,
            &|_| {},
            &plain_quad(grey),
            row(3, true),
            none,
        );
        let washed = thing(
            &mut scene,
            Kind::Opaque,
            &|s| s.flags = mat::WHITEWASH,
            &plain_quad(grey),
            row(4, true),
            none,
        );
        let chrome = |flag: u32| {
            move |s: &mut Surface| {
                (s.roughness, s.metal, s.flags) = (0.1, 1.0, flag);
            }
        };
        let plain_metal = thing(
            &mut scene,
            Kind::Opaque,
            &chrome(mat::PLAIN),
            &ball_of([255; 4]),
            row(5, true),
            none,
        );
        let file_metal = thing(
            &mut scene,
            Kind::Opaque,
            &chrome(0),
            &ball_of([255; 4]),
            row(6, true),
            none,
        );
        let in_alpha = {
            let a = (client_scene::geometry::encode_finish(0.1, 1.0) * 255.0).round() as u8;
            thing(
                &mut scene,
                Kind::Opaque,
                &|s| s.flags = mat::PLAIN | mat::FINISH_IN_ALPHA,
                &ball_of([255, 255, 255, a]),
                row(7, true),
                none,
            )
        };
        // Bottom row: sheen and without; a clear coat; a cut-out; glass over red; two glows; a film.
        let dark = [60, 50, 70, 255];
        let sheen = thing(
            &mut scene,
            Kind::Opaque,
            &|s| s.sheen = [0.3, 0.3, 0.3, 0.5],
            &ball_of(dark),
            row(0, false),
            none,
        );
        let unsheened = thing(
            &mut scene,
            Kind::Opaque,
            &|_| {},
            &ball_of(dark),
            row(1, false),
            none,
        );
        let coat = thing(
            &mut scene,
            Kind::Opaque,
            &|s| s.coat = [1.0, 0.1],
            &ball_of(dark),
            row(2, false),
            none,
        );
        let cut = thing(
            &mut scene,
            Kind::Cutout,
            &|s| s.cutout = 0.5,
            &|slot| {
                quad(
                    slot,
                    [
                        [200, 200, 200, 0],
                        [200, 200, 200, 255],
                        [200, 200, 200, 255],
                        [200, 200, 200, 0],
                    ],
                )
            },
            row(3, false),
            none,
        );
        let red = thing(
            &mut scene,
            Kind::Opaque,
            &|_| {},
            &plain_quad([220, 30, 30, 255]),
            row(4, false),
            none,
        );
        let glass = thing(
            &mut scene,
            Kind::Glass,
            &|s| (s.roughness, s.colour) = (0.05, [0.72, 0.79, 0.81]),
            &plain_quad([255, 255, 255, 71]),
            (row(4, false).0, 1.0),
            none,
        );
        // (The glass a little in front of the red, half as wide: the red's sides bare.)
        let rows = &mut scene.placed.last_mut().expect("placed").rows;
        (rows[2][3], rows[0][0]) = (-0.3, 0.5);
        let glow = |strength: f32| (0, u32::MAX, glow_extra(0, strength));
        let glow_one = thing(
            &mut scene,
            Kind::Glow,
            &|_| {},
            &ball_of([255, 200, 100, 255]),
            row(5, false),
            glow(1.0),
        );
        let glow_more = thing(
            &mut scene,
            Kind::Glow,
            &|_| {},
            &ball_of([255, 200, 100, 255]),
            row(6, false),
            glow(1.5),
        );
        let film = thing(
            &mut scene,
            Kind::Film,
            &|_| {},
            &plain_quad([40, 220, 40, 128]),
            row(7, false),
            none,
        );
        // A decal on the ground, in its plane, in front of the rows.
        let paint = surface(&mut scene, &|_| {});
        let (mut v, i) = quad(paint, [[250; 4]; 4]);
        for v in &mut v {
            v.position = [v.position[0] * 2.0, 0.0, v.position[1] * 2.0];
            v.normal = [0, 32767, 0];
        }
        let decal = scene.single(Kind::Decal, v, i);
        scene.place(decal, &at(0.0, 0.0, -3.0), flags::SHOWN);

        let sun = test_sun(&mut renderer, [0.0, 1.5, 0.0], 9.0);
        let mut lot = Lot::new(
            &renderer.gpu,
            &layouts,
            &set,
            &scene,
            &[],
            [0.0, 1.5, 0.0],
            9.0,
            sun,
        )
        .expect("made");
        // (The shipped sky's reflections: a metal shows them.)
        lot.set_sky(&renderer.gpu, &crate::assets::sky::committed());
        let camera = Camera {
            eye: [0.0, 2.2, -12.0],
            target: [0.0, 1.7, 0.0],
            fov: 0.7,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 12.0 * 60.0,
            shading: Shading::Classic,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        let shoot = |renderer: &mut crate::frame::Renderer, lot: &mut Lot, now: f64| {
            renderer.gate.scene_changed();
            renderer.frame(now, 0.0, |frame| lot.draw(frame, &camera, &light, (w, h)));
            let gpu = &renderer.gpu;
            let texture = gpu.stand_in().expect("no canvas: the stand-in");
            let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(w * h * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            gpu.queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            read.slice(..).get_mapped_range().unwrap().to_vec()
        };
        let px = shoot(&mut renderer, &mut lot, 16.0);
        // Again with the finish-in-alpha ball's row turned into the same finish by the row's scalars.
        let in_alpha_slot = scene
            .surfaces
            .iter()
            .position(|s| s.flags & mat::FINISH_IN_ALPHA != 0)
            .expect("slot");
        let mut scalar = Surface::plain(0.1, 1.0);
        scalar.flags = mat::PLAIN;
        renderer.gpu.queue.write_buffer(
            &lot.own[0],
            (in_alpha_slot * size_of::<MaterialRow>()) as u64,
            bytemuck::bytes_of(&MaterialRow::of(&scalar, 0, 0, 0)),
        );
        let px_scalar = shoot(&mut renderer, &mut lot, 33.0);
        let gpu = &renderer.gpu;
        // (The canvas' format: bgra or rgba.)
        let bgra = matches!(
            gpu.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        // The picture, to judge by eye: target/tmp/surface-features.png.
        {
            let rgba: Vec<u8> = px
                .chunks(4)
                .flat_map(|c| {
                    if bgra {
                        [c[2], c[1], c[0], 255]
                    } else {
                        [c[0], c[1], c[2], 255]
                    }
                })
                .collect();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
            std::fs::create_dir_all(&path).unwrap();
            let file = std::fs::File::create(path.join("surface-features.png")).unwrap();
            let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
            png.set_color(png::ColorType::Rgba);
            png.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
        let vp = lot.block.view_proj;
        let screen = |p: [f64; 3]| {
            let c: Vec<f32> = (0..4)
                .map(|r| {
                    vp[0][r] * p[0] as f32
                        + vp[1][r] * p[1] as f32
                        + vp[2][r] * p[2] as f32
                        + vp[3][r]
                })
                .collect();
            (
                ((c[0] / c[3]) * 0.5 + 0.5) * w as f32,
                (0.5 - (c[1] / c[3]) * 0.5) * h as f32,
            )
        };
        // The mean colour over a square `half` m either side of (x, y) + `d` on the thing's plane.
        let mean_in = |px: &[u8], (x, y): (f64, f64), d: (f64, f64), half: f64| {
            let (a, b) = (
                screen([x + d.0 - half, y + d.1 + half, -0.5]),
                screen([x + d.0 + half, y + d.1 - half, -0.5]),
            );
            let mut sum = [0.0f64; 3];
            let mut n = 0.0;
            for py in a.1 as u32..=b.1 as u32 {
                for pxl in a.0 as u32..=b.0 as u32 {
                    let o = ((py * w + pxl) * 4) as usize;
                    let c = [px[o], px[o + 1], px[o + 2]];
                    let c = if bgra { [c[2], c[1], c[0]] } else { c };
                    (0..3).for_each(|k| sum[k] += f64::from(c[k]));
                    n += 1.0;
                }
            }
            sum.map(|s| s / n)
        };
        let mean = |at: (f64, f64), d: (f64, f64), half: f64| mean_in(&px, at, d, half);
        let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let s = |i: usize| spots[i];
        // Tint-white: the white ball takes the blue, the red one keeps its own.
        let (tw, tr) = (
            mean(s(tint_white), (0.0, 0.0), 0.15),
            mean(s(tint_red), (0.0, 0.0), 0.15),
        );
        assert!(tw[2] > tw[0] + 40.0, "tint on white: {tw:?}");
        assert!(tr[0] > tr[2] + 40.0, "no tint on red: {tr:?}");
        // Stripes vary along a row of pixels and darken a little; whitewash lightens.
        let spread = |i: usize| {
            let row: Vec<f64> = (0..20)
                .map(|k| lum(mean(s(i), (-0.4 + k as f64 * 0.04, 0.0), 0.005)))
                .collect();
            let m = row.iter().sum::<f64>() / 20.0;
            (
                m,
                (row.iter().map(|x| (x - m).powi(2)).sum::<f64>() / 20.0).sqrt(),
            )
        };
        let ((sm, sd), (um, ud)) = (spread(striped), spread(unstriped));
        assert!(
            sd > ud + 2.0 && sm < um && sm > um * 0.85,
            "stripes {sm} ± {sd} against {um} ± {ud}"
        );
        assert!(
            lum(mean(s(washed), (0.0, 0.0), 0.3)) > um + 20.0,
            "whitewash"
        );
        // A plain metal's lower half reflects the sky, not the ground: brighter than a file's metal.
        let lower = |i: usize| lum(mean(s(i), (0.0, -0.3), 0.1));
        assert!(
            lower(plain_metal) > lower(file_metal) + 2.0,
            "plain metal {} against {}",
            lower(plain_metal),
            lower(file_metal)
        );
        // The plain finish from the vertex alpha is the same as from the row's scalars (8 bits: roughness 0.098).
        let fa = mean_in(&px, s(in_alpha), (0.0, 0.0), 0.35);
        let fb = mean_in(&px_scalar, s(in_alpha), (0.0, 0.0), 0.35);
        assert!(
            (0..3).all(|k| (fa[k] - fb[k]).abs() < 2.5),
            "finish in alpha {fa:?} against {fb:?}"
        );
        // Sheen brightens cloth towards its rim; a clear coat adds a highlight.
        let rim = |i: usize| lum(mean(s(i), (0.4, 0.0), 0.04));
        assert!(
            rim(sheen) > rim(unsheened) + 3.0,
            "sheen {} against {}",
            rim(sheen),
            rim(unsheened)
        );
        assert!(
            lum(mean(s(coat), (0.0, 0.0), 0.4)) > lum(mean(s(unsheened), (0.0, 0.0), 0.4)) + 1.0,
            "coat"
        );
        // The cut-out is gone where its alpha is under its cut, whole where over.
        // (Beside it: the lawn behind.)
        let sky = mean(s(cut), (-0.7, 0.0), 0.05);
        let (gone, kept) = (
            mean(s(cut), (-0.35, 0.0), 0.08),
            mean(s(cut), (0.35, 0.0), 0.08),
        );
        assert!(
            (0..3).all(|k| (gone[k] - sky[k]).abs() < 6.0),
            "cut away {gone:?} against what is behind {sky:?}"
        );
        assert!(
            (0..3).any(|k| (kept[k] - sky[k]).abs() > 30.0),
            "kept {kept:?}"
        );
        // Glass: the red through it, changed.
        let (through, bare) = (
            mean(s(glass), (0.0, 0.0), 0.2),
            mean(s(red), (0.4, 0.0), 0.04),
        );
        assert!(
            through[0] > through[1] + 20.0 && (through[1] - bare[1]).abs() > 10.0,
            "glass {through:?} over {bare:?}"
        );
        // Glows add, the stronger more; the film blends its green.
        let (g1, g2) = (
            lum(mean(s(glow_one), (0.0, 0.0), 0.2)),
            lum(mean(s(glow_more), (0.0, 0.0), 0.2)),
        );
        assert!(g2 > g1 + 5.0, "glow 1.5 {g2} against 1 {g1}");
        let behind = mean(s(film), (0.7, 0.0), 0.05);
        let filmed = mean(s(film), (0.0, 0.0), 0.2);
        assert!(
            filmed[1] > filmed[0] + 30.0 && filmed[1] > behind[1] - 40.0,
            "film {filmed:?} over {behind:?}"
        );
        // The decal in the ground's own plane wins over it.
        let (paint_px, lawn_px) = (screen([0.0, 0.0, -3.0]), screen([2.5, 0.0, -3.0]));
        let at_px = |(x, y): (f32, f32)| {
            let o = ((y as u32 * w + x as u32) * 4) as usize;
            lum([f64::from(px[o]), f64::from(px[o + 1]), f64::from(px[o + 2])])
        };
        assert!(
            at_px(paint_px) > at_px(lawn_px) + 60.0,
            "decal {} against the lawn {}",
            at_px(paint_px),
            at_px(lawn_px)
        );
        assert_eq!(pipelines::made_in_play(), 0);
    }

    /// A ball on the ground, a wall that only casts and a low wall that is only shown, drawn twice through the
    /// renderer: both views draw, the sun map's casters are what cast, an equal frame is known as equal, and nothing
    /// is made in play or reported by the device (the test renderer panics on an error).
    /// A map goes into the biggest array it fills (a larger file from its level of that size), or into none.
    #[test]
    fn a_map_takes_the_array_of_its_size() {
        let file = |format, width: u32, height: u32, chain: u32| Ktx2 {
            format,
            width,
            height,
            levels: vec![Vec::new(); chain as usize],
        };
        let bc7 = wgpu::TextureFormat::Bc7RgbaUnorm;
        assert_eq!(MAP_SIZES, [1024, 512]);
        assert_eq!(size_class(&file(bc7, 1024, 1024, 11)), Some(0));
        assert_eq!(size_class(&file(bc7, 2048, 2048, 12)), Some(0));
        assert_eq!(size_class(&file(bc7, 512, 512, 10)), Some(1));
        assert_eq!(size_class(&file(bc7, 256, 256, 9)), None);
        assert_eq!(size_class(&file(bc7, 1024, 512, 11)), None);
        assert_eq!(size_class(&file(bc7, 1024, 1024, 4)), None);
        let etc = wgpu::TextureFormat::Etc2Rgba8Unorm;
        assert_eq!(size_class(&file(etc, 1024, 1024, 11)), None);
    }

    #[test]
    fn a_lot_draws_its_views() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let at = |x: f64, y: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, y);
            m
        };
        scene.place(lawn, &at(0.0, 0.0), flags::SHOWN);
        scene.place(1, &at(0.0, 0.5), flags::SHOWN | flags::CASTS_SUN);
        scene.place(1, &at(3.0, 0.5), flags::CASTS_SUN);
        scene.place(1, &at(-3.0, 0.5), flags::SHOWN);
        assert_eq!(scene.maps(), Vec::<String>::new());
        let gpu = &renderer.gpu;
        let mut sun = SunShadow::new(
            gpu,
            &mut renderer.budget,
            &renderer.quality.settings,
            Diag::default(),
        );
        sun.set_square(sun_shadow::Square {
            centre: [0.0; 3],
            radius: 10.0,
            relief: 0.0,
        });
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).expect("made");
        let camera = Camera {
            eye: [-8.0, 6.0, -8.0],
            target: [0.0; 3],
            fov: 0.7,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 10.0 * 60.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        // Main view: the ground and two balls' batches, and the sky; the sun map: the casting ones, drawn once.
        for (now, draws) in [(16.0, (3, 1)), (33.0, (3, 0))] {
            lot.plan(&mut renderer.budget, &light);
            renderer.gate.scene_changed();
            renderer.frame(now, 0.0, |frame| {
                lot.draw(frame, &camera, &light, (320, 180))
            });
            assert_eq!(
                lot.draws, draws,
                "one batch a (pipeline, mesh) in each view"
            );
        }
        assert!(lot.same(&camera, &light, (320, 180)));
        assert_eq!(pipelines::made_in_play(), 0);
    }
    /// The wind in `wgsl/lib/plants.wgsl` is `client_scene::nature`'s (`WIND`, `wind_kind`): the CPU's sway (things on
    /// branches) and the shader's must not drift apart.
    #[test]
    fn the_shaders_wind_is_the_scenes() {
        use client_scene::nature::{WIND, wind_kind};
        let source = pipelines::FILES
            .iter()
            .find(|(f, _)| *f == "wind.wgsl")
            .unwrap()
            .1;
        let v = |x: &[f64]| {
            x.iter()
                .map(|x| format!("{x:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let g = WIND.gust;
        let [a, b] = WIND.sway;
        for line in [
            format!("const WIND_DIR: vec2f = vec2f({});", v(&WIND.dir)),
            format!("const WIND_PHASE: vec2f = vec2f({});", v(&WIND.phase)),
            format!(
                "const WIND_GUST: vec4f = vec4f({});",
                v(&[g.base, g.amp, g.rate, g.phase])
            ),
            format!(
                "const WIND_SWAY_A: vec3f = vec3f({});",
                v(&[a.weight, a.rate, a.phase])
            ),
            format!(
                "const WIND_SWAY_B: vec3f = vec3f({});",
                v(&[b.weight, b.rate, b.phase])
            ),
            format!(
                "const WIND_BARK: vec4f = vec4f({});",
                v(&wind_kind("material.finish.bark").unwrap())
            ),
            format!(
                "const WIND_LEAVES: vec4f = vec4f({});",
                v(&wind_kind("material.finish.foliage").unwrap())
            ),
        ] {
            assert!(source.contains(&line), "wind.wgsl lacks `{line}`");
        }
        assert_eq!(
            wind_kind("material.finish.foliage"),
            wind_kind("material.finish.leafcards")
        );
    }

    /// The plants' kinds (`wgsl/wind.wgsl`) are drawn in the main view and cast in the sun's map, as an opaque thing.
    #[test]
    fn plants_draw_and_cast() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
        for kind in [Kind::Opaque, Kind::Trunk, Kind::Foliage] {
            let (v, i) = ball(12, 1.0, [255; 4]);
            scene.templates.push(vec![Part {
                kind,
                vertices: v,
                indices: i,
                cuts: Vec::new(),
            }]);
        }
        let at = |x: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, 0.5);
            m
        };
        scene.place(lawn, &at(0.0), flags::SHOWN);
        for (t, x) in [(1, -3.0), (2, 0.0), (3, 3.0)] {
            scene.place(t, &at(x), flags::SHOWN | flags::CASTS_SUN);
        }
        let mut sun = SunShadow::new(
            &renderer.gpu,
            &mut renderer.budget,
            &renderer.quality.settings,
            Diag::default(),
        );
        sun.set_square(sun_shadow::Square {
            centre: [0.0; 3],
            radius: 10.0,
            relief: 0.0,
        });
        let mut lot = Lot::new(
            &renderer.gpu,
            &layouts,
            &set,
            &scene,
            &[],
            [0.0; 3],
            10.0,
            sun,
        )
        .expect("made");
        let camera = Camera {
            eye: [-8.0, 6.0, -8.0],
            target: [0.0; 3],
            fov: 0.7,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 10.0 * 60.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        lot.plan(&mut renderer.budget, &light);
        renderer.gate.scene_changed();
        renderer.frame(16.0, 0.0, |frame| {
            lot.draw(frame, &camera, &light, (320, 180))
        });
        assert_eq!(
            lot.draws,
            (5, 3),
            "the ground, three balls and the sky; three cast"
        );
    }
}
