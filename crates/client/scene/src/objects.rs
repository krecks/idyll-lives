//! The viewed lot's placed things as logic, engine-free (which objects show, their templates' keys, their matrices, picking boxes, wall cutaway bits, things on tops, the
//! moving parts' buffers, glows of shades, screens and fires, contact shadows' copies, chairs pulled up, things hidden
//! with their wall or ridden off, props at rest), the moving parts' poses (`write_moving`), and what is in front of a
//! seat pulled up to a table.
//!
//! A "draw" of `object_motion` is a matrix buffer of `ObjectBuffers` (one a template's body, one a moving
//! part, one the contact shadows): whoever draws each template mesh from its buffer, and sends up the
//! buffers `ObjectBuffers::take_uploads` names. Templates are the renderer's: the build is in two steps, `plan` (which
//! templates the shown things need) and `LotObjects::build` (given each template's `TemplateInfo`).

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::rc::Rc;

use client_base::content_index::Content;
use client_base::content_types_a::Layer;
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::{Axis, ObjectPlacement, PartColors, WallEdge, colors_key};
use client_base::render_types::{ObjectResize, resize_key};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{object_centre, storey_shown};
use client_worldgen::surfaces::{Placed, Shape, Shapes, faced_table};

use crate::contact_shadow::{ContactAtlas, ContactShape, contact_atlas};
use crate::geometry::LOOK as CUT;
use crate::math::{compose, multiply, quat_yaw_pitch_roll, transform_point};
use crate::model_entry::{ModelEntryX, Motions, motions_of, paint_colors, placement_variation};
use crate::object_motion::{
    MotionHooks, MotionParts, MotionTarget, MovingObject, MovingPart, MovingTarget, ObjectMotion,
    SlotPlaces, rest_poses,
};

/// The contact shadows' lift off the floor (m).
pub const CONTACT_LIFT: f64 = 0.018;

/// A light fitting's glass is lit this many times as bright as other glows.
pub const LAMP_GLASS: f64 = 1.5;

/// The lot as the renderer has it now: the storey in view, where each storey's rows are, and what's in view.
pub trait LotView {
    /// The storey in view (-1: the basement).
    fn storey(&self) -> f64;
    /// The storey a lot row is on.
    fn storey_of(&self, z: f64) -> f64;
    /// The first lot row of storey `k`.
    fn row_of(&self, k: f64) -> f64;
    /// Whether a ground point (tiles) is in the lot being viewed, `margin` round it.
    fn in_view(&self, x: f64, z: f64, margin: f64) -> bool;
    /// Whether a ground point (tiles) on storey `k` is in a flat that may not be shown open.
    fn closed(&self, x: f64, z: f64, k: f64) -> bool;
    /// The things of every storey, the basement's too (a lot built once for whichever storey comes into view).
    fn every_storey(&self) -> bool {
        false
    }
}

/// What of the world the lot's things read (the game's `World` has it).
pub struct LotWorld<'a> {
    pub width: f64,
    pub depth: f64,
    pub storey_depth: Option<f64>,
    pub rooms: &'a [u16],
    pub walls: &'a [WallEdge],
    pub objects: &'a [Rc<ObjectPlacement>],
}

/// An object's model key: its kind's, else `model.<def>`.
pub fn object_model(content: &Content, o: &ObjectPlacement) -> String {
    content
        .object(&o.def)
        .map_or_else(|| format!("model.{}", o.def), |d| d.model.clone())
}

/// How the player resized an object (None: as its kind comes).
pub fn object_resize(content: &Content, o: &ObjectPlacement) -> Option<ObjectResize> {
    let def = content.object(&o.def);
    let from = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
    let tiles = if o.rot % 2.0 == 0.0 {
        [o.w, o.d]
    } else {
        [o.d, o.w]
    };
    let size = o.size.map_or(tiles, |s| [s[0] / 100.0, s[1] / 100.0]);
    let resize = ObjectResize {
        from: [from.0, from.1],
        size,
        tall: o.tall.unwrap_or(0.0),
        ceiling: Some(def.and_then(|d| d.layer) == Some(Layer::Ceiling)),
    };
    (!resize_key(Some(&resize)).is_empty()).then_some(resize)
}

/// One template the shown things need (`buildObjects`' groups): its cache key, the model, how it is resized and
/// painted, and the things drawn from it (indices into the world's objects).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// The template cache's key (`objectTemplate`): `object:<model><resize><colours>`.
    pub key: String,
    pub model: String,
    pub resize: Option<ObjectResize>,
    pub colors: Option<PartColors>,
    /// Painted in a player's colours: its template is let go of once no world draws it.
    pub painted: bool,
    pub objects: Vec<usize>,
}

/// The things of `world` shown with the lot in view: on the storeys up to the one in view (and stairs down into a
/// basement's stairwell), in view, not in a closed flat; grouped one template a model, size and paint, in the order
/// first seen.
pub fn plan(
    world: &LotWorld,
    content: &Content,
    entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
    view: &dyn LotView,
) -> Vec<Group> {
    let storey = view.storey();
    let mut groups: Vec<Group> = Vec::new();
    let mut by: HashMap<String, usize> = HashMap::new();
    for (i, o) in world.objects.iter().enumerate() {
        let k = view.storey_of(o.z);
        let (x, z) = (o.x + o.w / 2.0, o.z - view.row_of(k) + o.d / 2.0);
        let down = storey >= 0.0
            && k == -1.0
            && content
                .object(&o.def)
                .and_then(|d| d.stairs)
                .unwrap_or(false);
        if !((view.every_storey() || storey_shown(k, storey) || down)
            && view.in_view(x, z, 0.0)
            && !view.closed(x, z, k))
        {
            continue;
        }
        let model = object_model(content, o);
        let resize = object_resize(content, o);
        let colors = paint_colors(entry(&model).as_ref().map(|e| &e.entry), o.colors.as_ref());
        let (rk, ck) = (resize_key(resize.as_ref()), colors_key(colors.as_ref()));
        let group = format!("{}|{model}{rk}{ck}", o.def);
        let n = *by.entry(group).or_insert_with(|| {
            groups.push(Group {
                key: format!("object:{model}{rk}{ck}"),
                model: model.clone(),
                painted: colors.is_some() && !ck.is_empty(),
                resize,
                colors,
                objects: Vec::new(),
            });
            groups.len() - 1
        });
        groups[n].objects.push(i);
    }
    groups
}

/// A template's outline on the floor in model space (m, before turning).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub min_x: f64,
    pub max_x: f64,
    pub min_z: f64,
    pub max_z: f64,
}

/// What glows of a template: on a moving part (-1: the still body), lit by use (a screen) or by its room or lamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemplateGlow {
    pub part: i32,
    pub screen: bool,
}

/// What the lot's logic reads of a built template (`ModelTemplate`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateInfo {
    pub height: f64,
    /// Bottom of its box (above 0 for things on a wall or the ceiling).
    pub bottom: Option<f64>,
    pub outline: Option<Outline>,
    /// Its moving parts (per mesh, the part; and the clips).
    pub motion: Option<Rc<MotionParts>>,
    pub contact: Option<Rc<ContactShape>>,
    pub glows: Vec<TemplateGlow>,
    /// Its mirror surfaces' parts (-1: the still body).
    pub mirrors: Vec<i32>,
}

