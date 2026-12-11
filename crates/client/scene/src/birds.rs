//! Garden birds about the viewed lot. Blue tits, chaffinches,
//! warblers, blackbirds and collared doves living in its trees, bushes and hedges (and the street's and the woods'
//! near it). Presentation only: nothing of them is in the simulation or the save.
//!
//! Engine-neutral: every number drawn (each part's matrix, 16 floats, translation at 12, 13, 14, in game
//! space) is here, written into per-species buffers; the engine (`BirdView`) builds each species'
//! model with its parts as meshes and draws them instanced from the buffers it is handed.
//!
//! Stored values are 32-bit, so the recorded goldens hold number for number: `f32` for a bird's flight curve, the
//! plants' perches, the seed and the pose last drawn; every matrix is rounded to 32 bits at each step it is stored.
//!
//! - Setting a habitat is two calls, `begin_habitat` (the synchronous part: the grids, the plants in range, the models
//!   asked for) and `finish_habitat` (the birds, once the models are built); a
//!   `begin` made stale by a later one finishes as nothing. `set_habitat` is both.
//! - The looks (`BirdLook`) are kept here, not by the view: `BirdView::build` makes one per species the first time (and
//!   again after a file that failed has come, `file_arrived`).
//! - No cost timer: the engine times `update` itself. No cache of a group's plants: they are found again for each
//!   habitat.
//! - A bird's partner is an index into the birds; a bird's plant is an index into the plants (-1: the lawn).

// Nested `if`s kept: the dice are drawn in their order.
#![allow(clippy::collapsible_if)]

mod behaviour;
mod drawing;
mod flight;
mod habitat;
mod species;

use flight::ease;
pub use habitat::{outdoor_plants, roof_ridge};
use species::{ALL_PARTS, BODY, FLIGHT, GAIT, HEAD, PARTS, SPECIES, TAIL, WING_L, WING_R};
pub use species::{BIRD_PARTS, BirdSpecies, bird_models};

use crate::math::{
    Mat4, compose, multiply, quat_yaw_pitch_roll, rotation_x, rotation_z, scaling,
    transform_normal, transform_point, translation,
};
use crate::nature::{BareTiles, PlantPlacement, ground_depth, wind_direction};
use client_base::content_index::Content;
use client_base::js;
use client_base::lens::{WALL_HEIGHT, angle_delta as turn};
use client_base::noise::{hash, lerp, mulberry32, smoothstep};
use client_base::protocol_town::PlotInfo;
use client_base::protocol_world::WorldStructure;
use client_base::render_types::{SeenBird, ViewRect, bird_activity};
use std::cell::Cell;
use std::f64::consts::PI;
use std::rc::Rc;

/// How much faster the birds' clock runs at each game speed: they keep to the game (still while it's paused) but don't
/// go frantic at super speed.
const RATE: [f64; 5] = [0.0, 1.0, 1.25, 1.5, 1.75];
/// Longest step of the birds' clock in a frame (s).
const MAX_STEP: f64 = 0.1;
/// Clearance kept over roofs and walls in flight (m), and round them (m).
const CLEAR: f64 = 0.7;
const CLEAR_SIDE: f64 = 0.45;
/// Height of the viewed house above its storeys' walls while its roof isn't known (m).
const ROOF_RISE: f64 = 3.4;
/// A flight shorter than this is a hop (m).
const HOP_MAX: f64 = 1.6;
/// The camera this close (m) scares a bird up.
const CAMERA_WARY: f64 = 1.8;
/// A resident higher than this (m: upstairs) doesn't scare the birds; nor one by a bird perched higher.
const THREAT_HEIGHT: f64 = 2.6;
const LOW_PERCH: f64 = 2.2;
/// Least change of a bird's pose that's drawn: its place (m), its turns (rad), puff and the spread of its wings.
const STILL_M: f64 = 0.0015;
const STILL_RAD: f64 = 0.004;
const STILL_SCALE: f64 = 0.002;

