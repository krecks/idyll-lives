//! The viewed lot's contents drawn: the placed things from `client_scene::objects` (`LotObjects`: which show, their
//! matrices, moving parts, chairs pulled up, ridden things hidden), their contact
//! shadows, the props at rest on them, and the items (food, dishes, the mould on food gone off), as copies of the
//! lot's templates (`lot::Scene`, `lot::Lot`).
//!
//! A thing's model is built a template a moving part (-1: the still body), so each part
//! draws from its own matrix buffer (`GroupDraws::buffer_of`); the motion writes those buffers and `apply` sends the
//! rows it changed to the copies drawn from them. A contact shadow shape is a grid of vertices at its tile's texel
//! centres, its opacity in the vertex alpha (`wgsl/overlay.wgsl`): the same bilinear read as an atlas, without a
//! texture binding the scene layout does not have.
//!
//! Not here: fences, gates and garden light pools, mirrors, a player's resizing and paint, the entries' primitive
//! parts and stand-in blocks for missing files. Glows: a template a part's glowing pieces, a copy a thing, lit by
//! `apply`.

use crate::assets::model::LoadedFile;
use crate::gpu::instances::flags;
use crate::gpu::meshes::Vertex;
use crate::lamps::lamp_casts;
use crate::lot::{Kind, Lot, Part, Pieces, Scene, Surface, glow_extra, pieces, wound};
use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::content_types_a::Layer;
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::ItemPlacement;
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row, storey_shown};
use client_scene::characters::residents::ParkedAt;
use client_scene::contact_shadow::{CONTACT_TILE, ContactPiece, ContactShape, contact_shape};
use client_scene::items::{ItemView, MOLD_COLOR, MOLD_OPACITY, place_items, shown_items};
use client_scene::math::{compose, invert, multiply, quat_yaw_pitch_roll};
use client_scene::model_clips::{ClipTrack, ModelClip};
use client_scene::model_entry::ModelEntryX;
use client_scene::model_parts_a::{Floats, sphere_data};
use client_scene::model_parts_b::{GlowPiece, data_box, glow_data};
use client_scene::object_motion::MotionParts;
use client_scene::objects::{
    LotObjects, LotView, LotWorld, Outline, PlacedObject, RestProps, TemplateGlow, TemplateInfo,
    Updated, plan,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The props drawn at rest on a thing, by its kind: the prop's model, where and turned how (degrees) in the thing's
/// frame.
const REST_PROPS: &[(&str, &str, [f64; 3], [f64; 3])] = &[(
    "phoneBooth",
    "tool.receiver",
    [-0.1, 1.42, -0.31],
    [-90.0, 0.0, 0.0],
)];

/// The things' instance flags: drawn, and casting the sun's shadow.
const DRAWN: u32 = flags::SHOWN | flags::CASTS_SUN;

/// The lot in view: its storeys' rows, the plot (tiles: x, z, w, d on the ground's rows) and the storey in view.
#[derive(Clone, Debug)]
pub struct PlotView {
    pub layout: StoreyLayout,
    pub plot: [f64; 4],
    pub storey: f64,
    /// The parts of the building that may not be shown open: nothing in them drawn.
    pub closed: std::rc::Rc<Vec<client_scene::flat_lids::ClosedPart>>,
}

impl PlotView {
    fn inside(&self, x: f64, z: f64, margin: f64) -> bool {
        let [px, pz, w, d] = self.plot;
        x >= px - margin && x <= px + w + margin && z >= pz - margin && z <= pz + d + margin
    }
}

impl LotView for PlotView {
    fn storey(&self) -> f64 {
        self.storey
    }
    fn storey_of(&self, z: f64) -> f64 {
        storey_of_row(&self.layout, z)
    }
    fn row_of(&self, k: f64) -> f64 {
        storey_row(&self.layout, k)
    }
    fn in_view(&self, x: f64, z: f64, margin: f64) -> bool {
        self.inside(x, z, margin)
    }
    fn closed(&self, x: f64, z: f64, k: f64) -> bool {
        client_scene::flat_lids::in_closed(&self.closed, x, z, k)
    }
}

impl crate::interact::pick::Storeys for PlotView {
    fn storey(&self) -> f64 {
        self.storey
    }
    fn storey_of(&self, z: f64) -> f64 {
        storey_of_row(&self.layout, z)
    }
    fn row_of(&self, k: f64) -> f64 {
        storey_row(&self.layout, k)
    }
}

impl ItemView for PlotView {
    fn storey_of(&self, z: f64) -> f64 {
        storey_of_row(&self.layout, z)
    }
    fn shown(&self, k: f64) -> bool {
        storey_shown(k, self.storey)
    }
    fn ground_z(&self, z: f64) -> f64 {
        z - storey_row(&self.layout, storey_of_row(&self.layout, z))
    }
    fn storey_height(&self) -> f64 {
        WALL_HEIGHT
    }
    fn in_view(&self, x: f64, z: f64, k: f64) -> bool {
        self.inside(x, z, 0.0) && !client_scene::flat_lids::in_closed(&self.closed, x, z, k)
    }
}

/// Whether a thing on storey `k` shows with storey `view` in view: those of the storeys shown (`storey_shown`), and
/// stairs down (`down`, on the basement) with any storey from the ground up too, rising through its floor.
pub fn shown(k: f64, down: bool, view: f64) -> bool {
    storey_shown(k, view) || (down && view >= 0.0)
}

/// `view` with the things and the items of every storey, the basement's too (a lot is built once for them all).
struct Every(PlotView);

impl LotView for Every {
    fn storey(&self) -> f64 {
        self.0.storey
    }
    fn storey_of(&self, z: f64) -> f64 {
        LotView::storey_of(&self.0, z)
    }
    fn row_of(&self, k: f64) -> f64 {
        LotView::row_of(&self.0, k)
    }
    fn in_view(&self, x: f64, z: f64, margin: f64) -> bool {
        LotView::in_view(&self.0, x, z, margin)
    }
    fn closed(&self, x: f64, z: f64, k: f64) -> bool {
        self.0.closed(x, z, k)
    }
    fn every_storey(&self) -> bool {
        true
    }
}

impl ItemView for Every {
    fn storey_of(&self, z: f64) -> f64 {
        ItemView::storey_of(&self.0, z)
    }
    fn shown(&self, _: f64) -> bool {
        true
    }
    fn ground_z(&self, z: f64) -> f64 {
        self.0.ground_z(z)
    }
    fn storey_height(&self) -> f64 {
        self.0.storey_height()
    }
    fn in_view(&self, x: f64, z: f64, margin: f64) -> bool {
        ItemView::in_view(&self.0, x, z, margin)
    }
}

/// The model keys the contents of `world` in `view` need files for: the shown things', the items', the props', on
/// every storey.
pub fn models(
    world: &LotWorld,
    items: &[ItemPlacement],
    content: &Content,
    entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
    view: &PlotView,
) -> Vec<String> {
    let every = Every(view.clone());
    let groups = plan(world, content, entry, &every);
    let mut out: Vec<String> = groups.iter().map(|g| g.model.clone()).collect();
    out.extend(
        shown_items(items, content, &every)
            .into_iter()
            .map(|(m, _)| m),
    );
    for &(kind, key, ..) in REST_PROPS {
        if groups
            .iter()
            .any(|g| g.objects.iter().any(|&i| world.objects[i].def == kind))
        {
            out.push(key.to_string());
        }
    }
    let mut seen = HashSet::new();
    out.retain(|m| seen.insert(m.clone()));
    out
}

/// A model built for the lot: its scene templates, one a moving part (the still body first), what the lot's logic
/// reads of it, and each template's triangles in model space (the table tuck's CPU copy).
struct Model {
    templates: Vec<usize>,
    /// Per `info.glows`, its glow's template (a mesh a part, unlit, added).
    glows: Vec<usize>,
    info: Rc<TemplateInfo>,
    geometry: Vec<(Vec<f32>, Vec<u32>)>,
    has_mirror: bool,
}

impl Model {
    fn remap(&self, map: &dyn Fn(usize) -> usize) -> Model {
        Model {
            templates: self.templates.iter().map(|&t| map(t)).collect(),
            glows: self.glows.iter().map(|&t| map(t)).collect(),
            info: self.info.clone(),
            geometry: self.geometry.clone(),
            has_mirror: self.has_mirror,
        }
    }
}

/// A file's clips in a build's model space (`space`; no resize, so no hinge shifts).
fn build_clips(clips: &[(String, ModelClip)], space: &[f64; 16]) -> Vec<(String, ModelClip)> {
    let mut inverse = [0.0; 16];
    invert(space, &mut inverse);
    let built = |poses: &[f32]| -> Vec<f32> {
        let mut out = Vec::with_capacity(poses.len());
        let (mut back, mut done) = ([0.0; 16], [0.0; 16]);
        for pose in poses.as_chunks::<16>().0 {
            // Into the file's space, posed, and out again.
            let pose: Vec<f64> = pose.iter().map(|&v| f64::from(v)).collect();
            multiply(&inverse, &pose, &mut back);
            multiply(&back, space, &mut done);
            out.extend(done.map(|v| v as f32));
        }
        out
    };
    clips
        .iter()
        .map(|(name, clip)| {
            let tracks = clip
                .tracks
                .iter()
                .map(|t| ClipTrack {
                    part: t.part,
                    poses: built(&t.poses),
                    depth: t.depth,
                })
                .collect();
            (
                name.clone(),
                ModelClip {
                    duration: clip.duration,
                    tracks,
                },
            )
        })
        .collect()
}

fn floats(f: &Floats) -> Vec<f32> {
    (0..f.len()).map(|i| f.get(i) as f32).collect()
}

/// The model `entry` of `file`: a template a moving part, its height, bottom and outline, its moving parts and clips,
/// and with `contact` its contact shadow's shape (things on the floor or a top).
fn model(
    scene: &mut Scene,
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    contact: bool,
) -> Model {
    let p: Pieces = pieces(entry, file, finish);
    let boxes: Vec<_> = p.list.iter().map(|x| data_box(&x.2.positions)).collect();
    let lo = |k: usize| boxes.iter().map(|b| b.lo[k]).fold(f64::INFINITY, f64::min);
    let hi = |k: usize| {
        boxes
            .iter()
            .map(|b| b.hi[k])
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let parts: Vec<i32> = (-1..file.parts.len() as i32).collect();
    let mut templates = Vec::with_capacity(parts.len());
    let mut geometry = Vec::with_capacity(parts.len());
    for &part in &parts {
        templates.push(scene.template_of(file, &p, Some(part), finish));
        let (mut positions, mut indices) = (Vec::new(), Vec::new());
        for x in p.list.iter().filter(|x| file.pieces[x.0].part == part) {
            let first = (positions.len() / 3) as u32;
            positions.extend(floats(&x.2.positions));
            indices.extend(x.2.indices.iter().map(|i| first + i));
        }
        geometry.push((positions, indices));
    }
    // The glass goes with the still body (the lot's copies are placed by it).
    let mirrors_before = scene.mirrors.len();
    scene.add_mirrors(templates[0], entry, &p);
    let has_mirror = scene.mirrors.len() > mirrors_before;
    // What glows (a lamp's shade, a screen, a fire): its faces again in the glow's colour, a mesh a part they're on.
    let (mut glows, mut glow_templates) = (Vec::new(), Vec::new());
    for &part in &parts {
        let on: Vec<_> = p
            .list
            .iter()
            .filter(|x| file.pieces[x.0].part == part)
            .filter_map(|x| Some((x, x.1.as_ref()?.glow.as_deref()?)))
            .collect();
        if on.is_empty() {
            continue;
        }
        let screen = on.iter().any(|(x, _)| {
            x.1.as_ref().and_then(|o| o.screen).unwrap_or_else(|| {
                let name = file.pieces[x.0].material_name.to_lowercase();
                ["screen", "crt", "projection"]
                    .iter()
                    .any(|k| name.contains(k))
            })
        });
        let list: Vec<GlowPiece> = on
            .iter()
            .map(|(x, color)| GlowPiece { data: &x.2, color })
            .collect();
        let data = glow_data(&list);
        let slot = scene.surface(Surface::plain(1.0, 0.0));
        scene.templates.push(vec![Part {
            kind: Kind::Glow,
            vertices: crate::assets::model::vertices(&data, slot),
            indices: data.indices,
            cuts: Vec::new(),
        }]);
        glow_templates.push(scene.templates.len() - 1);
        glows.push(TemplateGlow { part, screen });
    }
    let shape = contact
        .then(|| {
            let list: Vec<ContactPiece> = p
                .list
                .iter()
                .map(|x| ContactPiece {
                    positions: x.2.positions.clone(),
                    indices: x.2.indices.clone(),
                })
                .collect();
            contact_shape(&list)
        })
        .flatten();
    let some = !boxes.is_empty();
    let info = TemplateInfo {
        height: if some { hi(1).max(0.0) } else { 0.0 },
        bottom: some.then(|| lo(1)),
        outline: some.then(|| Outline {
            min_x: lo(0),
            max_x: hi(0),
            min_z: lo(2),
            max_z: hi(2),
        }),
        motion: (!file.parts.is_empty()).then(|| {
            Rc::new(MotionParts {
                parts: parts.clone(),
                clips: build_clips(&file.clips, &p.space),
            })
        }),
        contact: shape.map(Rc::new),
        glows,
        mirrors: Vec::new(),
    };
    Model {
        templates,
        glows: glow_templates,
        info: Rc::new(info),
        geometry,
        has_mirror,
    }
}

/// A model as the lot's things build it (`model`, no contact shadow), for a dev page's clips: a template a
/// moving part (the still body first, then `info.motion`'s parts in order) and what is known of it.
pub fn model_parts(
    scene: &mut Scene,
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
) -> (Vec<usize>, Rc<TemplateInfo>) {
    let m = model(scene, entry, file, finish, false);
    (m.templates, m.info)
}

/// A contact shadow's mesh: a vertex at each texel centre of its tile over the unit square (x along the tile's
/// columns, z along its rows: the blob's u and v), its opacity the texel's.
fn contact_grid(scene: &mut Scene, shape: &ContactShape) -> usize {
    let slot = scene.surface(Surface::plain(1.0, 0.0));
    let t = CONTACT_TILE;
    let at = |i: usize| (i as f32 + 0.5) / t as f32 - 0.5;
    let vertices: Vec<Vertex> = (0..t * t)
        .map(|n| Vertex {
            position: [at(n % t), 0.0, at(n / t)],
            normal: [0, 32767, 0],
            slot,
            colour: [0, 0, 0, shape.alpha[n]],
            uv: [0.0; 2],
        })
        .collect();
    let mut indices = Vec::with_capacity((t - 1) * (t - 1) * 6);
    for j in 0..t - 1 {
        for i in 0..t - 1 {
            let a = (j * t + i) as u32;
            let (b, c, d) = (a + 1, a + t as u32, a + t as u32 + 1);
            indices.extend([a, b, c, b, d, c]);
        }
    }
    // (Wound as every surface is: the GPU cull's normal cone takes it as facing up.)
    wound(&vertices, &mut indices);
    scene.templates.push(vec![Part {
        kind: Kind::Contact,
        vertices,
        indices,
        cuts: Vec::new(),
    }]);
    scene.templates.len() - 1
}

/// New surfaces and templates appended to `Lot` during `Contents::patch_objects`, to keep `Made::scene` aligned.
pub struct PatchedScene {
    pub surfaces: Vec<Surface>,
    pub templates: Vec<Vec<Part>>,
}

/// The lot's contents as drawn: the things' logic and, per matrix buffer, the placements its copies are.
pub struct Contents {
    pub objects: LotObjects,
    /// Per `ObjectBuffers` buffer: (copy, placement) for each copy drawn from it.
    copies: HashMap<usize, Vec<(usize, usize)>>,
    /// Per `LotObjects::glows`, its copies' placements.
    glows: Vec<Vec<usize>>,
    /// The props at rest, each kind's copies' placements.
    rest: Vec<(RestProps, Vec<usize>)>,
    /// Per item model: its template and height (None: no file).
    item_models: HashMap<String, Option<(usize, f64)>>,
    mould: usize,
    /// The items' placements now.
    items: Vec<usize>,
    /// The items' pick boxes: a plate on a table is picked before the table.
    pub item_boxes: Vec<crate::interact::pick::PickBox>,
    /// The storey each thing is on (by id), and each copy's placement with its thing's storey and whether it is a
    /// flight of stairs down: the copies of the things on storeys not shown are out of sight (`set_storey`).
    on: HashMap<i64, f64>,
    down: HashSet<i64>,
    /// Each copy's placement with its thing's storey, whether it is a flight of stairs down and whether it stands
    /// in a room (out of sight under the roof of a house drawn whole: `whole`).
    levels: Vec<(usize, (f64, bool, bool))>,
    /// The house is drawn whole from the town view: the things in its rooms are left out.
    pub whole: bool,
    /// Each thing's placements (by id), each thing's body and moving-part placements (for pops), and those
    /// ridden off or held in Build mode now (`hide_ridden`, `hide_held`).
    of_thing: HashMap<i64, Vec<usize>>,
    body_of_thing: HashMap<i64, Vec<usize>>,
    ridden: HashSet<i64>,
    held: Option<i64>,
    /// The town's rides (`RideAt`) by id: their template, size and turn as placed; and those left out by a place now,
    /// each placed there (`set_away`).
    rides: HashMap<i64, (usize, f64, f64)>,
    away: HashMap<i64, (usize, [f64; 3])>,
    /// The ground dug away over a basement in view (x0, z0, x1, z1): the rides left out on it are out of sight, as
    /// the things on the ground storey are (`set_storey`), not hanging over the pit (`dig`).
    dug: Option<[f64; 4]>,
    /// Off-lot ride home placements kept in `of_thing` when `patch_objects` rebuilds placed objects.
    ride_of_thing: Vec<(i64, usize)>,
    /// Cached built models (`"{model}|{contact}"`), contact shadow grids, and rest props templates on `Lot`.
    models: HashMap<String, Option<Rc<Model>>>,
    contacts: Vec<(Rc<ContactShape>, usize)>,
    rest_templates: HashMap<String, usize>,
    /// Template indices on `Lot` (still body first, then moving parts) for each object body placement
    /// (`Contents::templates_of`).
    placed_templates: HashMap<usize, Rc<[usize]>>,
}

/// A bike or an e-scooter of the town (content `vehicle`) for the lot: its id, model, its
/// placement's size and turn (`placement_variation`), and where it stands at home (column-major, on its ground) when
/// that is off the viewed lot (None: one of the viewed lot's own things, drawn only where a rider leaves it out).
///
/// shortcut: the model's near version wherever it stands, none left out past `FAR` or outside the chunks streamed
/// in, in the model's own colours (not the player's: `painted`); the far version and the paint with the street's.
pub struct RideAt {
    pub id: i64,
    pub key: String,
    pub size: f64,
    pub turn: f64,
    pub home: Option<[f64; 16]>,
}

impl Contents {
    /// The contents of `world` in `view` into `scene` (its templates and the things' copies; the items are placed on
    /// the made lot by `set_items`): the shown things built by `LotObjects` with their templates from `files`
    /// (by model key; a model without a file draws nothing), their contact shadows and props at rest, and templates for
    /// the shown items' models.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        scene: &mut Scene,
        world: &LotWorld,
        items: &[ItemPlacement],
        content: &Content,
        entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
        files: &HashMap<String, LoadedFile>,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
        view: &PlotView,
        town_rides: &[RideAt],
    ) -> Contents {
        let groups = plan(world, content, entry, &Every(view.clone()));
        // One model a key and shadow rule (a player's size and paint are not built yet: their groups share it).
        let mut by_model: HashMap<String, Option<Rc<Model>>> = HashMap::new();
        let (objects, drawn, built) = build_lot_objects(
            scene,
            world,
            content,
            entry,
            files,
            finish,
            view,
            groups,
            &mut by_model,
            &|_| None,
        );
        let (contacts, rest_templates) = extra_templates(
            scene,
            &objects,
            world,
            entry,
            files,
            finish,
            &[],
            &HashMap::new(),
        );
        let Emitted {
            on,
            down,
            rest,
            mut of_thing,
            body_of_thing,
            levels,
            copies,
            glows,
            placed_templates,
        } = emit_lot_objects(
            &mut |template, m, f| {
                let p = scene.placed.len();
                scene.place(template, &m.map(f64::from), f);
                p
            },
            &|shape| {
                contacts
                    .iter()
                    .find(|(s, _)| Rc::ptr_eq(s, shape))
                    .map(|&(_, t)| t)
                    .expect("prepared above")
            },
            &|key| rest_templates.get(key).copied(),
            world,
            content,
            view,
            &objects,
            &drawn,
            &built,
            HashMap::new(),
        );
        // The town's rides (`ParkedRides`): a template a model, a copy where each off the viewed lot stands at home.
        let mut ride_templates: HashMap<&str, usize> = HashMap::new();
        let mut rides = HashMap::new();
        let mut ride_of_thing = Vec::new();
        for r in town_rides {
            let template = match ride_templates.get(r.key.as_str()) {
                Some(&t) => t,
                None => {
                    let (Some(e), Some(f)) = (entry(&r.key), files.get(&r.key)) else {
                        continue;
                    };
                    let t = scene.template_of(f, &pieces(&e, f, finish), None, finish);
                    ride_templates.insert(&r.key, t);
                    t
                }
            };
            rides.insert(r.id, (template, r.size, r.turn));
            if let Some(m) = &r.home {
                let p = scene.placed.len();
                of_thing.entry(r.id).or_default().push(p);
                ride_of_thing.push((r.id, p));
                scene.place(template, m, DRAWN);
            }
        }
        // The items' models, and the mould's film (a flattened sphere, blended, casting nothing).
        let mut item_models = HashMap::new();
        for (key, _) in shown_items(items, content, &Every(view.clone())) {
            let made = entry(&key).zip(files.get(&key)).map(|(e, f)| {
                let p = pieces(&e, f, finish);
                let height = p
                    .list
                    .iter()
                    .map(|x| data_box(&x.2.positions).hi[1])
                    .fold(0.0, f64::max);
                (scene.template_of(f, &p, None, finish), height)
            });
            item_models.insert(key, made);
        }
        let slot = scene.surface(Surface::plain(0.9, 0.0));
        let colour = MOLD_COLOR.map(|c| (c * 255.0).round() as u8);
        let film = sphere_data(1.0, 1.0, 1.0, 6.0);
        let mut vertices = crate::assets::model::vertices(&film, slot);
        for v in &mut vertices {
            v.colour = [
                colour[0],
                colour[1],
                colour[2],
                (MOLD_OPACITY * 255.0).round() as u8,
            ];
        }
        let mut indices = film.indices;
        wound(&vertices, &mut indices);
        scene.templates.push(vec![Part {
            kind: Kind::Glass,
            vertices,
            indices,
            cuts: Vec::new(),
        }]);
        let mould = scene.templates.len() - 1;
        let mut objects = objects;
        // (Every buffer is in the scene as built.)
        objects.buffers().take_uploads();
        Contents {
            objects,
            copies,
            glows,
            rest,
            item_models,
            mould,
            items: Vec::new(),
            item_boxes: Vec::new(),
            on,
            down,
            levels,
            whole: false,
            of_thing,
            body_of_thing,
            ridden: HashSet::new(),
            held: None,
            rides,
            away: HashMap::new(),
            dug: None,
            ride_of_thing,
            models: by_model,
            contacts,
            rest_templates,
            placed_templates,
        }
    }

    /// Rebuilds placed furniture/objects directly onto `lot` without rebuilding the lot, street, house, or terrain.
    /// Returns `None` if an unseen `.pcmodel`/`.ktx2` asset is not yet cached, a mirror changed, or mesh buffers are full.
    #[allow(clippy::too_many_arguments)]
    pub fn patch_objects(
        &mut self,
        gpu: &crate::device::Gpu,
        lot: &mut Lot,
        world: &LotWorld,
        prev_objects: &[Rc<client_base::protocol_build::ObjectPlacement>],
        base_scene: &Scene,
        content: &Content,
        entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
        files: &HashMap<String, LoadedFile>,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
        find_map: &dyn Fn(&str) -> Option<Rc<crate::assets::ktx2::Ktx2>>,
        has_map_asset: &dyn Fn(&str) -> bool,
        view: &PlotView,
        ambient_range: f64,
    ) -> Option<PatchedScene> {
        let groups = plan(world, content, entry, &Every(view.clone()));
        for g in &groups {
            if entry(&g.model).is_some() && !files.contains_key(&g.model) {
                return None;
            }
        }
        for &(kind, key, ..) in REST_PROPS {
            if groups
                .iter()
                .any(|g| g.objects.iter().any(|&i| world.objects[i].def == kind))
                && entry(key).is_some()
                && !files.contains_key(key)
            {
                return None;
            }
        }
        let mirror_sig = |objs: &[Rc<client_base::protocol_build::ObjectPlacement>]| -> Vec<_> {
            let every = Every(view.clone());
            let mut sigs = Vec::new();
            for o in objs {
                let k = LotView::storey_of(&every, o.z);
                let (x, z) = (o.x + o.w / 2.0, o.z - every.row_of(k) + o.d / 2.0);
                if !LotView::in_view(&every, x, z, 0.0) || every.closed(x, z, k) {
                    continue;
                }
                let model = client_scene::objects::object_model(content, o);
                let (key, _) = model_key(content, &o.def, &model);
                if self
                    .models
                    .get(&key)
                    .and_then(|m| m.as_ref())
                    .is_some_and(|m| m.has_mirror)
                {
                    sigs.push((
                        o.def.clone(),
                        o.x.to_bits(),
                        o.z.to_bits(),
                        o.w.to_bits(),
                        o.d.to_bits(),
                        o.rot.to_bits(),
                        o.turn.map(f64::to_bits),
                        o.offset.map(|a| [a[0].to_bits(), a[1].to_bits()]),
                        o.lift.map(f64::to_bits),
                        o.size.map(|a| [a[0].to_bits(), a[1].to_bits()]),
                        o.tall.map(f64::to_bits),
                        o.colors.clone(),
                    ));
                }
            }
            sigs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            sigs
        };

        // (Reads only the placements and the old model cache: settled before anything is built.)
        if mirror_sig(prev_objects) != mirror_sig(world.objects) {
            return None;
        }
        let mut scratch = Scene {
            layers: base_scene.layers,
            surfaces: base_scene.surfaces.clone(),
            ..Scene::default()
        };
        let base_surfaces = scratch.surfaces.len();
        let base_templates = base_scene.templates.len();
        let mut added_models: HashMap<String, Option<Rc<Model>>> = HashMap::new();

        let (mut objects, drawn, _built) = build_lot_objects(
            &mut scratch,
            world,
            content,
            entry,
            files,
            finish,
            view,
            groups,
            &mut added_models,
            &|key| self.models.get(key).cloned(),
        );
        if !scratch.mirrors.is_empty() || added_models.values().flatten().any(|m| m.has_mirror) {
            return None;
        }
        let (mut added_contacts, mut added_rest) = extra_templates(
            &mut scratch,
            &objects,
            world,
            entry,
            files,
            finish,
            &self.contacts,
            &self.rest_templates,
        );
        for (_, t) in &mut added_contacts {
            *t += base_templates;
        }
        for t in added_rest.values_mut() {
            *t += base_templates;
        }
        for name in scratch.surfaces[base_surfaces..]
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal, &s.arm])
            .flatten()
        {
            if has_map_asset(name) && find_map(name).is_none() {
                return None;
            }
        }
        let added_tpls = lot.add_templates(gpu, &scratch.templates).ok()?;
        let new_surfaces = scratch.surfaces.split_off(base_surfaces);
        lot.push_surfaces(gpu, &new_surfaces, find_map);

        let remap = |idx: usize| -> usize {
            if idx < base_templates {
                idx
            } else {
                added_tpls[idx - base_templates]
            }
        };
        for (k, v) in added_models {
            let remapped = v.map(|m| Rc::new(m.remap(&|t| added_tpls[t])));
            self.models.insert(k, remapped);
        }
        let built: Vec<Option<Rc<Model>>> = objects
            .groups
            .iter()
            .map(|g| {
                let (key, _) = model_key(content, &world.objects[g.objects[0]].def, &g.model);
                self.models.get(&key).cloned().flatten()
            })
            .collect();
        for (shape, t) in added_contacts {
            self.contacts.push((shape, remap(t)));
        }
        for (k, t) in added_rest {
            self.rest_templates.insert(k, remap(t));
        }

        for (p, _) in std::mem::take(&mut self.levels) {
            lot.remove_placement(p);
        }
        let mut of_thing: HashMap<i64, Vec<usize>> = HashMap::new();
        for &(id, p) in &self.ride_of_thing {
            of_thing.entry(id).or_default().push(p);
        }
        let Emitted {
            on,
            down,
            rest,
            of_thing,
            body_of_thing,
            levels,
            copies,
            glows,
            placed_templates,
        } = emit_lot_objects(
            &mut |template, m, f| lot.add_placement(template, &m, f),
            &|shape| {
                self.contacts
                    .iter()
                    .find(|(s, _)| Rc::ptr_eq(s, shape))
                    .map(|&(_, t)| t)
                    .expect("prepared above")
            },
            &|key| self.rest_templates.get(key).copied(),
            world,
            content,
            view,
            &objects,
            &drawn,
            &built,
            of_thing,
        );
        objects.motion.set_ambient_range(ambient_range);
        objects.buffers().take_uploads();
        self.objects = objects;
        self.copies = copies;
        self.glows = glows;
        self.rest = rest;
        self.on = on;
        self.down = down;
        self.levels = levels;
        self.of_thing = of_thing;
        // (A mirror's glass follows its thing's placement for hiding and veiling: the same things, placed again.)
        for (id, old) in &self.body_of_thing {
            for (&from, &to) in old.iter().zip(body_of_thing.get(id).into_iter().flatten()) {
                lot.move_mirrors(from, to);
            }
        }
        self.body_of_thing = body_of_thing;
        self.placed_templates = placed_templates;

        self.set_storey(lot, view.storey);
        for id in self.ridden.iter().copied().chain(self.held) {
            for &p in self.of_thing.get(&id).into_iter().flatten() {
                lot.set_placement_hidden(p, true);
            }
        }
        Some(PatchedScene {
            surfaces: new_surfaces,
            templates: scratch.templates,
        })
    }

    /// Template indices on `Lot` (still body first, then moving parts) for body placement `placement`.
    pub fn templates_of(&self, placement: usize) -> &[usize] {
        self.placed_templates
            .get(&placement)
            .map_or(&[], |t| &t[..])
    }

    /// Body and moving-part placements for object `id` (excluding contact shadow, glows, and rest props).
    pub fn body_placements(&self, id: f64) -> &[usize] {
        self.body_of_thing
            .get(&(id as i64))
            .map_or(&[], Vec::as_slice)
    }

    /// The things numbered again as a new game numbers them (`to`: old id to new), drawn as they are: a town taken on
    /// in place.
    pub fn renumber(&mut self, to: &HashMap<i64, f64>) {
        let re = |id: i64| to.get(&id).map_or(id, |&n| n as i64);
        self.objects.renumber(to);
        self.on = std::mem::take(&mut self.on)
            .into_iter()
            .map(|(k, v)| (re(k), v))
            .collect();
        self.down = self.down.iter().map(|&id| re(id)).collect();
        self.of_thing = std::mem::take(&mut self.of_thing)
            .into_iter()
            .map(|(k, v)| (re(k), v))
            .collect();
        self.body_of_thing = std::mem::take(&mut self.body_of_thing)
            .into_iter()
            .map(|(k, v)| (re(k), v))
            .collect();
        self.ridden = self.ridden.iter().map(|&id| re(id)).collect();
        if let Some(id) = &mut self.held {
            *id = re(*id);
        }
        for (props, _) in &mut self.rest {
            props
                .ids
                .iter_mut()
                .for_each(|id| *id = re(*id as i64) as f64);
        }
    }

    /// The storey thing `id` is on (None: not placed).
    pub fn storey_of(&self, id: f64) -> Option<f64> {
        self.on.get(&(id as i64)).copied()
    }

    /// Whether thing `id` is a flight of stairs down to the basement (`shown`).
    pub fn down(&self, id: f64) -> bool {
        self.down.contains(&(id as i64))
    }

    /// `storey` in view: the things on storeys not shown out of sight on `lot` (they are built on every
    /// storey, the basement's too: no build when the view goes up or down), the others as they were.
    pub fn set_storey(&self, lot: &mut Lot, storey: f64) {
        for &(placement, (k, down, inside)) in &self.levels {
            lot.set_veiled(placement, !shown(k, down, storey) || self.whole && inside);
        }
    }

    fn sync_hidden_thing(&mut self, lot: &mut Lot, id: i64) {
        let hide = self.ridden.contains(&id) || self.held == Some(id);
        for &p in self.of_thing.get(&id).into_iter().flatten() {
            lot.set_placement_hidden(p, hide);
        }
        for g in &mut self.objects.glows {
            if g.ids.iter().any(|&gid| gid as i64 == id) {
                g.dirty = true;
            }
        }
    }

    /// The things ridden now (a bike, an e-scooter: the residents' `ridden`) not drawn where they stand, those no
    /// longer ridden drawn there again (unless held in Build mode).
    pub fn hide_ridden(&mut self, lot: &mut Lot, ridden: &HashSet<i64>) {
        let changed: Vec<i64> = ridden.symmetric_difference(&self.ridden).copied().collect();
        self.ridden.clone_from(ridden);
        for id in changed {
            self.sync_hidden_thing(lot, id);
        }
        self.apply_glows(lot);
    }

    /// The thing held in Build mode (or moved until its new place shows) not drawn where it stands, and the last
    /// held one drawn again (unless ridden off).
    pub fn hide_held(&mut self, lot: &mut Lot, held: Option<f64>) {
        let next = held.map(|id| id as i64);
        if next == self.held {
            return;
        }
        let prev = std::mem::replace(&mut self.held, next);
        for id in [prev, next].into_iter().flatten() {
            self.sync_hidden_thing(lot, id);
        }
        self.apply_glows(lot);
    }

    /// The town's rides left out by a place their riders are visiting (id: where and which way, on `ground`'s
    /// height there) drawn there (out of sight on the ground `dug`), those no longer left out taken away.
    pub fn set_away(
        &mut self,
        lot: &mut Lot,
        away: &HashMap<i64, ParkedAt>,
        ground: &dyn Fn(f64, f64) -> f64,
    ) {
        self.away.retain(|id, (p, _)| {
            let kept = away.contains_key(id);
            if !kept {
                lot.remove_placement(*p);
            }
            kept
        });
        for (id, at) in away {
            let Some(&(template, size, turn)) = self.rides.get(id) else {
                continue;
            };
            let spot = [at.x, at.yaw, at.z];
            if self.away.get(id).is_some_and(|(_, s)| *s == spot) {
                continue;
            }
            let mut m = [0.0; 16];
            let q = quat_yaw_pitch_roll(at.yaw + turn, 0.0, 0.0);
            compose(size, size, size, &q, at.x, ground(at.x, at.z), at.z, &mut m);
            let m32 = m.map(|v| v as f32);
            let p = match self.away.get_mut(id) {
                Some((p, s)) => {
                    lot.set_placement(*p, &m32);
                    *s = spot;
                    *p
                }
                None => {
                    let p = lot.add_placement(template, &m32, DRAWN);
                    self.away.insert(*id, (p, spot));
                    p
                }
            };
            lot.set_veiled(p, self.dug_at(spot));
        }
    }

    /// The rides left out standing inside `rect` (x0, z0, x1, z1, game space; None: nowhere) kept out of sight, now
    /// and as they are left out later (`set_away`): the ground dug away over a basement in view.
    pub fn dig(&mut self, lot: &mut Lot, rect: Option<[f32; 4]>) {
        self.dug = rect.map(|r| r.map(f64::from));
        for &(p, spot) in self.away.values() {
            lot.set_veiled(p, self.dug_at(spot));
        }
    }

    fn dug_at(&self, [x, _, z]: [f64; 3]) -> bool {
        self.dug.is_some_and(|r| crate::in_rect(r, x, z))
    }

    /// The placement of copy `i` of matrix buffer `buffer` (for picking: the thing's body).
    pub fn placement_of(&self, buffer: usize, i: usize) -> Option<usize> {
        self.copies
            .get(&buffer)?
            .iter()
            .find(|c| c.0 == i)
            .map(|c| c.1)
    }

    /// Sends the rows the things' logic changed (`ObjectBuffers::take_uploads`) to their copies on `lot`. Whether any.
    pub fn apply(&mut self, lot: &mut Lot) -> bool {
        let uploads = self.objects.buffers().take_uploads();
        for &(buffer, _) in &uploads {
            for &(i, placement) in self.copies.get(&buffer).into_iter().flatten() {
                lot.set_placement(placement, &self.objects.motion.hooks.row(buffer, i));
            }
        }
        let lit = self.apply_glows(lot);
        lit || !uploads.is_empty()
    }

    fn apply_glows(&mut self, lot: &mut Lot) -> bool {
        // The glows whose strengths changed: each copy's brightness its colour, its gain past 1 in `extra`.
        let mut lit = false;
        for (g, placed) in self.objects.glows.iter_mut().zip(&self.glows) {
            if !std::mem::take(&mut g.dirty) {
                continue;
            }
            lit = true;
            for (i, &placement) in placed.iter().enumerate() {
                let c = &g.colors[i * 4..i * 4 + 4];
                let level = u32::from((c[0].clamp(0.0, 1.0) * 255.0).round() as u8);
                let colour = level | level << 8 | level << 16 | 0xff << 24;
                let out =
                    self.held == Some(g.ids[i] as i64) || self.ridden.contains(&(g.ids[i] as i64));
                lot.set_glow(
                    placement,
                    colour,
                    glow_extra(0, c[3]),
                    out || !g.enabled || c[0] <= 0.0,
                );
            }
        }
        lit
    }

    /// The game's frame (`LotObjects::update`: clips, screens, fires) from the snapshot, sent to `lot`.
    pub fn update(
        &mut self,
        lot: &mut Lot,
        curr: &[f32],
        layout: &SnapshotLayout,
        now: f64,
        eye: [f64; 3],
    ) -> Updated {
        let updated = self.objects.update(curr, layout, now, eye);
        self.apply(lot);
        updated
    }

    /// Hides the props at rest on the things in `taken` (in a resident's hand), shows the others again.
    pub fn take_rest_props(&mut self, lot: &mut Lot, taken: &HashSet<i64>) {
        for (props, placed) in &mut self.rest {
            if props.take(taken) {
                for (m, &p) in props.matrices.as_chunks::<16>().0.iter().zip(placed.iter()) {
                    lot.set_placement(p, m);
                }
            }
        }
    }

    /// The items drawn on `lot` anew: those shown, a copy each of its model's template, and the
    /// mould's films. shortcut: a model whose template was not built with the lot (no file then) draws nothing until
    /// the lot is built again; the stand-in block and building it on arrival come with the template cache.
    pub fn set_items(
        &mut self,
        lot: &mut Lot,
        items: &[ItemPlacement],
        content: &Content,
        view: &PlotView,
    ) {
        for p in self.items.drain(..) {
            lot.remove_placement(p);
        }
        let models = &self.item_models;
        let height = |m: &str| models.get(m).copied().flatten().map_or(0.0, |t| t.1);
        let built = place_items(
            items,
            content,
            view,
            shown_items(items, content, view),
            &height,
        );
        self.item_boxes = (built.placed.iter())
            .map(|p| crate::interact::pick::PickBox {
                id: p.id,
                min_x: p.min_x,
                min_z: p.min_z,
                max_x: p.max_x,
                max_z: p.max_z,
                y0: p.y0,
                bottom: 0.0,
                height: p.height,
                hidden: false,
            })
            .collect();
        for (model, matrices) in &built.models {
            let Some(&Some((template, _))) = self.item_models.get(model) else {
                continue;
            };
            for m in matrices.as_chunks::<16>().0 {
                self.items.push(lot.add_placement(template, m, DRAWN));
            }
        }
        for m in built.molds.as_chunks::<16>().0 {
            self.items
                .push(lot.add_placement(self.mould, m, flags::SHOWN));
        }
    }
}