/// An object's placement matrix (`buildObjects`): sized and turned by its kind's variation, turned by its `rot` and
/// `turn`, at its centre (moved by its offset) on its storey's floor (`storey * WALL_HEIGHT`, plus `lift` for things on
/// a top), in its storey's rows (`row`: the storey's first row). Returns it and its floor height `y0`.
pub fn object_matrix(o: &ObjectPlacement, vary: f64, storey: f64, row: f64) -> ([f32; 16], f64) {
    let v = placement_variation(vary, o.x, o.z);
    let y0 = storey * WALL_HEIGHT + o.lift.unwrap_or(0.0);
    let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
    let q = quat_yaw_pitch_roll(
        (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn,
        0.0,
        0.0,
    );
    let mut m = [0.0; 16];
    compose(v.size, v.size, v.size, &q, cx, y0, cz - row, &mut m);
    (m.map(|v| v as f32), y0)
}

/// Where a click on `o` lands, in its storey's row space (`pickBox`): its own tiles, or what's drawn of it. Something
/// small on a top by its own disc; something held open (a wall bed folded down) by its whole tiles. `[x, z, w, d]`.
pub fn pick_box(
    content: &Content,
    o: &ObjectPlacement,
    vary: f64,
    outline: Option<&Outline>,
    motions: Option<&Motions>,
    view: &dyn LotView,
) -> [f64; 4] {
    let def = content.object(&o.def);
    let surface = def.and_then(|d| d.layer) == Some(Layer::Surface);
    let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
    let row = view.row_of(view.storey_of(o.z));
    let z = o.z - row;
    let (ox, oz) = (cx - o.x - o.w / 2.0, cz - o.z - o.d / 2.0);
    let v = placement_variation(vary, o.x, o.z);
    let radius = content.radius(def);
    let mut b = if surface {
        [
            cx - radius * 1.2,
            cz - row - radius * 1.2,
            radius * 2.4,
            radius * 2.4,
        ]
    } else {
        [o.x + ox, z + oz, o.w, o.d]
    };
    let held_open = o.open == Some(true) && motions.is_some_and(|m| m.open.is_some());
    if let (false, Some(shape), false) = (surface, outline, held_open) {
        let yaw = (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn;
        let (c, s) = (libm::cos(yaw), libm::sin(yaw));
        let (mut x0, mut x1, mut z0, mut z1) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for mx in [shape.min_x, shape.max_x] {
            for mz in [shape.min_z, shape.max_z] {
                let (x, z) = (
                    cx + (mx * c + mz * s) * v.size,
                    cz - row + (-mx * s + mz * c) * v.size,
                );
                (x0, x1, z0, z1) = (x0.min(x), x1.max(x), z0.min(z), z1.max(z));
            }
        }
        let (x0, x1) = ((o.x + ox).max(x0 - 0.03), (o.x + ox + o.w).min(x1 + 0.03));
        let (z0, z1) = ((z + oz).max(z0 - 0.03), (z + oz + o.d).min(z1 + 0.03));
        if x1 > x0 && z1 > z0 {
            b = [x0, z0, x1 - x0, z1 - z0];
        }
    }
    b
}

/// The cutaway look bits that drop the wall a thing on a wall hangs on (`wallCutBits`, as the house's edge mask):
/// looking towards a room on either side of it (along any tile it hangs across), and the way it faces.
pub fn wall_cut_bits(world: &LotWorld, o: &ObjectPlacement, view: &dyn LotView) -> u32 {
    let w = world.width;
    let k = view.storey_of(o.z);
    // A room on the thing's own storey (lot rows run on into the next storey's).
    let room = |x: f64, z: f64| {
        x >= 0.0
            && z >= 0.0
            && x < w
            && z < world.depth
            && view.storey_of(z) == k
            && world
                .rooms
                .get((z * w + x) as usize)
                .is_some_and(|&r| r > 0)
    };
    let r = (o.rot % 4.0) as i64;
    let mut bits = [CUT::PosZ, CUT::PosX, CUT::NegZ, CUT::NegX][r.rem_euclid(4) as usize];
    let pick = |on: bool, bit: u32| if on { bit } else { 0 };
    if r % 2 == 0 {
        // Its back on the wall along grid line `z`, between rows z - 1 and z.
        let z = if r == 0 { o.z } else { o.z + o.d };
        let mut x = o.x;
        while x < o.x + o.w {
            bits |= pick(room(x, z), CUT::PosZ) | pick(room(x, z - 1.0), CUT::NegZ);
            x += 1.0;
        }
    } else {
        let x = if r == 1 { o.x } else { o.x + o.w };
        let mut z = o.z;
        while z < o.z + o.d {
            bits |= pick(room(x, z), CUT::PosX) | pick(room(x - 1.0, z), CUT::NegX);
            z += 1.0;
        }
    }
    bits
}

/// An object's instance: the buffer its draws take their matrix from and its index there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PopTarget {
    pub matrices: usize,
    pub index: usize,
}

/// A placed object as drawn (picking, build mode's hand, the chairs pulled in).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedObject {
    pub id: f64,
    /// Its storey.
    pub storey: f64,
    /// Its storey's floor (plus `lift`).
    pub y0: f64,
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
    pub height: f64,
    /// Bottom of the model above `y0` (things on a wall or the ceiling hang higher).
    pub bottom: f64,
    /// Things on a wall: the cutaway look bits that drop their wall.
    pub wall_cut: Option<u32>,
    pub pop: PopTarget,
    /// Its contact shadow's instance.
    pub shadow: Option<PopTarget>,
    /// Things on a top: the object whose top it is.
    pub host: Option<f64>,
    /// Its group (`LotObjects::groups`) and what it was placed from, to place its picking box again (`patch`).
    pub group: usize,
    pub vary: f64,
}

/// The matrix buffers the lot's things draw from, and the ones to send up (`take_uploads`: buffer, bounds again).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectBuffers {
    pub matrices: Vec<Vec<f32>>,
    uploads: Vec<(usize, bool)>,
}

impl ObjectBuffers {
    pub fn add(&mut self, matrices: Vec<f32>) -> usize {
        self.matrices.push(matrices);
        self.matrices.len() - 1
    }

    pub fn row(&self, buffer: usize, index: usize) -> [f32; 16] {
        let mut m = [0.0; 16];
        m.copy_from_slice(&self.matrices[buffer][index * 16..index * 16 + 16]);
        m
    }

    pub fn set_row(&mut self, buffer: usize, index: usize, m: &[f32]) {
        self.matrices[buffer][index * 16..index * 16 + 16].copy_from_slice(&m[..16]);
    }

    /// Asks for `buffer` to go up (bounds again with `bounds`; once a frame however often asked).
    pub fn upload(&mut self, buffer: usize, bounds: bool) {
        match self.uploads.iter_mut().find(|u| u.0 == buffer) {
            Some(u) => u.1 |= bounds,
            None => self.uploads.push((buffer, bounds)),
        }
    }

    /// The buffers to send up since the last call.
    pub fn take_uploads(&mut self) -> Vec<(usize, bool)> {
        std::mem::take(&mut self.uploads)
    }

    fn clear(&mut self) {
        self.matrices.clear();
        self.uploads.clear();
    }
}

impl MotionHooks for ObjectBuffers {
    fn placement(&self, target: &MotionTarget) -> [f32; 16] {
        self.row(target.matrices, target.index)
    }

    /// Each part's pose, then the instance's placement (posed in the part's own
    /// frame, then placed), into the part's buffer.
    fn write_moving(&mut self, target: &MotionTarget, mut written: Option<&mut Vec<usize>>) {
        let Some(moving) = &target.moving else { return };
        let base = self.row(target.matrices, target.index).map(|v| v as f64);
        for (k, part) in moving.parts.iter().enumerate() {
            let pose: Vec<f64> = moving.poses[k * 16..k * 16 + 16]
                .iter()
                .map(|&v| v as f64)
                .collect();
            let mut posed = [0.0; 16];
            multiply(&pose, &base, &mut posed);
            self.set_row(part.matrices, target.index, &posed.map(|v| v as f32));
            for &draw in &part.meshes {
                match written.as_deref_mut() {
                    Some(w) => {
                        if !w.contains(&draw) {
                            w.push(draw);
                        }
                    }
                    None => self.upload(draw, true),
                }
            }
        }
    }

    fn upload(&mut self, draw: usize, bounds: bool) {
        ObjectBuffers::upload(self, draw, bounds);
    }
}

/// One template's draws for the world built: how many copies, the buffer of the still body, and each moving part's.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupDraws {
    pub count: usize,
    pub body: usize,
    pub parts: Vec<usize>,
    /// Per template glow, its index in `LotObjects::glows`.
    pub glows: Vec<usize>,
}

impl GroupDraws {
    /// The buffer template mesh `mesh` draws from (by its part in `motion`).
    pub fn buffer_of(&self, motion: Option<&MotionParts>, mesh: usize) -> usize {
        match motion.and_then(|m| m.parts.get(mesh)).copied() {
            Some(p) if p >= 0 && (p as usize) < self.parts.len() => self.parts[p as usize],
            _ => self.body,
        }
    }
}

/// What glows of one template: its colours a copy (rgb the brightness, a the gain), each copy's room, lamp and object.
#[derive(Clone, Debug, PartialEq)]
pub struct Glow {
    /// The buffer its copies take their matrices from (the body's or its part's).
    pub matrices: usize,
    pub colors: Vec<f32>,
    pub rooms: Vec<u16>,
    /// Per copy the lamp it glows with (its object), or -1: its room's lights.
    pub lamps: Vec<f64>,
    pub ids: Vec<f64>,
    pub screen: bool,
    /// A light fitting's glass: lit `LAMP_GLASS` times as bright.
    pub glass: bool,
    /// A fire's flames: each copy's base brightness, flickered about.
    pub base: Option<Vec<f32>>,
    /// Drawn (something of it is lit).
    pub enabled: bool,
    /// Its colours changed: to send up.
    pub dirty: bool,
}

/// How lamps and rooms are lit now.
pub trait GlowLight {
    /// How far the shades glow (0 by day .. 1 at night).
    fn level(&self) -> f64;
    /// A light fitting's glass where no daylight comes, as bright to the eye as at night: the night's exposure over the
    /// exposure now (1 at night, more by day; linear).
    fn dark(&self) -> f64;
    /// A lamp's level as it fades on or off (1: on).
    fn lamp_on(&self, id: f64) -> f64;
    /// A room's lights as they go out (1: on).
    fn room_on(&self, room: u16) -> f64;
    /// A room no daylight comes into (without windows, or in the basement).
    fn dimmed(&self, room: u16) -> bool;
}

/// A fire's flicker at `seconds`, about 0.86..1: a slow breath, a middle flutter and a fast crackle, each fire's own.
pub fn fire_flicker(id: f64, seconds: f64) -> f64 {
    let breath = 0.5 * libm::sin(seconds * 2.1 + id * 1.7);
    let flutter = 0.3 * libm::sin(seconds * 7.7 + id * 2.9);
    let crackle = 0.2 * libm::sin(seconds * 17.3 + id * 4.1);
    0.93 + 0.07 * (breath + flutter + crackle)
}

/// A screen's brightness while it runs (`writeScreenGlow`), at the lamps' `level`, `seconds` into the flicker clock.
pub fn screen_glow(id: f64, seconds: f64, level: f64, reduced_motion: bool) -> f32 {
    let flicker = if reduced_motion {
        1.0
    } else {
        0.9 + 0.1
            * (0.5 + 0.5 * libm::sin(seconds * 17.3 + id * 1.7))
            * (0.6 + 0.4 * libm::sin(seconds * 41.1 + id * 2.3))
    };
    ((0.55 + 0.45 * level) * flicker) as f32
}