/// Where the birds live (`Birds::set_habitat`).
#[derive(Clone)]
pub struct BirdHabitat {
    pub world: Rc<WorldStructure>,
    pub view: Option<ViewRect>,
    /// The trees, bushes and hedges, in groups as their owners keep them (the viewed lot's garden, its things
    /// outdoors, the street's, the woods').
    pub plants: Rc<Vec<Vec<PlantPlacement>>>,
    /// Points along the viewed house's roof ridge (x, y, z each), where doves sit while the roof shows.
    pub ridge: Vec<f64>,
    /// Top of the viewed house's roof (m), if known.
    pub roof_top: Option<f64>,
    /// The top of another house's roof (m), as the street builds it (`HouseBuilder.roofTop`).
    pub house_top: Rc<dyn Fn(&PlotInfo) -> f64>,
    /// The hour now (birds new to the habitat start asleep at night).
    pub hour: f64,
}

/// The birds' preset knob (`QualitySettings.birds`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BirdQuality {
    /// Most birds about.
    pub count: f64,
    /// How far from the viewed lot (m) their home plants may be.
    pub range: f64,
}

/// What `Birds::update` needs of a frame.
#[derive(Clone, Debug, Default)]
pub struct BirdFrame {
    /// Real seconds since the last frame, and the game's speed (`PLAYBACK_RATE` index).
    pub dt: f64,
    pub speed: f64,
    pub hour: f64,
    /// The camera's position.
    pub camera: [f64; 3],
    /// Residents' heads (x, y, z each), how many, and which are drawn.
    pub residents: Vec<f32>,
    pub resident_count: usize,
    pub visible: Vec<u8>,
    /// Seed being scattered: where it lands (x, z) and the row of the resident throwing it, three each; how many.
    pub seed: Vec<f32>,
    pub seed_count: usize,
    /// Reduce motion.
    pub calm: bool,
    /// The viewed house's roof is drawn (doves may sit on its ridge).
    pub roof: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tree,
    Bush,
    Roof,
}

struct Plant {
    key: String,
    kind: Kind,
    conifer: bool,
    x: f64,
    y: f64,
    z: f64,
    /// Perch points at rest (x, y, z each, world) and each one's height in its model (for the wind's bend; 0: still).
    perches: Vec<f32>,
    heights: Vec<f32>,
    top: f64,
    radius: f64,
    /// Its perches deepest in the crown first, where its birds roost.
    roosts: Vec<usize>,
    /// Fixed by where it stands.
    seed: f64,
    /// The way the wind bends it (x, z per m of sway), and its sway now (m per m² of height) as of frame `swayed`.
    wind_x: f64,
    wind_z: f64,
    sway: Cell<f64>,
    swayed: Cell<i64>,
}