/// The model cache's key: one model per file and shadow rule (floor and surface things take contact shadows).
fn model_key(content: &Content, def: &str, model: &str) -> (String, bool) {
    let contact = matches!(
        content.object(def).and_then(|d| d.layer),
        None | Some(Layer::Floor | Layer::Surface)
    );
    (format!("{model}|{contact}"), contact)
}

/// The contact-shadow grids and rest props' templates the lot's objects need and `known_*` lack, added to `scene`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn extra_templates(
    scene: &mut Scene,
    objects: &LotObjects,
    world: &LotWorld,
    entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
    files: &HashMap<String, LoadedFile>,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    known_contacts: &[(Rc<ContactShape>, usize)],
    known_rest: &HashMap<String, usize>,
) -> (Vec<(Rc<ContactShape>, usize)>, HashMap<String, usize>) {
    let mut contacts: Vec<(Rc<ContactShape>, usize)> = Vec::new();
    for o in &objects.templates {
        let Some(shape) = o.contact.as_ref() else {
            continue;
        };
        if known_contacts
            .iter()
            .chain(&contacts)
            .all(|(s, _)| !Rc::ptr_eq(s, shape))
        {
            let t = contact_grid(scene, shape);
            contacts.push((shape.clone(), t));
        }
    }
    let mut rest_templates: HashMap<String, usize> = HashMap::new();
    for &(kind, key, ..) in REST_PROPS {
        let has_host = objects
            .placed
            .iter()
            .any(|p| world.objects.iter().any(|o| o.id == p.id && o.def == kind));
        if has_host
            && !known_rest.contains_key(key)
            && !rest_templates.contains_key(key)
            && let (Some(e), Some(f)) = (entry(key), files.get(key))
        {
            let t = scene.template_of(f, &pieces(&e, f, finish), None, finish);
            rest_templates.insert(key.to_string(), t);
        }
    }
    (contacts, rest_templates)
}