/// Glow copy `i` at brightness `f` times `gain`; whether that changed it (compared as stored: float32).
pub fn set_glow(g: &mut Glow, i: usize, f: f64, gain: f64) -> bool {
    let (f, gain) = (f as f32, gain as f32);
    if g.colors[i * 4] == f && g.colors[i * 4 + 3] == gain {
        return false;
    }
    g.colors[i * 4..i * 4 + 3].fill(f);
    g.colors[i * 4 + 3] = gain;
    true
}

/// The shades' glow level at the lighting's lamps' level (`applyLighting`).
pub fn glow_level(lamps: f64) -> f64 {
    ((lamps - 0.35) / 0.5).max(0.0).min(1.0)
}

/// `matrix` scaled to nothing where it stands (an all-zero matrix would put w = 0).
pub fn hidden(matrix: &[f32; 16]) -> [f32; 16] {
    let mut m = *matrix;
    m[..12].fill(0.0);
    m
}

/// A seat's matrix pulled `by` metres along its facing (`rot` quarter turns: the model's z).
pub fn pull_matrix(matrix: &[f32; 16], rot: f64, by: f64) -> [f32; 16] {
    let yaw = rot * PI / 2.0;
    let mut m = *matrix;
    m[12] = (m[12] as f64 + libm::sin(yaw) * by) as f32;
    m[14] = (m[14] as f64 + libm::cos(yaw) * by) as f32;
    m
}

/// A contact shadow copy's matrix: the shape's rectangle of the model's floor (a unit quad), placed as the object is.
pub fn contact_matrix(shape: &ContactShape, at: &[f32; 16]) -> [f32; 16] {
    let mut local = [0.0; 16];
    compose(
        shape.max_x - shape.min_x,
        1.0,
        shape.max_z - shape.min_z,
        &[0.0, 0.0, 0.0, 1.0],
        (shape.min_x + shape.max_x) / 2.0,
        CONTACT_LIFT,
        (shape.min_z + shape.max_z) / 2.0,
        &mut local,
    );
    let mut out = [0.0; 16];
    multiply(&local, &at.map(|v| v as f64), &mut out);
    out.map(|v| v as f32)
}

/// A prop drawn at rest on an object (`REST_PROPS`: a phone box's receiver on its hook): at `at`, turned by `turn`
/// (degrees: pitch, yaw, roll as written), in the object's own frame placed at `at_object`.
pub fn rest_prop_matrix(at: [f64; 3], turn: [f64; 3], at_object: &[f32; 16]) -> [f32; 16] {
    let d = PI / 180.0;
    let q = quat_yaw_pitch_roll(turn[1] * d, turn[0] * d, turn[2] * d);
    let mut local = [0.0; 16];
    compose(1.0, 1.0, 1.0, &q, at[0], at[1], at[2], &mut local);
    let mut out = [0.0; 16];
    multiply(&local, &at_object.map(|v| v as f64), &mut out);
    out.map(|v| v as f32)
}

/// The props at rest of one kind: each object's matrix there (zero-scaled while in a hand), and which are taken.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RestProps {
    pub matrices: Vec<f32>,
    pub rest: Vec<f32>,
    pub ids: Vec<f64>,
    pub taken: Vec<bool>,
}

impl RestProps {
    /// The props at rest on `objects` (each its instance's matrix and its prop's `at`, `turn`).
    pub fn new(objects: &[(f64, [f32; 16])], at: [f64; 3], turn: [f64; 3]) -> RestProps {
        let matrices: Vec<f32> = objects
            .iter()
            .flat_map(|(_, m)| rest_prop_matrix(at, turn, m))
            .collect();
        RestProps {
            rest: matrices.clone(),
            matrices,
            ids: objects.iter().map(|o| o.0).collect(),
            taken: vec![false; objects.len()],
        }
    }

    /// Hides those on the objects in `taken` (in a resident's hand), shows the rest again; whether any changed.
    pub fn take(&mut self, taken: &HashSet<i64>) -> bool {
        let mut changed = false;
        for i in 0..self.ids.len() {
            let now = taken.contains(&(self.ids[i] as i64));
            if now == self.taken[i] {
                continue;
            }
            self.taken[i] = now;
            changed = true;
            let range = i * 16..i * 16 + 16;
            if now {
                self.matrices[range].fill(0.0);
            } else {
                self.matrices[range.clone()].copy_from_slice(&self.rest[range]);
            }
        }
        changed
    }
}

/// The contact shadows of the shown things: one buffer of copies (a unit quad each), each copy's tile of the atlas,
/// and the atlas when it changed (`buildContactShadows`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContactShadows {
    pub buffer: usize,
    pub count: usize,
    pub tiles: Vec<[f32; 4]>,
    /// The atlas, when the shapes differ from the last build's (to make and send up); None: keep the last.
    pub atlas: Option<ContactAtlas>,
}

/// What `LotObjects::update` did: anything drawn changed, and moving parts that cast moved (the sun's shadows again).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Updated {
    pub changed: bool,
    pub parts_moved: bool,
}

/// What a frame changed of the shadows (`LotHooks.shadowsMoved`): none, at the shadow rate, or now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShadowsMoved {
    #[default]
    No,
    Soon,
    Now,
}

/// Instances moved off where they stand (pulled in, hidden), each with the matrix to put back.
type Saved = Vec<(PopTarget, [f32; 16])>;

/// The lot's placed things, built and moved (`LotContents`' objects, without the engine).
pub struct LotObjects {
    pub motion: ObjectMotion<ObjectBuffers>,
    pub groups: Vec<Group>,
    pub templates: Vec<Rc<TemplateInfo>>,
    pub draws: Vec<GroupDraws>,
    pub placed: Vec<PlacedObject>,
    pub glows: Vec<Glow>,
    /// Mirror glass on the things drawn: per template mirror surface, the buffer and index of the matrix it moves with.
    pub mirrors: Vec<(usize, usize, usize, usize)>,
    pub shadows: Option<ContactShadows>,
    /// The tables the seats face, by seat id, for the residents pulling their chairs up.
    pub tables: HashMap<i64, TableRoom>,
    /// Whether a moving part casts the sun's shadow (then its moves draw the shadows again). Low's merged casters:
    /// the renderer's (`movingPartsCast` is false there).
    pub moving_parts_cast: bool,
    last_shapes: Vec<Rc<ContactShape>>,
    last_rects: Vec<[f32; 4]>,
    seat_turns: HashMap<i64, f64>,
    pulled_in: HashMap<i64, (f64, Saved)>,
    wall_hidden: HashMap<i64, [f32; 16]>,
    ridden_hidden: HashMap<i64, Saved>,
    ridden_ids: HashSet<i64>,
    lamps_off: HashSet<i64>,
    screen_on: HashSet<i64>,
    level: f64,
    flicker_time: f64,
    flicker_at: f64,
    pub reduced_motion: bool,
}

impl Default for LotObjects {
    fn default() -> Self {
        LotObjects::new()
    }
}

impl LotObjects {
    /// The things numbered again (`ObjectMotion::renumber`): their placements, glows, tables and what is held of them.
    pub fn renumber(&mut self, to: &HashMap<i64, f64>) {
        let re = |id: i64| to.get(&id).map_or(id, |&n| n as i64);
        let ref_f = |id: &mut f64| *id = re(*id as i64) as f64;
        fn rekey<V>(m: &mut HashMap<i64, V>, re: impl Fn(i64) -> i64) {
            *m = std::mem::take(m)
                .into_iter()
                .map(|(k, v)| (re(k), v))
                .collect();
        }
        self.motion.renumber(to);
        self.placed.iter_mut().for_each(|p| ref_f(&mut p.id));
        for g in &mut self.glows {
            // (-1: its room's lights, no lamp.)
            g.lamps.iter_mut().filter(|l| **l >= 0.0).for_each(ref_f);
            g.ids.iter_mut().for_each(ref_f);
        }
        self.tables.values_mut().for_each(|t| ref_f(&mut t.host));
        rekey(&mut self.tables, re);
        rekey(&mut self.seat_turns, re);
        rekey(&mut self.pulled_in, re);
        rekey(&mut self.wall_hidden, re);
        rekey(&mut self.ridden_hidden, re);
        for set in [
            &mut self.ridden_ids,
            &mut self.lamps_off,
            &mut self.screen_on,
        ] {
            *set = set.iter().map(|&id| re(id)).collect();
        }
    }

    pub fn new() -> LotObjects {
        LotObjects {
            motion: ObjectMotion::new(ObjectBuffers::default()),
            groups: Vec::new(),
            templates: Vec::new(),
            draws: Vec::new(),
            placed: Vec::new(),
            glows: Vec::new(),
            mirrors: Vec::new(),
            shadows: None,
            tables: HashMap::new(),
            moving_parts_cast: false,
            last_shapes: Vec::new(),
            last_rects: Vec::new(),
            seat_turns: HashMap::new(),
            pulled_in: HashMap::new(),
            wall_hidden: HashMap::new(),
            ridden_hidden: HashMap::new(),
            ridden_ids: HashSet::new(),
            lamps_off: HashSet::new(),
            screen_on: HashSet::new(),
            level: 0.0,
            flicker_time: 0.0,
            flicker_at: 0.0,
            reduced_motion: false,
        }
    }

    pub fn buffers(&mut self) -> &mut ObjectBuffers {
        &mut self.motion.hooks
    }