impl Plant {
    fn perch_count(&self) -> usize {
        self.perches.len() / 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Perch,
    Fly,
    Ground,
    Roost,
}

/// A bird's pose as written (`Bird::drawn`): what each part depends on.
mod pose {
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const Z: usize = 2;
    pub const YAW: usize = 3;
    pub const PITCH: usize = 4;
    pub const ROLL: usize = 5;
    pub const HY: usize = 6;
    pub const HP: usize = 7;
    pub const HR: usize = 8;
    pub const BOB: usize = 9;
    pub const TAIL: usize = 10;
    pub const PUFF: usize = 11;
    pub const SPREAD: usize = 12;
    pub const FLAP: usize = 13;
    pub const COUNT: usize = 14;
}

struct Bird {
    /// Fixed by its home plant's position and its place among the plant's birds.
    key: String,
    id: u32,
    /// Its species (index into `SPECIES`) and its species' look as drawn (the same index, if it has one), and its slot in the look's buffers.
    sp: usize,
    look: Option<usize>,
    slot: usize,
    size: f64,
    home: usize,
    partner: Option<usize>,
    /// The second of a pair: it follows its partner about.
    follower: bool,
    /// Its own hours (a little off its species'), and the perch of its home it roosts on.
    wake: f64,
    roost: f64,
    roost_perch: usize,
    state: State,
    /// A flight it couldn't take (a house in the way): it thinks again from then.
    retry_at: f64,
    /// The perch it's on or flying to (plant, perch index; -1: the lawn).
    plant: i64,
    perch: i64,
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    /// Where it turns to on its perch (NaN: not turning).
    turn_to: f64,
    pitch: f64,
    roll: f64,
    /// Head yaw, pitch, roll and bob (m forward), and where it's turning to.
    hy: f64,
    hp: f64,
    hr: f64,
    bob: f64,
    hy_to: f64,
    hp_to: f64,
    hr_to: f64,
    tail: f64,
    /// Wings: how far spread (0: shut), the beat (up +) and its phase.
    spread: f64,
    flap: f64,
    phase: f64,
    puff: f64,
    next_glance: f64,
    next_flick: f64,
    next_preen: f64,
    preen_until: f64,
    flick_at: f64,
    next_hop: f64,
    next_fly: f64,
    /// Sings until (birds' clock), as the world's sound says.
    sing_until: f64,
    /// Keeps off the lawn and low perches until.
    wary_until: f64,
    /// Flight: control points (p0, c1, c2, p1: x, y, z each), duration, time flown, bounds, its kind.
    path: [f32; 12],
    dur: f64,
    t: f64,
    bounds: f64,
    hop: bool,
    /// Ground: when it leaves, its next move, and the move under way (from, to, time, length).
    leave_at: f64,
    next_step: f64,
    step: [f32; 4],
    step_t: f64,
    step_dur: f64,
    steps: f64,
    peck: f64,
    /// Not yet moved: made before the frame's hour was known, it goes to its roost on the first frame if that says night.
    fresh: bool,
    /// Its pose as last written (`pose`; NaN: to be written whole).
    drawn: [f32; pose::COUNT],
}

impl Bird {
    /// What stands in a bird's place in the list while it is taken out to be moved: on no plant, no perch.
    fn placeholder() -> Bird {
        Bird {
            key: String::new(),
            id: 0,
            sp: 0,
            look: None,
            slot: 0,
            size: 1.0,
            home: 0,
            partner: None,
            follower: false,
            wake: 0.0,
            roost: 0.0,
            roost_perch: 0,
            state: State::Ground,
            retry_at: 0.0,
            plant: -2,
            perch: -2,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            turn_to: f64::NAN,
            pitch: 0.0,
            roll: 0.0,
            hy: 0.0,
            hp: 0.0,
            hr: 0.0,
            bob: 0.0,
            hy_to: 0.0,
            hp_to: 0.0,
            hr_to: 0.0,
            tail: 0.0,
            spread: 0.0,
            flap: 0.0,
            phase: 0.0,
            puff: 1.0,
            next_glance: 0.0,
            next_flick: 0.0,
            next_preen: 0.0,
            preen_until: -1.0,
            flick_at: -10.0,
            next_hop: 0.0,
            next_fly: 0.0,
            sing_until: -1.0,
            wary_until: -1.0,
            path: [0.0; 12],
            dur: 0.0,
            t: 0.0,
            bounds: 0.0,
            hop: false,
            leave_at: 0.0,
            next_step: 0.0,
            step: [0.0; 4],
            step_t: 0.0,
            step_dur: 0.0,
            steps: 0.0,
            peck: -1.0,
            fresh: false,
            drawn: [f32::NAN; pose::COUNT],
        }
    }
}

/// A species' model as drawn: whether it has meshes (none: its file failed, drawn as nothing until it comes), its
/// parts' buffers (`BIRD_PARTS` order: a matrix per bird, at its slot) and the nodes' pivots (model space).
#[derive(Clone, Debug, Default)]
pub struct BirdLook {
    pub drawn: bool,
    pub buffers: Vec<Vec<f32>>,
    pub pivots: Vec<[f64; 3]>,
    /// Feet to the body's middle (m, model) and the perched body's nose-up angle (rad), its length (m).
    pub centre: f64,
    pub pitch: f64,
    pub length: f64,
    pub capacity: usize,
    pub count: usize,
    /// The parts whose buffers were written this frame (bits by part).
    pub dirty: u32,
    pub failed: Option<Vec<String>>,
}

/// A bird's model entry: its size, the height of its body's middle when perched and its nose-up angle there (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BirdEntry {
    pub length: f64,
    pub perch_height: f64,
    pub pitch: f64,
}

/// What a plant model's entry says (manifest `habitat`; without one, a bush).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlantHabitat {
    Tree,
    Conifer,
    Bush,
    Hedge,
}