#[allow(clippy::too_many_arguments)]
fn build_lot_objects(
    scene: &mut Scene,
    world: &LotWorld,
    content: &Content,
    entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
    files: &HashMap<String, LoadedFile>,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    view: &PlotView,
    groups: Vec<client_scene::objects::Group>,
    by_model: &mut HashMap<String, Option<Rc<Model>>>,
    existing_model: &dyn Fn(&str) -> Option<Option<Rc<Model>>>,
) -> (LotObjects, Vec<u32>, Vec<Option<Rc<Model>>>) {
    let mut built: Vec<Option<Rc<Model>>> = Vec::with_capacity(groups.len());
    // Per group its copies' flags: a lamp that can cast casts no lamp's shadow (it would shadow its own light).
    let mut drawn = Vec::with_capacity(groups.len());
    for g in &groups {
        let def = content.object(&world.objects[g.objects[0]].def);
        let own = def.and_then(|d| d.light.as_ref()).is_some_and(lamp_casts);
        drawn.push(if own {
            DRAWN
        } else {
            DRAWN | flags::CASTS_LAMP
        });
        let (key, contact) = model_key(content, &world.objects[g.objects[0]].def, &g.model);
        let m = if let Some(found) = existing_model(&key) {
            found
        } else {
            by_model
                .entry(key)
                .or_insert_with(|| {
                    let (e, f) = (entry(&g.model)?, files.get(&g.model)?);
                    Some(Rc::new(model(scene, &e, f, finish, contact)))
                })
                .clone()
        };
        built.push(m);
    }
    let infos = built
        .iter()
        .map(|m| m.as_ref().map_or_else(Default::default, |m| m.info.clone()))
        .collect();
    let geometry = |n: usize| {
        built[n]
            .as_ref()
            .map_or_else(Vec::new, |m| m.geometry.clone())
    };
    let mut objects = LotObjects::new();
    // (Moving parts cast on every preset this lot draws; Low's rule is the sun map's.)
    objects.build(world, content, entry, view, groups, infos, true, &geometry);
    (objects, drawn, built)
}