    /// Builds the things of `groups` (from `plan`) with their templates (`templates[n]` for `groups[n]`): their
    /// matrices, picking boxes, moving parts, glows, mirrors, contact shadows, the tables the seats face (`drawn`
    /// geometry, `table_rooms`), and the motion of a newly built world. `parts_cast`: whether moving parts cast the sun's
    /// shadow on this preset. The ridden things stay hidden in the new copies.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        world: &LotWorld,
        content: &Content,
        entry: &dyn Fn(&str) -> Option<Rc<ModelEntryX>>,
        view: &dyn LotView,
        groups: Vec<Group>,
        templates: Vec<Rc<TemplateInfo>>,
        parts_cast: bool,
        geometry: &dyn Fn(usize) -> Vec<(Vec<f32>, Vec<u32>)>,
    ) -> ShadowsMoved {
        self.buffers().clear();
        self.placed.clear();
        self.glows.clear();
        self.mirrors.clear();
        self.draws.clear();
        self.wall_hidden.clear();
        self.ridden_hidden.clear();
        // What each tile's top belongs to, for the things standing on tops.
        let mut tops: HashMap<(i64, i64), f64> = HashMap::new();
        for g in &groups {
            for &i in &g.objects {
                let o = &world.objects[i];
                if content
                    .object(&o.def)
                    .and_then(|d| d.surface.as_ref())
                    .is_none()
                {
                    continue;
                }
                for z in (o.z as i64)..((o.z + o.d) as i64) {
                    for x in (o.x as i64)..((o.x + o.w) as i64) {
                        tops.insert((x, z), o.id);
                    }
                }
            }
        }
        let mut moving: Vec<MovingObject> = Vec::new();
        let mut any_cast = false;
        for (n, g) in groups.iter().enumerate() {
            let template = &templates[n];
            let model = entry(&g.model);
            let vary = model.as_ref().and_then(|e| e.entry.vary).unwrap_or(0.0);
            let motion = template.motion.clone();
            let motions = motion
                .as_ref()
                .and(motions_of(model.as_deref()))
                .map(Rc::new);
            let part_count = motion.as_ref().map_or(0, |m| {
                (m.parts.iter().copied().max().unwrap_or(-1) + 1).max(0) as usize
            });
            let count = g.objects.len();
            let body = self.buffers().add(vec![0.0; count * 16]);
            let parts: Vec<usize> = (0..part_count)
                .map(|_| self.buffers().add(vec![0.0; count * 16]))
                .collect();
            let def = content.object(&world.objects[g.objects[0]].def);
            let light = def.and_then(|d| d.light.as_ref());
            let interactions: Rc<Vec<String>> = Rc::new(def.map_or_else(Vec::new, |d| {
                d.interactions.iter().map(|i| i.id.clone()).collect()
            }));
            for (i, &oi) in g.objects.iter().enumerate() {
                let o = &world.objects[oi];
                let def = content.object(&o.def);
                let layer = def.and_then(|d| d.layer);
                let k = view.storey_of(o.z);
                let (m, y0) = object_matrix(o, vary, k, view.row_of(k));
                self.buffers().set_row(body, i, &m);
                let bottom = if matches!(layer, Some(Layer::Wall | Layer::Ceiling)) {
                    0f64.max(template.bottom.unwrap_or(0.0).min(template.height - 0.05))
                } else {
                    0.0
                };
                let [px, pz, pw, pd] = pick_box(
                    content,
                    o,
                    vary,
                    template.outline.as_ref(),
                    motions.as_deref(),
                    view,
                );
                self.placed.push(PlacedObject {
                    id: o.id,
                    storey: k,
                    y0,
                    min_x: px,
                    min_z: pz,
                    max_x: px + pw,
                    max_z: pz + pd,
                    height: template.height,
                    bottom,
                    wall_cut: (layer == Some(Layer::Wall)).then(|| wall_cut_bits(world, o, view)),
                    host: if layer == Some(Layer::Surface) {
                        tops.get(&(o.x as i64, o.z as i64)).copied()
                    } else {
                        None
                    },
                    pop: PopTarget {
                        matrices: body,
                        index: i,
                    },
                    shadow: None,
                    group: n,
                    vary,
                });
                if let (Some(motion), Some(motions)) = (&motion, &motions) {
                    // A lamp's fan turns while it's on; a fire's flames (its uses' clips) burn while it's lit; curtains
                    // are drawn as the sim has them.
                    let burns = light.filter(|l| l.fire == Some(true)).map(|_| {
                        let mut all: Vec<String> = Vec::new();
                        for (_, clips) in motions.uses.entries() {
                            for c in clips {
                                if !all.contains(&c.clip) {
                                    all.push(c.clip.clone());
                                }
                            }
                        }
                        all
                    });
                    let moving_parts = parts
                        .iter()
                        .map(|&b| MovingPart {
                            meshes: vec![b],
                            matrices: b,
                        })
                        .collect();
                    moving.push(MovingObject {
                        id: o.id,
                        target: MotionTarget {
                            matrices: body,
                            index: i,
                            moving: Some(MovingTarget {
                                parts: moving_parts,
                                poses: rest_poses(part_count),
                            }),
                        },
                        motion: motion.clone(),
                        motions: motions.clone(),
                        interactions: interactions.clone(),
                        open: o.open.unwrap_or(false),
                        stage: o.growth,
                        running: o.running.unwrap_or(false),
                        slot_of: Some(SlotPlaces::of(o, def)),
                        lamp: light.is_some_and(|l| l.switch != Some(false)),
                        burns,
                        curtain: def.and_then(|d| d.over_window).unwrap_or(false),
                    });
                }
                // Mirrors on a moving part (a mirror cabinet's door) follow that part's buffer.
                for (s, &part) in template.mirrors.iter().enumerate() {
                    let buffer = if part >= 0 && (part as usize) < parts.len() {
                        parts[part as usize]
                    } else {
                        body
                    };
                    self.mirrors.push((n, s, buffer, i));
                }
            }
            // At rest, the parts are where the body is.
            let rest = self.motion.hooks.matrices[body].clone();
            for &p in &parts {
                self.motion.hooks.matrices[p].copy_from_slice(&rest);
            }
            for b in std::iter::once(body).chain(parts.iter().copied()) {
                self.buffers().upload(b, true);
            }
            // (A moving part casting makes its moves draw the shadows again.)
            any_cast |= parts_cast
                && part_count > 0
                && motion
                    .as_ref()
                    .is_some_and(|m| m.parts.iter().any(|&p| p >= 0));
            // Glows: per instance strengths, by the room each stands in; on a moving part, its buffer.
            let mut glows = Vec::new();
            for tg in &template.glows {
                let still = tg.part < 0 || tg.part as usize >= parts.len();
                let room_of = |o: &ObjectPlacement| {
                    let at = ((o.z + o.d / 2.0).floor() * world.width + (o.x + o.w / 2.0).floor())
                        as usize;
                    world.rooms.get(at).copied().unwrap_or(0)
                };
                let list: Vec<&ObjectPlacement> =
                    g.objects.iter().map(|&i| &*world.objects[i]).collect();
                self.glows.push(Glow {
                    matrices: if still { body } else { parts[tg.part as usize] },
                    colors: vec![0.0; count * 4],
                    rooms: list.iter().map(|o| room_of(o)).collect(),
                    lamps: list
                        .iter()
                        .map(|o| {
                            if light.is_some_and(|l| l.switch != Some(false)) {
                                o.id
                            } else {
                                -1.0
                            }
                        })
                        .collect(),
                    ids: list.iter().map(|o| o.id).collect(),
                    screen: tg.screen,
                    glass: light.is_some_and(|l| l.fire != Some(true)) && !tg.screen,
                    base: light
                        .filter(|l| l.fire == Some(true))
                        .map(|_| vec![0.0; count]),
                    enabled: false,
                    dirty: true,
                });
                glows.push(self.glows.len() - 1);
            }
            self.draws.push(GroupDraws {
                count,
                body,
                parts,
                glows,
            });
        }
        self.moving_parts_cast = any_cast;
        self.groups = groups;
        self.templates = templates;
        self.motion.set(moving);
        self.contact_shadows();
        self.pull_up_chairs(world, content, view, geometry);
        let ridden: Vec<f64> = self.ridden_ids.iter().map(|&i| i as f64).collect();
        self.hide_ridden(&ridden);
        ShadowsMoved::Now
    }

    /// The contact shadows under the things on the floor or a top, each shaped like it and placed as it is: a copy a
    /// shown thing (flat to nothing where it has no shape), each reading its tile of the atlas.
    fn contact_shadows(&mut self) {
        let count = self.placed.len();
        if count == 0 {
            self.shadows = None;
            return;
        }
        let buffer = self.buffers().add(vec![0.0; count * 16]);
        let mut shapes: Vec<Rc<ContactShape>> = Vec::new();
        let mut tile_of = vec![usize::MAX; count];
        for i in 0..count {
            let p = &self.placed[i];
            let at = self.motion.hooks.row(p.pop.matrices, p.pop.index);
            let shape = self.templates[p.group].contact.clone();
            let m = match &shape {
                None => hidden(&at),
                Some(shape) => {
                    let n = match shapes.iter().position(|s| Rc::ptr_eq(s, shape)) {
                        Some(n) => n,
                        None => {
                            shapes.push(shape.clone());
                            shapes.len() - 1
                        }
                    };
                    tile_of[i] = n;
                    contact_matrix(shape, &at)
                }
            };
            self.placed[i].shadow = Some(PopTarget {
                matrices: buffer,
                index: i,
            });
            self.motion.hooks.set_row(buffer, i, &m);
        }
        self.buffers().upload(buffer, true);
        // (The same shapes as the last build, in the same order: its atlas as it is, not made and sent up again.)
        let same = self.last_shapes.len() == shapes.len()
            && self
                .last_shapes
                .iter()
                .zip(&shapes)
                .all(|(a, b)| Rc::ptr_eq(a, b));
        let atlas = (!same)
            .then(|| contact_atlas(&shapes.iter().map(|s| s.alpha.clone()).collect::<Vec<_>>()));
        if let Some(a) = &atlas {
            self.last_rects = a.rects.clone();
        }
        self.last_shapes = shapes;
        let tiles = tile_of
            .iter()
            .map(|&t| {
                if t == usize::MAX {
                    [0.0; 4]
                } else {
                    self.last_rects[t]
                }
            })
            .collect();
        self.shadows = Some(ContactShadows {
            buffer,
            count,
            tiles,
            atlas,
        });
    }

    /// The tables the seats in the new world face, for the residents to pull their chairs up to; none pulled in yet.
    /// `geometry`: template `n`'s meshes (model space positions and triangles; its CPU copy).
    fn pull_up_chairs(
        &mut self,
        world: &LotWorld,
        content: &Content,
        view: &dyn LotView,
        geometry: &dyn Fn(usize) -> Vec<(Vec<f32>, Vec<u32>)>,
    ) {
        self.pulled_in.clear();
        let by_id: HashMap<i64, usize> = self
            .placed
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id as i64, i))
            .collect();
        let (buffers, placed, draws, templates) = (
            &self.motion.hooks,
            &self.placed,
            &self.draws,
            &self.templates,
        );
        let drawn = |id: f64| -> Option<DrawnObject> {
            let p = placed[*by_id.get(&(id as i64))?].clone();
            let m = buffers.row(p.pop.matrices, p.pop.index);
            let geometry = move || {
                let motion = templates[p.group].motion.as_deref();
                // (An instance is drawn at its own matrix, its moving parts' meshes at theirs.)
                geometry(p.group)
                    .into_iter()
                    .enumerate()
                    .map(|(j, (positions, indices))| DrawnGeometry {
                        positions,
                        indices,
                        matrix: buffers.row(draws[p.group].buffer_of(motion, j), p.pop.index),
                    })
                    .collect()
            };
            Some(DrawnObject {
                x: m[12] as f64,
                z: m[14] as f64,
                geometry: Box::new(geometry),
            })
        };
        let floor = |o: &ObjectPlacement| view.storey_of(o.z) * WALL_HEIGHT;
        self.tables = table_rooms(world, content, &drawn, &floor);
        self.seat_turns = world
            .objects
            .iter()
            .filter(|o| self.tables.contains_key(&(o.id as i64)))
            .map(|o| (o.id as i64, o.rot))
            .collect();
    }

    /// A world that only changed what's drawn of its objects (an opening clip, a crop's stage), in place: their picking
    /// boxes, and the clips follow on from here.
    pub fn patch(&mut self, content: &Content, changed: &[ObjectPlacement], view: &dyn LotView) {
        let by_id: HashMap<i64, &ObjectPlacement> =
            changed.iter().map(|o| (o.id as i64, o)).collect();
        for p in &mut self.placed {
            let Some(o) = by_id.get(&(p.id as i64)) else {
                continue;
            };
            let t = &self.templates[p.group];
            let motions = self.motion.motions_of(p.id);
            let [px, pz, pw, pd] = pick_box(content, o, p.vary, t.outline.as_ref(), motions, view);
            (p.min_x, p.min_z, p.max_x, p.max_z) = (px, pz, px + pw, pz + pd);
        }
        self.motion.patch(changed);
    }

    fn write(&mut self, target: PopTarget, matrix: &[f32; 16]) {
        let b = &mut self.motion.hooks;
        b.set_row(target.matrices, target.index, matrix);
        b.upload(target.matrices, true);
        // (Its moving parts after it.)
        if let Some(id) = self.placed.iter().find(|p| p.pop == target).map(|p| p.id)
            && let Some(o) = self.motion.object(id)
        {
            let t = o.target.clone();
            self.motion.hooks.write_moving(&t, None);
        }
    }

    fn find(&self, id: f64) -> Option<&PlacedObject> {
        self.placed.iter().find(|p| p.id == id)
    }

    /// Things on a wall go with their wall: all with walls down (`down`), and in cutaway those on the walls that drop
    /// (`bits`), on the storey in view (`storey`: those under it stand with their walls up, `storeys::walls_up`).
    /// `keep`: one that stays shown (held in build mode).
    pub fn cut_wall_items(
        &mut self,
        bits: u32,
        down: bool,
        storey: f64,
        keep: Option<f64>,
    ) -> ShadowsMoved {
        let mut moved = ShadowsMoved::No;
        for i in 0..self.placed.len() {
            let p = &self.placed[i];
            let Some(cut) = p.wall_cut else { continue };
            if Some(p.id) == keep {
                continue;
            }
            let (id, pop) = (p.id as i64, p.pop);
            let up = client_base::storeys::walls_up(p.storey, storey);
            let hide = !up && (down || bits & cut != 0);
            match (hide, self.wall_hidden.get(&id).copied()) {
                (true, None) => {
                    let m = self.motion.hooks.row(pop.matrices, pop.index);
                    self.wall_hidden.insert(id, m);
                    self.write(pop, &hidden(&m));
                    moved = ShadowsMoved::Now;
                }
                (false, Some(saved)) => {
                    self.wall_hidden.remove(&id);
                    self.write(pop, &saved);
                    moved = ShadowsMoved::Now;
                }
                _ => {}
            }
        }
        moved
    }

    /// Draws the chairs residents sit pulled up to a table (`pulled`: by chair, how far in, m), and those let go back
    /// where they stand (the residents call it each frame).
    pub fn pull_chairs(&mut self, pulled: &[(f64, f64)], held: Option<f64>) -> ShadowsMoved {
        let mut moved = false;
        let gone: Vec<i64> = self
            .pulled_in
            .keys()
            .copied()
            .filter(|id| !pulled.iter().any(|p| p.0 as i64 == *id))
            .collect();
        for id in gone {
            for (target, m) in self.pulled_in.remove(&id).unwrap().1 {
                self.write(target, &m);
            }
            moved = true;
        }
        for &(id, by) in pulled {
            let was = self.pulled_in.get(&(id as i64));
            if was.is_some_and(|w| (w.0 - by).abs() < 0.001) || held == Some(id) {
                continue;
            }
            let Some(p) = self.find(id) else { continue };
            let targets: Vec<PopTarget> = std::iter::once(p.pop).chain(p.shadow).collect();
            let saved = match was {
                Some(w) => w.1.clone(),
                None => targets
                    .iter()
                    .map(|&t| (t, self.motion.hooks.row(t.matrices, t.index)))
                    .collect(),
            };
            let rot = self.seat_turns.get(&(id as i64)).copied().unwrap_or(0.0);
            for (target, m) in &saved {
                self.write(*target, &pull_matrix(m, rot, by));
            }
            self.pulled_in.insert(id as i64, (by, saved));
            moved = true;
        }
        // (Eased in and out over a few frames: their shadows at the shadow rate.)
        if moved {
            ShadowsMoved::Soon
        } else {
            ShadowsMoved::No
        }
    }

    /// The things ridden now (a bike, an e-scooter) aren't drawn where they stand, nor their contact shadows; those
    /// no longer ridden are again. Kept across builds.
    pub fn hide_ridden(&mut self, ids: &[f64]) -> ShadowsMoved {
        self.ridden_ids = ids.iter().map(|&i| i as i64).collect();
        let mut changed = false;
        let back: Vec<i64> = self
            .ridden_hidden
            .keys()
            .copied()
            .filter(|id| !self.ridden_ids.contains(id))
            .collect();
        for id in back {
            for (target, m) in self.ridden_hidden.remove(&id).unwrap() {
                self.write(target, &m);
            }
            changed = true;
        }
        for &id in ids {
            if self.ridden_hidden.contains_key(&(id as i64)) {
                continue;
            }
            let Some(p) = self.find(id) else { continue };
            let saved: Vec<(PopTarget, [f32; 16])> = std::iter::once(p.pop)
                .chain(p.shadow)
                .map(|t| (t, self.motion.hooks.row(t.matrices, t.index)))
                .collect();
            for (target, m) in &saved {
                self.write(*target, &hidden(m));
            }
            self.ridden_hidden.insert(id as i64, saved);
            changed = true;
        }
        if changed {
            ShadowsMoved::Now
        } else {
            ShadowsMoved::No
        }
    }

    /// Whether the thing `id` is hidden with its wall now, or ridden off: not picked then.
    pub fn wall_item_hidden(&self, id: f64) -> bool {
        self.wall_hidden.contains_key(&(id as i64)) || self.ridden_hidden.contains_key(&(id as i64))
    }

    /// The lamps (and fires) switched off, by object id.
    pub fn set_lamps_off(&mut self, off: &[f64]) {
        self.lamps_off = off.iter().map(|&i| i as i64).collect();
        self.motion.set_lamps_off(off.iter().copied());
    }

    /// The lighting's lamps' level (0 by day .. 1 at night): the night clips, and the shades' level (`glow_level`).
    pub fn set_lamps(&mut self, lamps: f64) -> f64 {
        self.motion.set_lamps(lamps);
        glow_level(lamps)
    }

    /// The shades' and fires' glow: each copy as bright as its lamp, or its room's lights, at the lamps' level (by day
    /// too in a room without windows); a glow with nothing lit isn't drawn. Screens are lit by use. Whether a glow
    /// changed. Also tells the motion which night clips stand unlit (a candle in a room with its lights out).
    pub fn apply_glow(&mut self, light: &dyn GlowLight) -> bool {
        self.level = light.level();
        let mut any = false;
        let mut unlit: HashSet<i64> = HashSet::new();
        for n in 0..self.glows.len() {
            if self.glows[n].screen {
                any = self.write_screen_glow(n) || any;
                continue;
            }
            let g = &mut self.glows[n];
            let (mut lit, mut changed) = (false, false);
            for i in 0..g.ids.len() {
                let (room, lamp) = (g.rooms[i], g.lamps[i]);
                if lamp < 0.0 && room != 0 && light.room_on(room) < 0.5 {
                    unlit.insert(g.ids[i] as i64);
                }
                let on = if lamp >= 0.0 {
                    light.lamp_on(lamp)
                } else if room != 0 {
                    light.room_on(room)
                } else {
                    1.0
                };
                let dark = room != 0 && light.dimmed(room);
                let f = (if dark { 1.0 } else { light.level() }) * on;
                lit |= f > 0.0;
                if let Some(base) = &mut g.base {
                    // A fire: its colour flickers about the base, so only the base changing is a change.
                    if base[i] == f as f32 {
                        continue;
                    }
                    base[i] = f as f32;
                }
                let gain = if g.glass {
                    LAMP_GLASS * if dark { light.dark() } else { 1.0 }
                } else {
                    1.0
                };
                changed = set_glow(g, i, f, gain) || changed;
            }
            g.dirty |= changed;
            any |= changed || g.enabled != lit;
            g.enabled = lit;
        }
        self.motion
            .set_unlit(Box::new(move |id| unlit.contains(&(id as i64))));
        any
    }

    fn write_screen_glow(&mut self, n: usize) -> bool {
        let t = self.flicker_time / 1000.0;
        let (level, reduced) = (self.level, self.reduced_motion);
        let g = &mut self.glows[n];
        let (mut changed, mut on) = (false, false);
        for i in 0..g.ids.len() {
            let id = g.ids[i];
            let mut f = 0.0;
            if self.screen_on.contains(&(id as i64)) {
                on = true;
                f = screen_glow(id, t, level, reduced) as f64;
            }
            changed = set_glow(g, i, f, 1.0) || changed;
        }
        g.dirty |= changed;
        if g.enabled == on {
            return changed;
        }
        g.enabled = on;
        true
    }

    fn animate_fires(&mut self) -> bool {
        let t = self.flicker_time / 1000.0;
        let mut any = false;
        for n in 0..self.glows.len() {
            let Some(base) = self.glows[n].base.clone() else {
                continue;
            };
            let mut changed = false;
            for (i, &b) in base.iter().enumerate() {
                let id = self.glows[n].ids[i];
                // (Only while its flames sway: near the camera, not on Low, not with Reduce motion.)
                let f = if b > 0.0 && self.motion.burning(id) {
                    (b as f64 * fire_flicker(id, t)) as f32
                } else {
                    b
                };
                changed = set_glow(&mut self.glows[n], i, f as f64, 1.0) || changed;
            }
            self.glows[n].dirty |= changed;
            any |= changed;
        }
        any
    }

    fn animate_screens(&mut self, curr: &[f32], layout: &SnapshotLayout) -> bool {
        if !self.glows.iter().any(|g| g.screen) {
            return false;
        }
        let k = &layout.sim;
        let at = |i: f64| curr.get(i as usize).map_or(f64::NAN, |&v| v as f64);
        self.screen_on.clear();
        let count = client_base::js::to_int32(at(layout.header.sim_count));
        for i in 0..count.max(0) {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            if client_base::js::to_int32(at(o + k.action)) < 0 {
                continue;
            }
            let id = client_base::js::to_int32(at(o + k.object));
            if id >= 0 {
                self.screen_on.insert(id as i64);
            }
        }
        let mut changed = false;
        for n in 0..self.glows.len() {
            if self.glows[n].screen {
                changed = self.write_screen_glow(n) || changed;
            }
        }
        changed
    }

    /// The game's frame: the clips (`eye`: the camera, game space), the screens, the fires' flicker (its clock runs only
    /// while the game does: paused, nothing flickers). `now`: the frame's time (ms).
    pub fn update(
        &mut self,
        curr: &[f32],
        layout: &SnapshotLayout,
        now: f64,
        eye: [f64; 3],
    ) -> Updated {
        let moved = self.motion.update(curr, layout, now, &layout.actions, eye);
        if crate::object_motion::playback_rate(curr, &layout.header) > 0.0 {
            self.flicker_time += (now - self.flicker_at).max(0.0);
        }
        self.flicker_at = now;
        let screens = self.animate_screens(curr, layout);
        let fires = self.animate_fires();
        Updated {
            changed: fires || screens || moved.moved || moved.ambient,
            parts_moved: moved.moved && self.moving_parts_cast,
        }
    }

    /// A seat's or other thing's 16 floats now (dev tools' `objectPoints`, the residents).
    pub fn matrix(&self, id: f64) -> Option<[f32; 16]> {
        let p = self.find(id)?;
        Some(self.motion.hooks.row(p.pop.matrices, p.pop.index))
    }

    /// The lot's things go (the session ended).
    pub fn clear(&mut self) {
        self.buffers().clear();
        self.groups.clear();
        self.templates.clear();
        self.draws.clear();
        self.placed.clear();
        self.glows.clear();
        self.mirrors.clear();
        self.shadows = None;
        self.tables.clear();
        self.pulled_in.clear();
        self.wall_hidden.clear();
        self.ridden_hidden.clear();
        self.motion.clear();
    }
}