/// A plant's model: its perches (model space) and what they're on.
#[derive(Clone, Debug)]
pub struct PlantModel {
    /// The entry's own placement of its file's model space (`plant_space`).
    pub space: Mat4,
    pub perches: Vec<[f64; 3]>,
    pub habitat: Option<PlantHabitat>,
    /// A model fitted to a size (`fit`) is placed by its built geometry: its perches can't be.
    pub fitted: bool,
}

/// A plant's model space from its entry, in 32 bits.
pub fn plant_space(entry: &crate::model_entry::ModelEntryX) -> Mat4 {
    let mut m = [0.0; 16];
    crate::model_entry::entry_space(entry, &mut m);
    r32(&mut m);
    m
}

/// What the birds ask of the asset registry (the manifest's entries; `ModelEntry` has no `perches` yet).
pub trait BirdAssets {
    /// Whether the species' model (`model.bird.<id>`) is in the manifest.
    fn has_bird(&self, species: BirdSpecies) -> bool;
    /// The plant model of `key`, if the manifest has one (a model without perches is still `Some`).
    fn plant(&self, key: &str) -> Option<PlantModel>;
    /// The `vary` of the model of `key` (0: none); `None` if there is no such model (`outdoor_plants`).
    fn model_vary(&self, key: &str) -> Option<f64>;
}

/// A species' look from its model (`entry`) built with its parts (`BIRD_PARTS`) as moving parts: their nodes at rest
/// (model space, 16 floats each; a missing one at the origin). Its buffers come with birds.
pub fn bird_look(entry: &BirdEntry, rests: &[Option<Mat4>]) -> BirdLook {
    BirdLook {
        drawn: true,
        pivots: (0..PARTS)
            .map(|k| match rests.get(k).copied().flatten() {
                Some(r) => [r[12], r[13], r[14]],
                None => [0.0, 0.0, 0.0],
            })
            .collect(),
        centre: entry.perch_height,
        pitch: (entry.pitch * PI) / 180.0,
        length: entry.length,
        ..BirdLook::default()
    }
}

/// A species' look without its model (no file, or it failed: `failed`, built again when it comes).
pub fn no_bird_look(failed: Option<Vec<String>>) -> BirdLook {
    BirdLook {
        failed,
        ..BirdLook::default()
    }
}

/// What the birds ask of the engine that draws them. Each species' look is built once and kept
/// (here: `build`); its parts' meshes draw instanced, one instance per bird, from the buffers the birds' code writes
/// in place (`set_buffers`, `updated`). Nothing is called per frame with new arrays.
pub trait BirdView {
    /// The species' look (manifest key `key`): its model with the parts `BIRD_PARTS` as moving parts (each part's
    /// meshes hidden until it has birds), or one without meshes (`no_bird_look`) if it has none or its file failed.
    /// Asked once per species; again after a file that failed has come (the old one is then set aside).
    fn build(&mut self, species: BirdSpecies, key: &str) -> BirdLook;
    /// Disposes the looks set aside (built again since `file_arrived`).
    fn dispose_stale(&mut self);
    /// Shows or hides every look built: each only while it has birds (`counts[species] > 0`).
    fn show(&mut self, visible: bool, counts: [usize; 5]);
    /// `look` has new buffers (`buffers`, `capacity` matrices each) or draws a new count (`count`): its parts draw from
    /// them now, shown if `visible` and it has birds.
    fn set_buffers(&mut self, species: BirdSpecies, look: &BirdLook, visible: bool);
    /// Part `part`'s buffer of `look` was written (its first `count` matrices go up).
    fn updated(&mut self, species: BirdSpecies, look: &BirdLook, part: usize);
    /// How far the wind bends a plant standing at (`x`, `z`) now (`wind_sway_at`; 0 before the wind exists).
    fn sway(&self, x: f64, z: f64) -> f64;
    /// Disposes every look, built or set aside.
    fn dispose(&mut self);
}

/// `Math.fround` of a matrix: what a `Float32Array` keeps of it.
fn r32(m: &mut [f64]) {
    for v in m.iter_mut() {
        *v = *v as f32 as f64;
    }
}

/// An f64 triple's hypot as the codebase has it (`libm::hypot` nested).
fn hypot3(a: f64, b: f64, c: f64) -> f64 {
    libm::hypot(libm::hypot(a, b), c)
}