/// What `emit_lot_objects` placed, keyed for the lot's later toggles.
struct Emitted {
    on: HashMap<i64, f64>,
    down: HashSet<i64>,
    rest: Vec<(RestProps, Vec<usize>)>,
    of_thing: HashMap<i64, Vec<usize>>,
    body_of_thing: HashMap<i64, Vec<usize>>,
    levels: Vec<(usize, (f64, bool, bool))>,
    copies: HashMap<usize, Vec<(usize, usize)>>,
    glows: Vec<Vec<usize>>,
    placed_templates: HashMap<usize, Rc<[usize]>>,
}

/// Places every copy of the lot's objects through `place_copy`; `of_thing` starts with what is placed already
/// (the town's rides).
#[allow(clippy::too_many_arguments)]
fn emit_lot_objects(
    place_copy: &mut dyn FnMut(usize, [f32; 16], u32) -> usize,
    contact_tpl: &dyn Fn(&Rc<ContactShape>) -> usize,
    rest_tpl: &dyn Fn(&str) -> Option<usize>,
    world: &LotWorld,
    content: &Content,
    view: &PlotView,
    objects: &LotObjects,
    drawn: &[u32],
    built: &[Option<Rc<Model>>],
    mut of_thing: HashMap<i64, Vec<usize>>,
) -> Emitted {
    let mut body_of_thing: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut levels: Vec<(usize, (f64, bool, bool))> = Vec::new();
    let mut copies: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    let mut glows = vec![Vec::new(); objects.glows.len()];
    let mut placed_templates = HashMap::new();
    let on: HashMap<i64, f64> = objects
        .placed
        .iter()
        .filter_map(|p| {
            let o = world.objects.iter().find(|o| o.id == p.id)?;
            Some((p.id as i64, LotView::storey_of(view, o.z)))
        })
        .collect();
    let down: HashSet<i64> = (world.objects.iter())
        .filter(|o| {
            on.get(&(o.id as i64)) == Some(&-1.0)
                && content.object(&o.def).and_then(|d| d.stairs) == Some(true)
        })
        .map(|o| o.id as i64)
        .collect();
    let inside: HashSet<i64> = (world.objects.iter())
        .filter(|o| {
            let (cx, cz) = ((o.x + o.w / 2.0).floor(), (o.z + o.d / 2.0).floor());
            cx >= 0.0
                && cz >= 0.0
                && cx < world.width
                && (world.rooms.get((cz * world.width + cx) as usize)).is_some_and(|r| *r != 0)
        })
        .map(|o| o.id as i64)
        .collect();
    let storey = |p: &PlacedObject| {
        let id = p.id as i64;
        (
            on.get(&id).copied().unwrap_or(0.0),
            down.contains(&id),
            inside.contains(&id),
        )
    };
    let by_copy: HashMap<(usize, usize), (f64, bool, bool)> = (objects.placed.iter())
        .map(|p| ((p.group, p.pop.index), storey(p)))
        .collect();
    let id_of: HashMap<(usize, usize), i64> = (objects.placed.iter())
        .map(|p| ((p.group, p.pop.index), p.id as i64))
        .collect();
    let mut put = |buffer: usize, i: usize, template: usize, m: [f32; 16], f: u32| -> usize {
        let p = place_copy(template, m, f);
        copies.entry(buffer).or_default().push((i, p));
        p
    };
    for n in 0..objects.draws.len() {
        let Some(model) = &built[n] else { continue };
        let motion = objects.templates[n].motion.clone();
        let d = objects.draws[n].clone();
        let shared: Rc<[usize]> = model.templates.as_slice().into();
        for (j, &template) in model.templates.iter().enumerate() {
            let buffer = d.buffer_of(motion.as_deref(), j);
            for i in 0..d.count {
                let m = objects.motion.hooks.row(buffer, i);
                let mover = if j > 0 { flags::MOVER } else { 0 };
                let p = put(buffer, i, template, m, drawn[n] | mover);
                if j == 0 {
                    placed_templates.insert(p, shared.clone());
                }
                if let Some(&k) = by_copy.get(&(n, i)) {
                    levels.push((p, k));
                }
                if let Some(&id) = id_of.get(&(n, i)) {
                    of_thing.entry(id).or_default().push(p);
                    body_of_thing.entry(id).or_default().push(p);
                }
            }
        }
        for (&g, &template) in d.glows.iter().zip(&model.glows) {
            let buffer = objects.glows[g].matrices;
            for i in 0..d.count {
                let m = objects.motion.hooks.row(buffer, i);
                let p = put(buffer, i, template, m, flags::SHOWN | flags::HIDDEN);
                glows[g].push(p);
                if let Some(&k) = by_copy.get(&(n, i)) {
                    levels.push((p, k));
                }
            }
        }
    }
    if let Some(buffer) = objects.shadows.as_ref().map(|s| s.buffer) {
        for i in 0..objects.placed.len() {
            let group = objects.placed[i].group;
            let Some(shape) = objects.templates[group].contact.as_ref() else {
                continue;
            };
            let template = contact_tpl(shape);
            let m = objects.motion.hooks.row(buffer, i);
            let p = put(buffer, i, template, m, flags::SHOWN);
            levels.push((p, storey(&objects.placed[i])));
            of_thing
                .entry(objects.placed[i].id as i64)
                .or_default()
                .push(p);
        }
    }
    let mut rest = Vec::new();
    for &(kind, key, at, turn) in REST_PROPS {
        let hosts: Vec<&PlacedObject> = objects
            .placed
            .iter()
            .filter(|p| world.objects.iter().any(|o| o.id == p.id && o.def == kind))
            .collect();
        let held: Vec<(f64, [f32; 16])> = hosts
            .iter()
            .map(|p| (p.id, objects.motion.hooks.row(p.pop.matrices, p.pop.index)))
            .collect();
        if held.is_empty() {
            continue;
        }
        let Some(template) = rest_tpl(key) else {
            continue;
        };
        let props = RestProps::new(&held, at, turn);
        let placed = props
            .matrices
            .as_chunks::<16>()
            .0
            .iter()
            .zip(&hosts)
            .map(|(m, host)| {
                let p = place_copy(template, *m, DRAWN);
                levels.push((p, storey(host)));
                of_thing.entry(host.id as i64).or_default().push(p);
                p
            })
            .collect();
        rest.push((props, placed));
    }
    Emitted {
        on,
        down,
        rest,
        of_thing,
        body_of_thing,
        levels,
        copies,
        glows,
        placed_templates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stairs_down_show_from_the_ground_up_and_in_the_basement() {
        assert!(shown(-1.0, false, -1.0) && !shown(0.0, false, -1.0) && !shown(1.0, false, -1.0));
        assert!(!shown(-1.0, false, 0.0) && shown(0.0, false, 1.0) && !shown(2.0, false, 1.0));
        assert!(shown(-1.0, true, -1.0) && shown(-1.0, true, 0.0) && shown(-1.0, true, 2.0));
    }
    use crate::frame::Diag;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::lot::{Camera, Light};
    use crate::pipelines::{How, Key, Layouts, Set};
    use client_base::render_types::Shading;

    /// A clip in the identity space is the file's; in a turned space each pose is the turn's inverse, the pose, the
    /// turn (row-vector layout: a vertex times them in that order).
    #[test]
    fn clips_follow_the_build_space() {
        let mut pose = [0.0f32; 16];
        (pose[0], pose[5], pose[10], pose[15], pose[12]) = (1.0, 1.0, 1.0, 1.0, 2.0);
        let clips = vec![(
            "open".to_string(),
            ModelClip {
                duration: 1.0,
                tracks: vec![ClipTrack {
                    part: 0.0,
                    poses: pose.to_vec(),
                    depth: 0.0,
                }],
            },
        )];
        let mut id = [0.0; 16];
        client_scene::math::identity(&mut id);
        assert_eq!(build_clips(&clips, &id), clips);
        // A half turn about y: the part's move along +x in the file is along -x in the build.
        let mut half = [0.0; 16];
        client_scene::math::rotation_y(std::f64::consts::PI, &mut half);
        let built = &build_clips(&clips, &half)[0].1.tracks[0].poses;
        assert!(
            (built[12] + 2.0).abs() < 1e-5 && built[14].abs() < 1e-5,
            "{built:?}"
        );
    }

    /// A lamp's glowing pieces (its shade and bulb: overrides with `glow`) are a glow template of the still body, in
    /// the glow's colour linearised once more (#FFD9A0 is 255, 179, 91), lit by its lamp, not a screen.
    #[test]
    fn a_lamps_shade_glows() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/models/lighting/floorLampSimple.glb"
        );
        let file = crate::assets::model::read(&std::fs::read(path).expect("the lamp's file"))
            .expect("read");
        let glow = serde_json::json!({ "finish": "material.finish.gloss", "glow": "#FFD9A0" });
        let entry: ModelEntryX = serde_json::from_value(serde_json::json!({
            "type": "model", "url": "floorLampSimple.glb", "materials": { "bulb": glow, "shade": glow }
        }))
        .expect("an entry");
        let mut scene = Scene::default();
        let m = model(&mut scene, &entry, &file, &|_| None, true);
        assert_eq!(
            m.info.glows,
            vec![TemplateGlow {
                part: -1,
                screen: false
            }]
        );
        let part = &scene.templates[m.glows[0]][0];
        let glowing: usize = file
            .pieces
            .iter()
            .filter(|p| p.material_name == "bulb" || p.material_name == "shade")
            .map(|p| p.data.positions.len() / 3)
            .sum();
        assert!(glowing > 0);
        assert_eq!((part.kind, part.vertices.len()), (Kind::Glow, glowing));
        assert!(
            part.vertices
                .iter()
                .all(|v| v.colour == [255, 179, 91, 255])
        );
    }

    /// A contact shadow's grid holds its tile's texels at their centres, rows along +z.
    #[test]
    fn a_contact_grid_is_its_tile() {
        let t = CONTACT_TILE;
        let mut alpha = vec![0u8; t * t];
        alpha[t + 2] = 200;
        let shape = ContactShape {
            min_x: -1.0,
            max_x: 1.0,
            min_z: -0.5,
            max_z: 0.5,
            alpha,
        };
        let mut scene = Scene::default();
        let g = contact_grid(&mut scene, &shape);
        let part = &scene.templates[g][0];
        assert_eq!(part.kind, Kind::Contact);
        assert_eq!(part.vertices.len(), t * t);
        assert_eq!(part.indices.len(), (t - 1) * (t - 1) * 6);
        let v = &part.vertices[t + 2];
        assert_eq!(v.colour[3], 200);
        let at = |i: f32| (i + 0.5) / t as f32 - 0.5;
        assert_eq!(v.position, [at(2.0), 0.0, at(1.0)]);
    }

    /// Through the renderer: a thing, its contact shadow (blended, never in the sun map), a copy moved, one added and
    /// one removed; each frame draws without a device error and nothing is made in play.
    #[test]
    fn copies_move_come_and_go() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let shape = ContactShape {
            min_x: -0.5,
            max_x: 0.5,
            min_z: -0.5,
            max_z: 0.5,
            alpha: vec![255; CONTACT_TILE * CONTACT_TILE],
        };
        let grid = contact_grid(&mut scene, &shape);
        let at = |x: f32| {
            let mut m = [0.0f32; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, 0.5);
            m
        };
        scene.place(0, &at(0.0).map(f64::from), DRAWN);
        scene.place(grid, &at(0.0).map(f64::from), DRAWN);
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let gpu = &renderer.gpu;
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
            minute: 600.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: client_base::render_types::WallMode::Cutaway,
            page: false,
        };
        let mut frame = |lot: &mut Lot, now: f64| {
            renderer.gate.scene_changed();
            // (The sun map is drawn when the budgeter has it.)
            lot.plan(&mut renderer.budget, &light);
            renderer.frame(now, 0.0, |f| lot.draw(f, &camera, &light, (320, 180)));
        };
        frame(&mut lot, 16.0);
        // Main: the ball and the shadow, and the sky; the sun map: the ball alone.
        assert_eq!(lot.draws, (3, 1));
        lot.set_placement(0, &at(1.0));
        assert!(
            !lot.same(&camera, &light, (320, 180)),
            "a moved copy draws again"
        );
        let added = lot.add_placement(0, &at(-2.0), DRAWN);
        frame(&mut lot, 216.0);
        assert_eq!(lot.draws, (3, 1), "one batch a mesh, however many copies");
        lot.remove_placement(added);
        lot.remove_placement(1);
        frame(&mut lot, 416.0);
        assert_eq!(lot.draws, (2, 1));
        assert_eq!(crate::pipelines::made_in_play(), 0);
    }

    /// A copy veiled (a storey above the one in view) is out of sight whatever hides or shows it meanwhile (a glow
    /// lit, the hand letting go), and is as it was last told once the veil lifts.
    #[test]
    fn a_veiled_copy_stays_out_of_sight_until_the_veil_lifts() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let at = |x: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, 0.5);
            m
        };
        scene.place(0, &at(0.0), DRAWN);
        scene.place(0, &at(3.0), DRAWN);
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).expect("made");
        let ids = lot.placed(1).to_vec();
        let hidden = |lot: &Lot| lot.core.instances.get(ids[0]).flags & flags::HIDDEN != 0;
        assert!(!hidden(&lot));
        lot.set_veiled(1, true);
        assert!(hidden(&lot));
        lot.set_hidden(&ids, false);
        assert!(hidden(&lot), "shown under the veil: still out of sight");
        lot.set_veiled(1, false);
        assert!(!hidden(&lot));
        lot.set_veiled(1, true);
        lot.set_hidden(&ids, true);
        lot.set_veiled(1, false);
        assert!(hidden(&lot), "hidden under the veil: hidden once it lifts");
        // (The other copy was never touched.)
        assert_eq!(
            lot.core.instances.get(lot.placed(0)[0]).flags & flags::HIDDEN,
            0
        );
    }

    fn fridge_and_lamp_scene() -> (
        Scene,
        Contents,
        client_base::content_index::Content,
        PlotView,
    ) {
        use client_base::protocol_build::ObjectPlacement;
        use client_base::storeys::StoreyLayout;

        let content = Content::new(client_base::testing::merged_content()).unwrap();
        let read = |rel: &str| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../web/public/assets/models")
                .join(rel);
            crate::assets::model::read(&std::fs::read(path).expect("model file")).expect("read")
        };
        let fridge_file = read("kitchen/fridge.glb");
        let lamp_file = read("lighting/floorLampSimple.glb");
        assert!(
            !fridge_file.parts.is_empty(),
            "fridge has moving door parts"
        );

        let glow = serde_json::json!({ "finish": "material.finish.gloss", "glow": "#FFD9A0" });
        let fridge_entry: ModelEntryX = serde_json::from_value(serde_json::json!({
            "type": "model",
            "url": "kitchen/fridge.glb"
        }))
        .unwrap();
        let lamp_entry: ModelEntryX = serde_json::from_value(serde_json::json!({
            "type": "model",
            "url": "lighting/floorLampSimple.glb",
            "materials": { "bulb": glow, "shade": glow }
        }))
        .unwrap();
        let fridge_model = content
            .object("fridge")
            .map_or_else(|| "model.fridge".to_string(), |d| d.model.clone());
        let lamp_model = content
            .object("floorLamp")
            .map_or_else(|| "model.floorLamp".to_string(), |d| d.model.clone());

        let mut entries = HashMap::new();
        entries.insert(fridge_model.clone(), Rc::new(fridge_entry));
        entries.insert(lamp_model.clone(), Rc::new(lamp_entry));
        let mut files = HashMap::new();
        files.insert(fridge_model, fridge_file);
        files.insert(lamp_model, lamp_file);

        let objs = vec![
            Rc::new(ObjectPlacement {
                id: 7.0,
                def: "fridge".into(),
                x: 2.0,
                z: 2.0,
                w: 1.0,
                d: 1.0,
                rot: 0.0,
                turn: None,
                offset: None,
                lift: None,
                size: None,
                tall: None,
                quality: 0.0,
                sell_value: None,
                wear: None,
                open: None,
                growth: None,
                running: None,
                colors: None,
                repair_cost: None,
            }),
            Rc::new(ObjectPlacement {
                id: 8.0,
                def: "floorLamp".into(),
                x: 4.0,
                z: 2.0,
                w: 1.0,
                d: 1.0,
                rot: 0.0,
                turn: None,
                offset: None,
                lift: None,
                size: None,
                tall: None,
                quality: 0.0,
                sell_value: None,
                wear: None,
                open: None,
                growth: None,
                running: None,
                colors: None,
                repair_cost: None,
            }),
        ];
        let rooms = vec![1u16; 10 * 10];
        let world = LotWorld {
            width: 10.0,
            depth: 10.0,
            storey_depth: None,
            rooms: &rooms,
            walls: &[],
            objects: &objs,
        };
        let view = PlotView {
            layout: StoreyLayout {
                depth: 10.0,
                storey_depth: None,
                storeys: Some(1.0),
                basement: None,
            },
            plot: [0.0, 0.0, 10.0, 10.0],
            storey: 0.0,
            closed: Rc::new(Vec::new()),
        };
        let mut scene = Scene::default();
        let contents = Contents::build(
            &mut scene,
            &world,
            &[],
            &content,
            &|k| entries.get(k).cloned(),
            &files,
            &|_| None,
            &view,
            &[],
        );
        (scene, contents, content, view)
    }

    #[test]
    fn a_multipart_object_exposes_all_part_templates_and_placements() {
        let (scene, contents, ..) = fridge_and_lamp_scene();
        let fridge = contents
            .objects
            .placed
            .iter()
            .find(|p| p.id == 7.0)
            .expect("fridge placed");
        let placement = contents
            .placement_of(fridge.pop.matrices, fridge.pop.index)
            .expect("fridge body placement");
        let templates = contents.templates_of(placement);
        assert!(
            templates.len() > 1,
            "ghost must include body and moving parts: {templates:?}"
        );
        for &t in templates {
            assert!(!scene.templates[t].is_empty());
        }
        let body = contents.body_placements(7.0);
        assert_eq!(body.len(), templates.len());
        assert_eq!(
            contents.of_thing[&7].len(),
            body.len() + 1,
            "of_thing includes body, moving parts, and contact shadow"
        );
        assert_eq!(contents.glows.len(), 1);
        assert_eq!(contents.objects.glows[0].ids, vec![8.0]);
    }

    #[test]
    fn hiding_a_held_object_hides_moving_parts_shadows_glows_and_keeps_ridden() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let (scene, mut contents, ..) = fridge_and_lamp_scene();
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).expect("made");

        let all_hidden = |lot: &Lot, placements: &[usize]| {
            placements
                .iter()
                .flat_map(|&p| lot.placed(p))
                .all(|&id| lot.core.instances.get(id).flags & flags::HIDDEN != 0)
        };
        let any_hidden = |lot: &Lot, placements: &[usize]| {
            placements
                .iter()
                .flat_map(|&p| lot.placed(p))
                .any(|&id| lot.core.instances.get(id).flags & flags::HIDDEN != 0)
        };

        let fridge_all = contents.of_thing[&7].clone();
        assert!(!any_hidden(&lot, &fridge_all));
        contents.hide_held(&mut lot, Some(7.0));
        assert!(
            all_hidden(&lot, &fridge_all),
            "holding the fridge hides body, doors, and contact shadow"
        );

        // Moving to hold the lamp unhides the fridge and hides the lamp + its lit glow.
        struct LitRoom;
        impl client_scene::objects::GlowLight for LitRoom {
            fn level(&self) -> f64 {
                1.0
            }
            fn dark(&self) -> f64 {
                1.0
            }
            fn lamp_on(&self, _: f64) -> f64 {
                1.0
            }
            fn room_on(&self, _: u16) -> f64 {
                1.0
            }
            fn dimmed(&self, _: u16) -> bool {
                false
            }
        }
        contents.objects.apply_glow(&LitRoom);
        contents.apply(&mut lot);
        let lamp_glows = contents.glows[0].clone();
        assert!(!any_hidden(&lot, &lamp_glows));

        contents.hide_held(&mut lot, Some(8.0));
        assert!(!any_hidden(&lot, &fridge_all), "old held thing restored");
        assert!(all_hidden(&lot, &contents.of_thing[&8]));
        assert!(all_hidden(&lot, &lamp_glows), "held lamp's glow is hidden");

        // Re-applying glow while held must not unhide it; releasing restores it.
        contents.objects.apply_glow(&LitRoom);
        contents.apply(&mut lot);
        assert!(all_hidden(&lot, &lamp_glows));

        // If a held thing is also ridden, releasing hold keeps it hidden.
        let mut ridden = HashSet::new();
        ridden.insert(7);
        contents.hide_ridden(&mut lot, &ridden);
        contents.hide_held(&mut lot, Some(7.0));
        contents.hide_held(&mut lot, None);
        assert!(!any_hidden(&lot, &lamp_glows), "released lamp glows again");
        assert!(
            all_hidden(&lot, &fridge_all),
            "ridden thing stays hidden after hold releases"
        );
    }
}