// --- table tuck -------------------------------------------------

/// What a seat pulled up to a table has in front of it, in the seat's frame (from its middle, on its floor).
#[derive(Clone, Debug, PartialEq)]
pub struct TableRoom {
    /// The table (object id).
    pub host: f64,
    /// The top's height above the seat's floor (m).
    pub top: f64,
    /// The table's triangles as boxes, 6 floats each: right0, right1, up0, up1, ahead0, ahead1 (m).
    pub boxes: Vec<f32>,
}

/// A mesh of an object as drawn: its vertices, its triangles, and where they are drawn (a vertex times `matrix`).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnGeometry {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub matrix: [f32; 16],
}

/// An object as drawn: where its middle is (its instance's place, game space), and its meshes (its moving parts' too).
pub struct DrawnObject<'a> {
    pub x: f64,
    pub z: f64,
    pub geometry: Box<dyn Fn() -> Vec<DrawnGeometry> + 'a>,
}

/// Only what is this close to the seat's line (m, to either side) and this far ahead is kept.
const KEEP_SIDE: f64 = 0.6;
const KEEP_AHEAD: f64 = 2.5;

struct ContentShapes<'a>(&'a Content);

impl Shapes for ContentShapes<'_> {
    fn object(&self, id: &str) -> Option<std::borrow::Cow<'_, Shape>> {
        self.0
            .object(id)
            .map(|o| std::borrow::Cow::Owned(Shape::from(o)))
    }
    fn radius(&self, def: Option<&Shape>) -> f64 {
        0.02f64.max(0.45f64.min(def.and_then(|d| d.radius).unwrap_or(0.12)))
    }
}