/// A number fixed by a place (to a tenth of a metre).
fn place_hash(x: f64, z: f64, salt: f64) -> f64 {
    hash(js::round(x * 10.0), js::round(z * 10.0), salt)
}

/// Randoms from a seed in 0..1.
fn seeded(seed: f64) -> client_base::noise::Mulberry32 {
    mulberry32((seed * 4294967296.0).floor())
}

/// Its pose value `a` differs from `b` by more than `still` (always, if it was never written: NaN).
fn changed(a: f32, b: f64, still: f64) -> bool {
    !((a as f64 - b).abs() <= still)
}

/// Makes a part's pose `m` turn about `p` (its translation part set so `p` stays put), then shifted `dz` forward.
fn about(m: &mut Mat4, p: [f64; 3], dz: f64) {
    let v = transform_normal(m, p[0], p[1], p[2]);
    m[12] = (p[0] - v[0]) as f32 as f64;
    m[13] = (p[1] - v[1]) as f32 as f64;
    m[14] = (p[2] - v[2] + dz) as f32 as f64;
}

/// A part's pose after the bird's placement (`base`), into its buffer at `o`.
fn put(pose: &Mat4, base: &Mat4, buffer: &mut [f32], o: usize) {
    let mut out = [0.0; 16];
    multiply(pose, base, &mut out);
    for k in 0..16 {
        buffer[o + k] = out[k] as f32;
    }
}

/// The rotation matrix (no scale, no translation) of a yaw, pitch and roll: its quaternion's
/// (`quat_yaw_pitch_roll`), each element kept in 32 bits.
fn rotation_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64, out: &mut Mat4) {
    compose(
        1.0,
        1.0,
        1.0,
        &quat_yaw_pitch_roll(yaw, pitch, roll),
        0.0,
        0.0,
        0.0,
        out,
    );
    r32(out);
}

/// What the birds did, for `debug()`: flights, hops, visits to the lawn and the roof, scares (by a resident, the
/// camera), and (debugging only) frames a bird in flight was inside a house's walls or roof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BirdStats {
    pub flights: u32,
    pub hops: u32,
    pub lawn: u32,
    pub roof: u32,
    pub scared_by: u32,
    pub scared_camera: u32,
    pub inside: u32,
}

/// A bird seen inside a house (`debug()`'s `inside`).
#[derive(Clone, Debug, PartialEq)]
pub struct InsideNote {
    pub species: &'static str,
    pub at: [f64; 3],
    pub top: f64,
    pub path: Vec<f64>,
    pub hop: bool,
}

/// One bird as `debug()` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugBird {
    pub id: u32,
    pub species: BirdSpecies,
    pub state: &'static str,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub home: String,
    pub drawn: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BirdDebug {
    pub stats: BirdStats,
    pub inside: Vec<InsideNote>,
    pub birds: Vec<DebugBird>,
}

/// Where `debug_fly` sends a bird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlyWhere {
    Plant,
    Ground,
    Roof,
    Home,
}

/// A habitat begun (`Birds::begin_habitat`), waiting for its models: `finish_habitat` makes the birds.
pub struct HabitatJob {
    ticket: u64,
    plants: Vec<Plant>,
}

pub struct Birds<V: BirdView, A: BirdAssets> {
    pub view: V,
    assets: A,
    /// `?debug`: the checks `debug()` reports (`inside`, `roof`) are made.
    debugging: bool,
    /// `Math.random`, or in fixed-step playback its own dice (`frameRandom`).
    dice: Box<dyn FnMut() -> f64>,
    birds: Vec<Bird>,
    plants: Vec<Plant>,
    /// The looks built, by species.
    looks: [Option<BirdLook>; 5],
    /// The looks drawing birds now (species).
    in_use: Vec<usize>,
    quality: BirdQuality,
    habitat: Option<Rc<BirdHabitat>>,
    bare: BareTiles,
    /// The town's ground tiles: 1 where no bird forages (paths, rooms, patios, furniture, houses).
    blocked: Vec<u8>,
    /// The houses: x0, z0, x1, z1 (their walls) and the roof's top (m) each.
    boxes: Vec<f32>,
    width: usize,
    depth: usize,
    clock: f64,
    frame: i64,
    /// Birds' seconds per real second now (`RATE`), and a slow-motion factor for checks (`?debug`'s `__birdTime`).
    rate: f64,
    pub time_scale: f64,
    hour: f64,
    /// How busy the birds are this frame (`bird_activity`).
    busy: f64,
    calm: bool,
    roof_on: bool,
    visible: bool,
    ticket: u64,
    /// Residents outdoors on the ground this frame (x, z each) and how many: they scare the birds near them.
    threats: Vec<f32>,
    threat_count: usize,
    /// This frame's seed (`BirdFrame::seed`).
    seed: Vec<f32>,
    seed_count: usize,
    /// Which perches of a plant are taken (`occupy`).
    taken: Vec<u8>,
    stats: BirdStats,
    debug_inside: Vec<InsideNote>,
    seen: Vec<SeenBird>,
    /// The camera (`BirdFrame::camera`).
    eye: [f64; 3],
}

impl<V: BirdView, A: BirdAssets> Birds<V, A> {
    pub fn new(view: V, assets: A, debugging: bool, dice: Box<dyn FnMut() -> f64>) -> Self {
        Birds {
            view,
            assets,
            debugging,
            dice,
            birds: Vec::new(),
            plants: Vec::new(),
            looks: Default::default(),
            in_use: Vec::new(),
            quality: BirdQuality::default(),
            habitat: None,
            bare: BareTiles::new(),
            blocked: Vec::new(),
            boxes: Vec::new(),
            width: 0,
            depth: 0,
            clock: 0.0,
            frame: 0,
            rate: 1.0,
            time_scale: 1.0,
            hour: 12.0,
            busy: 1.0,
            calm: false,
            roof_on: false,
            visible: true,
            ticket: 0,
            threats: Vec::new(),
            threat_count: 0,
            seed: Vec::new(),
            seed_count: 0,
            taken: vec![0; 32],
            stats: BirdStats::default(),
            debug_inside: Vec::new(),
            seen: Vec::new(),
            eye: [0.0; 3],
        }
    }

    fn rnd(&mut self) -> f64 {
        (self.dice)()
    }

    /// A number in `[a, b]` from the dice.
    fn between(&mut self, [a, b]: [f64; 2]) -> f64 {
        a + self.rnd() * (b - a)
    }

    /// Fixed-step playback: the birds' clock back to 0, re-seeding the flock in place so runs start alike.
    pub fn restart_clock(&mut self) {
        self.clock = 0.0;
        self.frame = 0;
        self.stats = BirdStats::default();
        self.debug_inside.clear();
        self.taken.fill(0);
        if let Some(habitat) = self.habitat.as_ref() {
            self.hour = habitat.hour;
        }
        self.busy = bird_activity(self.hour);
        self.birds.clear();
        if self.plants.is_empty() {
            return;
        }
        let plants = std::mem::take(&mut self.plants);
        let usable: [bool; 5] = std::array::from_fn(|i| {
            self.assets.has_bird(SPECIES[i].id) && self.looks[i].as_ref().is_some_and(|l| l.drawn)
        });
        let view = self.habitat.as_ref().and_then(|h| h.view.clone());
        let birds = self.populate(&plants, &usable, view.as_ref());
        self.plants = plants;
        self.birds = birds;
        self.assign_slots(&usable);
    }

    /// The preset's birds. Returns the habitat begun again for it, if there is one (`finish_habitat` it).
    pub fn set_quality(&mut self, quality: BirdQuality) -> Option<HabitatJob> {
        self.quality = quality;
        self.habitat.clone().map(|h| self.begin_habitat(h))
    }