fn placed_of(o: &ObjectPlacement) -> Placed {
    Placed {
        id: Some(o.id),
        def: o.def.clone(),
        x: o.x,
        z: o.z,
        rot: o.rot,
        turn: o.turn,
        offset: o.offset,
        w: Some(o.w),
        d: Some(o.d),
        size: o.size,
        tall: o.tall,
    }
}

/// The tables the seats in `world` face, with what of each is in front of the seat, by seat id. `drawn`: an object as
/// it is drawn, if it is; `floor`: the floor height of its row.
pub fn table_rooms<'a>(
    world: &LotWorld,
    content: &Content,
    drawn: &dyn Fn(f64) -> Option<DrawnObject<'a>>,
    floor: &dyn Fn(&ObjectPlacement) -> f64,
) -> HashMap<i64, TableRoom> {
    let mut rooms = HashMap::new();
    // Only what is drawn (the lot in view's things): a whole town's seats against a whole town's things would cost a
    // big world seconds.
    let shown: Vec<&ObjectPlacement> = world
        .objects
        .iter()
        .map(|o| &**o)
        .filter(|o| drawn(o.id).is_some())
        .collect();
    let seats: Vec<&&ObjectPlacement> = shown
        .iter()
        .filter(|o| {
            content
                .object(&o.def)
                .and_then(|d| d.seat_at.as_ref())
                .is_some_and(|s| !s.is_empty())
        })
        .collect();
    if seats.is_empty() {
        return rooms;
    }
    let walls: HashSet<(bool, i64, i64)> = world
        .walls
        .iter()
        .map(|w| (w.axis == Axis::V, w.x as i64, w.z as i64))
        .collect();
    let wall_between = |ax: f64, az: f64, bx: f64, bz: f64| {
        if bx != ax {
            walls.contains(&(true, ax.max(bx) as i64, az as i64))
        } else {
            walls.contains(&(false, ax as i64, az.max(bz) as i64))
        }
    };
    let placed: Vec<Placed> = shown.iter().map(|o| placed_of(o)).collect();
    let shapes = ContentShapes(content);
    for seat in seats {
        let Some(table) = faced_table(
            &shapes,
            &placed,
            &placed_of(seat),
            &wall_between,
            world.storey_depth.unwrap_or(0.0),
        ) else {
            continue;
        };
        let table = shown[placed.iter().position(|p| std::ptr::eq(p, table)).unwrap()];
        let Some(surface) = content.object(&table.def).and_then(|d| d.surface.as_ref()) else {
            continue;
        };
        let (Some(there), Some(own)) = (drawn(table.id), drawn(seat.id)) else {
            continue;
        };
        // The seat's frame: its middle (its instance's place), ahead along its facing, right across it.
        let (cx, cz) = (own.x, own.z);
        let y0 = floor(seat);
        let yaw = (seat.rot * PI) / 2.0;
        let (ax, az) = (libm::sin(yaw), libm::cos(yaw));
        let (rx, rz) = (libm::cos(yaw), -libm::sin(yaw));
        let mut boxes: Vec<f32> = Vec::new();
        for g in (there.geometry)() {
            let n = g.positions.len() / 3;
            let matrix = g.matrix.map(|v| v as f64);
            let (mut right, mut up, mut ahead) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
            for i in 0..n {
                let p = &g.positions[i * 3..i * 3 + 3];
                let v = transform_point(&matrix, p[0] as f64, p[1] as f64, p[2] as f64);
                let (dx, dz) = (v[0] - cx, v[2] - cz);
                right[i] = (dx * rx + dz * rz) as f32;
                up[i] = (v[1] - y0) as f32;
                ahead[i] = (dx * ax + dz * az) as f32;
            }
            for t in g.indices.as_chunks::<3>().0 {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                let (r0, r1) = (
                    right[a].min(right[b]).min(right[c]),
                    right[a].max(right[b]).max(right[c]),
                );
                let (f0, f1) = (
                    ahead[a].min(ahead[b]).min(ahead[c]),
                    ahead[a].max(ahead[b]).max(ahead[c]),
                );
                if (r1 as f64) < -KEEP_SIDE
                    || r0 as f64 > KEEP_SIDE
                    || f1 < 0.0
                    || f0 as f64 > KEEP_AHEAD
                {
                    continue;
                }
                boxes.extend([
                    r0,
                    r1,
                    up[a].min(up[b]).min(up[c]),
                    up[a].max(up[b]).max(up[c]),
                    f0,
                    f1,
                ]);
            }
        }
        if !boxes.is_empty() {
            rooms.insert(
                seat.id as i64,
                TableRoom {
                    host: table.id,
                    top: surface.height + table.tall.unwrap_or(0.0) / 100.0,
                    boxes,
                },
            );
        }
    }
    rooms
}