    /// Hidden while the basement is in view (the garden is dug away) or behind the overview.
    pub fn set_visible(&mut self, visible: bool) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        let counts = std::array::from_fn(|i| self.looks[i].as_ref().map_or(0, |l| l.count));
        self.view.show(visible, counts);
    }

    /// A model file that had failed has come: a bird model built without it is built again (the habitat begun again,
    /// if any look was set aside and there is one: `finish_habitat` it).
    pub fn file_arrived(&mut self, url: &str) -> Option<HabitatJob> {
        let mut any = false;
        for look in self.looks.iter_mut() {
            if look.as_ref().is_some_and(|l| {
                l.failed
                    .as_ref()
                    .is_some_and(|f| f.iter().any(|u| u == url))
            }) {
                *look = None;
                any = true;
            }
        }
        if any {
            self.habitat.clone().map(|h| self.begin_habitat(h))
        } else {
            None
        }
    }

    /// Where the birds live now: `begin_habitat` and `finish_habitat`.
    pub fn set_habitat(&mut self, habitat: BirdHabitat) {
        let job = self.begin_habitat(Rc::new(habitat));
        self.finish_habitat(job);
    }

    /// The synchronous start of `setHabitat`: the grids, the plants within range, the species' looks asked for.
    pub fn begin_habitat(&mut self, habitat: Rc<BirdHabitat>) -> HabitatJob {
        self.ticket += 1;
        let ticket = self.ticket;
        self.hour = habitat.hour;
        self.grids(&habitat);
        let plants = if self.quality.count > 0.0 {
            self.gather(&habitat)
        } else {
            Vec::new()
        };
        // The species there may be (those with a model, once it's built).
        for sp in &SPECIES {
            let i = sp.id as usize;
            if !plants.is_empty() && self.assets.has_bird(sp.id) && self.looks[i].is_none() {
                self.looks[i] = Some(self.view.build(sp.id, &sp.id.model_key()));
            }
        }
        self.habitat = Some(habitat);
        HabitatJob { ticket, plants }
    }

    /// The rest of `setHabitat`: the plants get their birds again; a bird whose home is still there carries on as it
    /// was. Nothing if a later `begin_habitat` made this one stale.
    pub fn finish_habitat(&mut self, job: HabitatJob) {
        if job.ticket != self.ticket {
            return;
        }
        let plants = job.plants;
        let usable: [bool; 5] = std::array::from_fn(|i| {
            !plants.is_empty()
                && self.assets.has_bird(SPECIES[i].id)
                && self.looks[i].as_ref().is_some_and(|l| l.drawn)
        });
        let view = self.habitat.as_ref().and_then(|h| h.view.clone());
        let birds = self.populate(&plants, &usable, view.as_ref());
        self.plants = plants;
        self.birds = birds;
        self.assign_slots(&usable);
        // (Built without its file and since built again: nothing draws the old one now.)
        self.view.dispose_stale();
    }

    /// The birds as the world's sound hears them: where each is, and whether it may sing (perched, awake).
    pub fn heard(&mut self) -> &[SeenBird] {
        let n = self.birds.len();
        self.seen.resize(
            n,
            SeenBird {
                id: 0.0,
                song: String::new(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                perched: false,
                distance: 0.0,
            },
        );
        let eye = self.eye;
        for i in 0..n {
            let b = &self.birds[i];
            let s = &mut self.seen[i];
            s.id = b.id as f64;
            s.song.clear();
            s.song.push_str(SPECIES[b.sp].song);
            s.x = b.x;
            s.y = b.y + 0.1;
            s.z = b.z;
            s.perched = self.visible && b.state == State::Perch && b.preen_until < self.clock;
            s.distance = hypot3(b.x - eye[0], b.y - eye[1], b.z - eye[2]);
        }
        &self.seen
    }

    /// Bird `id` sings for `seconds`: it lifts its head and holds still meanwhile.
    pub fn sings(&mut self, id: u32, seconds: f64) {
        let (rate, clock) = (self.rate, self.clock);
        if let Some(b) = self.birds.iter_mut().find(|x| x.id == id) {
            b.sing_until = clock + seconds * rate;
        }
    }

    /// `?debug`'s `__birds()`: each bird's species, state and place.
    pub fn debug(&self) -> BirdDebug {
        let round2 = |v: f64| js::round(v * 100.0) / 100.0;
        BirdDebug {
            stats: self.stats,
            inside: self.debug_inside.clone(),
            birds: self
                .birds
                .iter()
                .map(|b| DebugBird {
                    id: b.id,
                    species: SPECIES[b.sp].id,
                    state: match b.state {
                        State::Fly if b.hop => "hop",
                        State::Fly => "fly",
                        State::Perch => "perch",
                        State::Ground => "ground",
                        State::Roost => "roost",
                    },
                    x: round2(b.x),
                    y: round2(b.y),
                    z: round2(b.z),
                    home: self
                        .plants
                        .get(b.home)
                        .map_or(String::new(), |p| p.key.clone()),
                    drawn: self.visible && b.look.is_some(),
                })
                .collect(),
        }
    }

    /// `?debug`'s `__birdFly(id, where)`: sends a bird off now (to another plant, the lawn or the roof), for checks.
    pub fn debug_fly(&mut self, id: u32, to: FlyWhere) -> bool {
        let Some(i) = self.birds.iter().position(|x| x.id == id) else {
            return false;
        };
        if self.birds[i].state == State::Fly {
            return false;
        }
        let mut b = std::mem::replace(&mut self.birds[i], Bird::placeholder());
        match to {
            FlyWhere::Ground => {
                if let Some(spot) = self.lawn_spot(&b, b.home as i64) {
                    self.fly_down(&mut b, spot[0], spot[1], 1.0);
                }
            }
            FlyWhere::Roof => {
                if let Some(roof) = self.plants.iter().position(|p| p.kind == Kind::Roof) {
                    let n = self.plants[roof].perch_count() as f64;
                    let perch = (self.rnd() * n).floor() as i64;
                    self.fly_to(&mut b, roof as i64, perch, 1.0);
                }
            }
            FlyWhere::Home => self.fly_home(&mut b),
            FlyWhere::Plant => self.fly_off(&mut b, true),
        }
        let flying = b.state == State::Fly;
        self.birds[i] = b;
        flying
    }

    /// Moves the birds a frame on; true if any was drawn anew (the snapshot is recorded again).
    pub fn update(&mut self, f: &BirdFrame) -> bool {
        if self.birds.is_empty() {
            return false;
        }
        let at = f.speed as i64;
        self.rate = (if (0..RATE.len() as i64).contains(&at) {
            RATE[at as usize]
        } else {
            RATE[RATE.len() - 1]
        }) * self.time_scale;
        let dt = MAX_STEP.min(f.dt * self.rate);
        self.clock += dt;
        self.frame += 1;
        self.hour = f.hour;
        self.busy = bird_activity(f.hour);
        self.calm = f.calm;
        self.eye = f.camera;
        self.roof_on = f.roof;
        self.seed.clear();
        self.seed.extend_from_slice(&f.seed);
        self.seed_count = f.seed_count;
        self.find_threats(f);
        let mut moved = false;
        for i in 0..self.birds.len() {
            let mut b = std::mem::replace(&mut self.birds[i], Bird::placeholder());
            if b.fresh {
                b.fresh = false;
                if !self.awake(&b) && b.state == State::Perch {
                    b.state = State::Roost;
                    b.plant = b.home as i64;
                    b.perch = b.roost_perch as i64;
                }
            }
            if dt > 0.0 {
                self.think(&mut b);
            }
            if b.state == State::Perch || b.state == State::Roost {
                self.sit(&mut b, dt);
            } else if b.state == State::Fly {
                self.fly(&mut b, dt);
            } else {
                self.forage(&mut b, dt);
            }
            if self.visible && self.write(&mut b) {
                moved = true;
            }
            self.birds[i] = b;
        }
        for k in 0..self.in_use.len() {
            let si = self.in_use[k];
            let Some(look) = self.looks[si].as_mut() else {
                continue;
            };
            let dirty = look.dirty;
            if dirty == 0 {
                continue;
            }
            look.dirty = 0;
            for part in 0..PARTS {
                if dirty & (1 << part) != 0 {
                    self.view.updated(SPECIES[si].id, look, part);
                }
            }
        }
        moved
    }

    /// The world is gone (`Renderer.clear`): no birds until the next habitat.
    pub fn clear(&mut self) {
        self.ticket += 1;
        self.habitat = None;
        self.birds.clear();
        self.plants.clear();
        for si in std::mem::take(&mut self.in_use) {
            self.size(si, 0);
        }
    }

    pub fn dispose(&mut self) {
        self.ticket += 1;
        self.view.dispose();
        self.in_use.clear();
        self.birds.clear();
        self.plants.clear();
    }
}

#[cfg(test)]
mod tests;