/// How far ahead of the seat's middle (m) the nearest of the table is within `right` ± `half` across and between
/// `low` and `high` above the floor (Infinity: nothing there).
pub fn nearest_ahead(room: &TableRoom, right: f64, half: f64, low: f64, high: f64) -> f64 {
    let mut near = f64::INFINITY;
    for b in room.boxes.as_chunks::<6>().0 {
        let b = (*b).map(f64::from);
        if b[1] < right - half || b[0] > right + half || b[3] < low || b[2] > high {
            continue;
        }
        near = near.min(b[4]);
    }
    near
}

/// How far ahead of the seat's middle (m) the table reaches at its furthest within `right` ± `half` across and
/// between `low` and `high` (-Infinity: nothing there).
pub fn furthest_ahead(room: &TableRoom, right: f64, half: f64, low: f64, high: f64) -> f64 {
    let mut far = f64::NEG_INFINITY;
    for b in room.boxes.as_chunks::<6>().0 {
        let b = (*b).map(f64::from);
        if b[1] < right - half || b[0] > right + half || b[3] < low || b[2] > high {
            continue;
        }
        far = far.max(b[5]);
    }
    far
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_motion::slot_place;
    use client_base::testing::merged_content;

    /// Two storeys of 20 rows, all in view.
    struct Two;
    impl LotView for Two {
        fn storey(&self) -> f64 {
            0.0
        }
        fn storey_of(&self, z: f64) -> f64 {
            if z >= 20.0 { 1.0 } else { 0.0 }
        }
        fn row_of(&self, k: f64) -> f64 {
            k * 20.0
        }
        fn in_view(&self, _: f64, _: f64, _: f64) -> bool {
            true
        }
        fn closed(&self, _: f64, _: f64, _: f64) -> bool {
            false
        }
    }

    fn content() -> Content {
        Content::new(merged_content()).unwrap()
    }

    fn placement(json: serde_json::Value) -> ObjectPlacement {
        let mut o = serde_json::json!({ "quality": 0, "sellValue": 0 });
        o.as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        serde_json::from_value(o).unwrap()
    }

    fn motions(json: &str) -> Motions {
        let entry: ModelEntryX = serde_json::from_str(&format!(
            r#"{{"type":"model","url":"x.glb","motions":{json}}}"#
        ))
        .unwrap();
        motions_of(Some(&entry)).unwrap()
    }

    // Recorded goldens (`pick_box`, `wall_cut_bits`, `slot_place`, `table_rooms`, `nearest_ahead`, `furthest_ahead`
    // on the shipped content).
    #[test]
    fn picked_by_what_is_drawn_of_it_its_disc_on_a_top_or_its_tiles_held_open() {
        let c = content();
        let kettle = placement(
            serde_json::json!({ "id": 1, "def": "kettle", "x": 3, "z": 24, "rot": 0, "w": 1, "d": 1, "offset": [12, -20], "lift": 0.9 }),
        );
        assert_eq!(
            pick_box(&c, &kettle, 0.0, None, None, &Two),
            [3.464, 4.144000000000001, 0.312, 0.312]
        );
        let table = placement(
            serde_json::json!({ "id": 2, "def": "diningTable", "x": 4, "z": 5, "rot": 1, "w": 1, "d": 2, "turn": 10 }),
        );
        let outline = Outline {
            min_x: -0.6,
            max_x: 0.6,
            min_z: -0.35,
            max_z: 0.45,
        };
        assert_eq!(
            pick_box(&c, &table, 0.12, Some(&outline), None, &Two),
            [4.0, 5.179067446675814, 1.0, 1.579992665004636]
        );
        let bunk = placement(
            serde_json::json!({ "id": 3, "def": "bedBunk", "x": 1, "z": 1, "rot": 2, "w": 2, "d": 1, "open": true }),
        );
        let small = Outline {
            min_x: -0.2,
            max_x: 0.2,
            min_z: -0.2,
            max_z: 0.2,
        };
        let fold = motions(r#"{"open":"fold"}"#);
        assert_eq!(
            pick_box(&c, &bunk, 0.0, Some(&small), Some(&fold), &Two),
            [1.0, 1.0, 2.0, 1.0]
        );
        let shut = ObjectPlacement {
            open: Some(false),
            ..bunk
        };
        assert_eq!(
            pick_box(&c, &shut, 0.0, Some(&small), Some(&fold), &Two),
            [1.77, 1.27, 0.45999999999999996, 0.45999999999999996]
        );
    }

    fn lot_rooms() -> Vec<u16> {
        let (w, d) = (8, 40);
        let mut rooms = vec![0u16; w * d];
        for z in 2..4 {
            for x in 0..6 {
                rooms[z * w + x] = 1;
                rooms[(z + 20) * w + x] = 2;
            }
        }
        rooms
    }

    #[test]
    fn a_wall_thing_goes_with_its_wall_seen_from_either_room_or_its_front() {
        let rooms = lot_rooms();
        let world = LotWorld {
            width: 8.0,
            depth: 40.0,
            storey_depth: Some(20.0),
            rooms: &rooms,
            walls: &[],
            objects: &[],
        };
        let bits: Vec<u32> = [[1, 2, 0, 2, 1], [1, 4, 2, 2, 1], [6, 2, 1, 1, 2], [6, 2, 3, 1, 2], [2, 22, 0, 1, 1], [2, 20, 0, 1, 1]]
            .iter()
            .map(|&[x, z, rot, w, d]| {
                let o = placement(serde_json::json!({ "id": 9, "def": "wallCabinet", "x": x, "z": z, "rot": rot, "w": w, "d": d }));
                wall_cut_bits(&world, &o, &Two)
            })
            .collect();
        assert_eq!(bits, vec![4, 8, 3, 2, 4, 4]);
    }

    #[test]
    fn residents_sit_in_their_slots() {
        let c = content();
        let bunk = placement(
            serde_json::json!({ "id": 3, "def": "bedBunk", "x": 1, "z": 1, "rot": 1, "w": 1, "d": 2 }),
        );
        let half = std::f64::consts::FRAC_PI_2;
        assert_eq!(slot_place(&bunk, c.object("bedBunk"), 0), (1.5, 2.02, half));
        assert_eq!(slot_place(&bunk, c.object("bedBunk"), 1), (1.5, 1.98, half));
        let sofa = placement(
            serde_json::json!({ "id": 4, "def": "sofa", "x": 1, "z": 1, "rot": 2, "w": 3, "d": 1, "size": [240, 90], "turn": 15 }),
        );
        let pi = std::f64::consts::PI;
        let got: Vec<_> = (0..3)
            .map(|k| slot_place(&sofa, c.object("sofa"), k))
            .collect();
        assert_eq!(
            got,
            vec![
                (3.1, 1.5, pi),
                (1.9, 1.5, pi),
                (0.7000000000000002, 1.4999999999999998, pi)
            ]
        );
    }

    /// A box's 8 corners and 12 triangles (the golden's).
    fn cube(x0: f32, x1: f32, y0: f32, y1: f32, z0: f32, z1: f32) -> (Vec<f32>, Vec<u32>) {
        let p = vec![
            x0, y0, z0, x1, y0, z0, x1, y1, z0, x0, y1, z0, x0, y0, z1, x1, y0, z1, x1, y1, z1, x0,
            y1, z1,
        ];
        let i = vec![
            0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 2, 6, 3, 6, 7, 1, 2, 6, 1, 6,
            5, 0, 3, 7, 0, 7, 4,
        ];
        (p, i)
    }

    #[test]
    fn a_seat_reads_what_of_its_table_is_in_front_of_it() {
        let c = content();
        let objects = vec![
            Rc::new(placement(
                serde_json::json!({ "id": 10, "def": "diningChair", "x": 2, "z": 3, "rot": 0, "w": 1, "d": 1 }),
            )),
            Rc::new(placement(
                serde_json::json!({ "id": 11, "def": "tableDining4", "x": 2, "z": 4, "rot": 0, "w": 2, "d": 1, "tall": 4 }),
            )),
        ];
        let world = LotWorld {
            width: 8.0,
            depth: 8.0,
            storey_depth: Some(0.0),
            rooms: &[],
            walls: &[],
            objects: &objects,
        };
        let at: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0, 4.5, 1.0,
        ];
        let drawn = |id: f64| -> Option<DrawnObject> {
            match id as i64 {
                10 => Some(DrawnObject {
                    x: 2.5,
                    z: 3.5,
                    geometry: Box::new(Vec::new),
                }),
                11 => Some(DrawnObject {
                    x: 3.0,
                    z: 4.5,
                    geometry: Box::new(move || {
                        [
                            cube(-0.5, 0.5, 0.72, 0.76, -0.4, 0.4),
                            cube(-0.45, -0.4, 0.0, 0.72, -0.35, -0.3),
                        ]
                        .into_iter()
                        .map(|(positions, indices)| DrawnGeometry {
                            positions,
                            indices,
                            matrix: at,
                        })
                        .collect()
                    }),
                }),
                _ => None,
            }
        };
        let rooms = table_rooms(&world, &c, &drawn, &|_| 0.0);
        let room = &rooms[&10];
        assert_eq!((room.host, room.top), (11.0, 0.79));
        let gold: serde_json::Value = serde_json::from_str(GOLDEN_ROOM).unwrap();
        let boxes: Vec<f32> = gold
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        assert_eq!(room.boxes, boxes);
        assert_eq!(nearest_ahead(room, 0.0, 0.2, 0.3, 0.8), 0.6000000238418579);
        assert_eq!(nearest_ahead(room, -0.4, 0.05, 0.0, 0.5), f64::INFINITY);
        assert_eq!(furthest_ahead(room, 0.0, 0.2, 0.0, 1.0), 1.399999976158142);
        assert_eq!(nearest_ahead(room, 2.0, 0.1, 0.0, 1.0), f64::INFINITY);
    }

    // A build places each thing and its contact shadow; cutaway hides a wall thing and puts
    // it back; a ridden bike is hidden, shadow too.
    #[test]
    fn a_build_places_hides_with_walls_and_hides_what_is_ridden() {
        let c = content();
        let objects = vec![
            Rc::new(placement(
                serde_json::json!({ "id": 1, "def": "wallCabinet", "x": 1, "z": 2, "rot": 0, "w": 2, "d": 1 }),
            )),
            Rc::new(placement(
                serde_json::json!({ "id": 2, "def": "diningChair", "x": 4, "z": 3, "rot": 1, "w": 1, "d": 1 }),
            )),
        ];
        let rooms = lot_rooms();
        let world = LotWorld {
            width: 8.0,
            depth: 40.0,
            storey_depth: Some(20.0),
            rooms: &rooms,
            walls: &[],
            objects: &objects,
        };
        let entry = |_: &str| None;
        let groups = plan(&world, &c, &entry, &Two);
        assert_eq!(
            groups.iter().map(|g| g.objects.clone()).collect::<Vec<_>>(),
            vec![vec![0], vec![1]]
        );
        let shape = Rc::new(ContactShape {
            min_x: -0.3,
            max_x: 0.3,
            min_z: -0.3,
            max_z: 0.3,
            alpha: vec![255; 32 * 32],
        });
        let templates = vec![
            Rc::new(TemplateInfo {
                height: 0.6,
                bottom: Some(1.2),
                ..Default::default()
            }),
            Rc::new(TemplateInfo {
                height: 0.9,
                contact: Some(shape),
                ..Default::default()
            }),
        ];
        let mut lot = LotObjects::new();
        lot.build(&world, &c, &entry, &Two, groups, templates, false, &|_| {
            Vec::new()
        });
        assert_eq!(lot.placed[0].wall_cut, Some(4));
        assert_eq!(lot.placed[0].bottom, 0.6 - 0.05);
        let chair = lot.matrix(2.0).unwrap();
        assert_eq!(chair, object_matrix(&objects[1], 0.0, 0.0, 0.0).0);
        let shadows = lot.shadows.clone().unwrap();
        assert!(shadows.atlas.is_some());
        // The cabinet draws no shadow; the chair's is its shape's rectangle under it.
        let row = |lot: &LotObjects, t: PopTarget| lot.motion.hooks.row(t.matrices, t.index);
        let s0 = row(&lot, lot.placed[0].shadow.unwrap());
        assert_eq!(&s0[..12], &[0.0; 12]);
        let s1 = row(&lot, lot.placed[1].shadow.unwrap());
        assert!((s1[13] - CONTACT_LIFT as f32).abs() < 1e-6);

        let cabinet = lot.matrix(1.0).unwrap();
        assert_eq!(
            lot.cut_wall_items(CUT::PosZ, false, 0.0, None),
            ShadowsMoved::Now
        );
        assert_eq!(&lot.matrix(1.0).unwrap()[..12], &[0.0; 12]);
        assert!(lot.wall_item_hidden(1.0));
        assert_eq!(
            lot.cut_wall_items(CUT::NegX, false, 0.0, None),
            ShadowsMoved::Now
        );
        assert_eq!(lot.matrix(1.0).unwrap(), cabinet);
        // With the storey above in view its wall stands, cut away or down, and it with it.
        assert_eq!(
            lot.cut_wall_items(CUT::PosZ, true, 1.0, None),
            ShadowsMoved::No
        );
        assert_eq!(lot.matrix(1.0).unwrap(), cabinet);

        assert_eq!(lot.hide_ridden(&[2.0]), ShadowsMoved::Now);
        assert_eq!(&lot.matrix(2.0).unwrap()[..12], &[0.0; 12]);
        assert_eq!(&row(&lot, lot.placed[1].shadow.unwrap())[..12], &[0.0; 12]);
        assert_eq!(lot.hide_ridden(&[]), ShadowsMoved::Now);
        assert_eq!(lot.matrix(2.0).unwrap(), chair);
        assert!(!lot.buffers().take_uploads().is_empty());
    }

    #[rustfmt::skip]
    const GOLDEN_ROOM: &str = "[0,1,0.7200000286102295,0.7599999904632568,0.6000000238418579,0.6000000238418579,0,1,0.7200000286102295,0.7599999904632568,0.6000000238418579,0.6000000238418579,0,1,0.7200000286102295,0.7599999904632568,1.399999976158142,1.399999976158142,0,1,0.7200000286102295,0.7599999904632568,1.399999976158142,1.399999976158142,0,1,0.7200000286102295,0.7200000286102295,0.6000000238418579,1.399999976158142,0,1,0.7200000286102295,0.7200000286102295,0.6000000238418579,1.399999976158142,0,1,0.7599999904632568,0.7599999904632568,0.6000000238418579,1.399999976158142,0,1,0.7599999904632568,0.7599999904632568,0.6000000238418579,1.399999976158142,0,0,0.7200000286102295,0.7599999904632568,0.6000000238418579,1.399999976158142,0,0,0.7200000286102295,0.7599999904632568,0.6000000238418579,1.399999976158142,0.050000011920928955,0.09999999403953552,0,0.7200000286102295,0.6499999761581421,0.6499999761581421,0.050000011920928955,0.09999999403953552,0,0.7200000286102295,0.6499999761581421,0.6499999761581421,0.050000011920928955,0.09999999403953552,0,0.7200000286102295,0.699999988079071,0.699999988079071,0.050000011920928955,0.09999999403953552,0,0.7200000286102295,0.699999988079071,0.699999988079071,0.050000011920928955,0.09999999403953552,0,0,0.6499999761581421,0.699999988079071,0.050000011920928955,0.09999999403953552,0,0,0.6499999761581421,0.699999988079071,0.050000011920928955,0.09999999403953552,0.7200000286102295,0.7200000286102295,0.6499999761581421,0.699999988079071,0.050000011920928955,0.09999999403953552,0.7200000286102295,0.7200000286102295,0.6499999761581421,0.699999988079071,0.09999999403953552,0.09999999403953552,0,0.7200000286102295,0.6499999761581421,0.699999988079071,0.09999999403953552,0.09999999403953552,0,0.7200000286102295,0.6499999761581421,0.699999988079071,0.050000011920928955,0.050000011920928955,0,0.7200000286102295,0.6499999761581421,0.699999988079071,0.050000011920928955,0.050000011920928955,0,0.7200000286102295,0.6499999761581421,0.699999988079071]";
}
