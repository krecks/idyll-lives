//! Garden birds about the viewed lot: a port of web/src/render/shared/birds.ts (S-09). Blue tits, chaffinches,
//! warblers, blackbirds and collared doves living in its trees, bushes and hedges (and the street's and the woods'
//! near it). Presentation only: nothing of them is in the simulation or the save.
//! Holds code ported from Babylon.js 9.30 (Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and
//! notice are in crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt).
//!
//! Engine-neutral, as the TS: every number drawn (each part's matrix, 16 floats, translation at 12, 13, 14, in game
//! space) is here, written into per-species buffers; the engine (`BirdView`: R-18's `movers`) builds each species'
//! model with its parts as meshes and draws them instanced from the buffers it is handed.
//!
//! The port keeps the TS's 32-bit stores: a `Float32Array` of the TS is `f32` here (a bird's flight curve, the
//! plants' perches, the seed, the pose last drawn), every matrix is rounded to 32 bits at each step the TS stored it.
//!
//! Differences from the TS (the shape, not the behaviour):
//! - `setHabitat` is two calls, `begin_habitat` (the synchronous part: the grids, the plants in range, the models
//!   asked for) and `finish_habitat` (the birds, once the models are built), as the TS's `await` between them; a
//!   `begin` made stale by a later one finishes as nothing (the TS's `ticket`). `set_habitat` is both.
//! - The looks (`BirdLook`) are kept here, not by the view: `BirdView::build` makes one per species the first time (and
//!   again after a file that failed has come, `file_arrived`).
//! - No cost timer (`debug().ms`): the engine times `update` itself. No `groups` cache of a group's plants (a
//!   `WeakMap` by array identity): the plants are found again for each habitat.
//! - A bird's partner is an index into the birds; a bird's plant is an index into the plants (-1: the lawn).

// The port keeps the TS's nested `if`s (the dice are drawn in their order).
#![allow(clippy::collapsible_if)]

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

/// The five species, in the order of `SPECIES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BirdSpecies {
    BlueTit,
    Chaffinch,
    Warbler,
    Blackbird,
    CollaredDove,
}

impl BirdSpecies {
    pub const ALL: [BirdSpecies; 5] = [
        BirdSpecies::BlueTit,
        BirdSpecies::Chaffinch,
        BirdSpecies::Warbler,
        BirdSpecies::Blackbird,
        BirdSpecies::CollaredDove,
    ];

    /// The TS's id (`'blueTit'`), also the end of its model key.
    pub fn id(self) -> &'static str {
        [
            "blueTit",
            "chaffinch",
            "warbler",
            "blackbird",
            "collaredDove",
        ][self as usize]
    }

    /// Its model's manifest key (`model.bird.<id>`).
    pub fn model_key(self) -> String {
        format!("model.bird.{}", self.id())
    }
}

/// The model's nodes, in the order of the parts drawn.
pub const BIRD_PARTS: [&str; 5] = ["body", "head", "tail", "wing.L", "wing.R"];
const PARTS: usize = 5;
const BODY: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
const WING_L: usize = 3;
const WING_R: usize = 4;
const ALL_PARTS: u32 = (1 << PARTS) - 1;

/// How a kind of flight goes: the curve's lift (m) out of the start (plus per metre flown) and into the end (to the
/// lawn, to a perch), and its bounds.
struct Flight {
    lift: [f64; 2],
    land: [f64; 2],
    /// Metres a bound (0: none), how far it rises and falls (m), and the beat's phase above which it flaps (cos).
    bound: f64,
    bound_amp: f64,
    flaps_above: f64,
    /// Glides on held wings now and then.
    glides: bool,
}

/// `bounding`: flap bursts with shut wings between; `direct`: low and straight, short glides; `steady`: even flapping with glides.
const FLIGHT: [Flight; 3] = [
    Flight {
        lift: [0.5, 0.1],
        land: [0.8, 0.25],
        bound: 2.2,
        bound_amp: 0.16,
        flaps_above: -0.1,
        glides: false,
    },
    Flight {
        lift: [0.3, 0.03],
        land: [0.35, 0.15],
        bound: 3.5,
        bound_amp: 0.06,
        flaps_above: -0.6,
        glides: false,
    },
    Flight {
        lift: [0.8, 0.12],
        land: [1.2, 0.4],
        bound: 0.0,
        bound_amp: 0.0,
        flaps_above: 0.0,
        glides: true,
    },
];
const BOUNDING: usize = 0;
const DIRECT: usize = 1;
const STEADY: usize = 2;

/// How a species gets about on the lawn.
struct Gait {
    /// How far from its plant's edge it comes down (m, up to).
    reach: f64,
    /// A move: so many hops or paces (fewest, and up to how many more), each so long (m) and taking so long (s); its
    /// hops' height (m; a walk: none, the head bobs).
    steps: [f64; 2],
    stride: f64,
    pace: f64,
    lift: f64,
    bobs: bool,
    /// The head while moving (pitch), and the pause after a move (s).
    head_pitch: f64,
    pause: [f64; 2],
    /// Share of its turns that are pecks, and the most pecks at once.
    pecks: f64,
    peck_max: f64,
    /// Stands tall and cocks its head to listen (a blackbird).
    listens: bool,
}

const GAIT: [Gait; 3] = [
    Gait {
        reach: 3.5,
        steps: [1.0, 3.0],
        stride: 0.11,
        pace: 0.15,
        lift: 0.035,
        bobs: false,
        head_pitch: 0.1,
        pause: [0.3, 1.5],
        pecks: 0.45,
        peck_max: 3.0,
        listens: false,
    },
    Gait {
        reach: 3.5,
        steps: [4.0, 6.0],
        stride: 0.13,
        pace: 0.09,
        lift: 0.015,
        bobs: false,
        head_pitch: -0.1,
        pause: [0.8, 2.5],
        pecks: 0.45,
        peck_max: 3.0,
        listens: true,
    },
    Gait {
        reach: 5.0,
        steps: [3.0, 5.0],
        stride: 0.09,
        pace: 0.32,
        lift: 0.0,
        bobs: true,
        head_pitch: 0.1,
        pause: [0.3, 1.5],
        pecks: 0.55,
        peck_max: 4.0,
        listens: false,
    },
];
const HOP: usize = 0;
const RUN: usize = 1;
const WALK: usize = 2;

/// How a species looks and behaves. Times in the birds' seconds, distances in metres, angles in radians.
struct Species {
    id: BirdSpecies,
    /// Its song (`audio/kinds.ts` `SPECIES` name).
    song: &'static str,
    /// Drawn this much larger than life.
    show: f64,
    flight: usize,
    /// Cruising speed (m/s) and wingbeats a second.
    speed: f64,
    flap_hz: f64,
    /// Seconds between glances, and how fast the head snaps round (1/s); whether it cocks its head.
    glance: [f64; 2],
    snap: f64,
    cock: bool,
    /// Seconds between tail flicks (None: none, but as it lands), how far the tail flicks up and how long it's held there (s).
    flick: Option<[f64; 2]>,
    flick_amp: f64,
    flick_hold: f64,
    preen: [f64; 2],
    /// Seconds between hops within its plant and between flights away, at the busiest time of day.
    hop: [f64; 2],
    fly: [f64; 2],
    /// Share of its flights that go down to the lawn, and how long it stays there.
    ground: f64,
    ground_stay: [f64; 2],
    gait: usize,
    /// Share of its flights to the roof ridge.
    roof: f64,
    /// How close (m) a resident may come before it flies up (on the lawn; 0.6 of that perched low).
    wary: f64,
    /// Hours it wakes and goes to roost.
    wake: f64,
    roost: f64,
    /// Lives in pairs (the second follows the first about).
    pair: bool,
    /// Where in its plant it likes to sit: 0 low, 1 the top.
    height: f64,
    /// Where it lives: weights in broadleaved trees, conifers and bushes.
    habitat: [f64; 3],
}

static SPECIES: [Species; 5] = [
    Species {
        id: BirdSpecies::BlueTit,
        song: "tit",
        show: 1.6,
        flight: BOUNDING,
        speed: 5.5,
        flap_hz: 15.0,
        glance: [0.25, 1.0],
        snap: 40.0,
        cock: true,
        flick: Some([1.0, 3.0]),
        flick_amp: 0.35,
        flick_hold: 0.12,
        preen: [20.0, 50.0],
        hop: [1.5, 5.0],
        fly: [12.0, 35.0],
        ground: 0.0,
        ground_stay: [0.0, 0.0],
        gait: HOP,
        roof: 0.0,
        wary: 2.5,
        wake: 5.2,
        roost: 20.4,
        pair: false,
        height: 0.6,
        habitat: [3.0, 2.0, 2.0],
    },
    Species {
        id: BirdSpecies::Chaffinch,
        song: "finch",
        show: 1.5,
        flight: BOUNDING,
        speed: 6.5,
        flap_hz: 13.0,
        glance: [0.4, 1.6],
        snap: 30.0,
        cock: true,
        flick: Some([2.0, 6.0]),
        flick_amp: 0.25,
        flick_hold: 0.12,
        preen: [25.0, 60.0],
        hop: [3.0, 9.0],
        fly: [15.0, 45.0],
        ground: 0.45,
        ground_stay: [10.0, 40.0],
        gait: HOP,
        roof: 0.0,
        wary: 3.0,
        wake: 5.1,
        roost: 20.5,
        pair: false,
        height: 0.5,
        habitat: [3.0, 2.0, 1.5],
    },
    Species {
        id: BirdSpecies::Warbler,
        song: "warbler",
        show: 1.6,
        flight: BOUNDING,
        speed: 5.0,
        flap_hz: 15.0,
        glance: [0.2, 0.8],
        snap: 40.0,
        cock: true,
        flick: Some([1.0, 3.0]),
        flick_amp: 0.3,
        flick_hold: 0.12,
        preen: [20.0, 40.0],
        hop: [0.8, 3.0],
        fly: [10.0, 30.0],
        ground: 0.0,
        ground_stay: [0.0, 0.0],
        gait: HOP,
        roof: 0.0,
        wary: 2.5,
        wake: 5.1,
        roost: 20.5,
        pair: false,
        height: 0.45,
        habitat: [2.0, 0.5, 2.5],
    },
    Species {
        id: BirdSpecies::Blackbird,
        song: "blackbird",
        show: 1.35,
        flight: DIRECT,
        speed: 7.0,
        flap_hz: 11.0,
        glance: [0.6, 2.2],
        snap: 22.0,
        cock: false,
        flick: Some([3.0, 8.0]),
        flick_amp: 0.5,
        flick_hold: 0.35,
        preen: [30.0, 80.0],
        hop: [6.0, 15.0],
        fly: [15.0, 40.0],
        ground: 0.65,
        ground_stay: [15.0, 60.0],
        gait: RUN,
        roof: 0.0,
        wary: 3.5,
        wake: 4.9,
        roost: 21.0,
        pair: false,
        height: 0.25,
        habitat: [1.5, 1.0, 3.0],
    },
    Species {
        id: BirdSpecies::CollaredDove,
        song: "dove",
        show: 1.25,
        flight: STEADY,
        speed: 9.0,
        flap_hz: 7.0,
        glance: [1.5, 5.0],
        snap: 8.0,
        cock: false,
        flick: None,
        flick_amp: 0.15,
        flick_hold: 0.12,
        preen: [40.0, 120.0],
        hop: [15.0, 40.0],
        fly: [30.0, 90.0],
        ground: 0.4,
        ground_stay: [20.0, 70.0],
        gait: WALK,
        roof: 0.35,
        wary: 4.0,
        wake: 5.6,
        roost: 20.1,
        pair: true,
        height: 0.85,
        habitat: [2.0, 1.5, 0.2],
    },
];

/// The birds' model keys (`model.bird.<species>`): fetched with the house.
pub fn bird_models() -> Vec<String> {
    SPECIES.iter().map(|sp| sp.id.model_key()).collect()
}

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

/// `entrySpace(entry)` as the TS keeps it, in 32 bits.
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

/// What the birds ask of the engine that draws them (R-18's `movers`). Each species' look is built once and kept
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

/// The rotation matrix of a yaw, pitch and roll: its quaternion's (`quat_yaw_pitch_roll`), as the original
/// `Matrix.RotationYawPitchRollToRef` makes it.
fn rotation_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64, out: &mut Mat4) {
    let q = quat_yaw_pitch_roll(yaw, pitch, roll);
    let xx = q[0] * q[0];
    let yy = q[1] * q[1];
    let zz = q[2] * q[2];
    let xy = q[0] * q[1];
    let zw = q[2] * q[3];
    let zx = q[2] * q[0];
    let yw = q[1] * q[3];
    let yz = q[1] * q[2];
    let xw = q[0] * q[3];
    out[0] = 1.0 - 2.0 * (yy + zz);
    out[1] = 2.0 * (xy + zw);
    out[2] = 2.0 * (zx - yw);
    out[3] = 0.0;
    out[4] = 2.0 * (xy - zw);
    out[5] = 1.0 - 2.0 * (zz + xx);
    out[6] = 2.0 * (yz + xw);
    out[7] = 0.0;
    out[8] = 2.0 * (zx + yw);
    out[9] = 2.0 * (yz - xw);
    out[10] = 1.0 - 2.0 * (yy + xx);
    out[11] = 0.0;
    out[12] = 0.0;
    out[13] = 0.0;
    out[14] = 0.0;
    out[15] = 1.0;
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

    /// Fixed-step playback: the birds' clock back to 0.
    pub fn restart_clock(&mut self) {
        self.clock = 0.0;
        self.frame = 0;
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

    // ---- habitat ------------------------------------------------------------------------------

    /// The plants within range of the view with perches, and the roof ridge.
    fn gather(&self, h: &BirdHabitat) -> Vec<Plant> {
        let range = self.quality.range;
        let mut plants = Vec::new();
        if let Some(view) = &h.view {
            for group in h.plants.iter() {
                for p in group {
                    let dx = f64::max(f64::max(view.x - p.x, 0.0), p.x - (view.x + view.w));
                    let dz = f64::max(f64::max(view.z - p.z, 0.0), p.z - (view.z + view.d));
                    if dx * dx + dz * dz > range * range {
                        continue;
                    }
                    if let Some(plant) = self.plant_of(p) {
                        plants.push(plant);
                    }
                }
            }
        }
        if h.ridge.len() >= 3 {
            let perches: Vec<f32> = h.ridge.iter().map(|&v| v as f32).collect();
            let n = perches.len() / 3;
            let mid = n / 2;
            plants.push(Plant {
                key: "roof".into(),
                kind: Kind::Roof,
                conifer: false,
                x: perches[mid * 3] as f64,
                y: 0.0,
                z: perches[mid * 3 + 2] as f64,
                heights: vec![0.0; n],
                top: perches[1] as f64,
                radius: 0.0,
                roosts: vec![mid],
                seed: place_hash(perches[0] as f64, perches[2] as f64, 7.0),
                wind_x: 0.0,
                wind_z: 0.0,
                sway: Cell::new(0.0),
                swayed: Cell::new(-1),
                perches,
            });
        }
        plants
    }

    /// Each plant's birds (nearest the lot first, so a smaller preset keeps the birds nearest: always the same ones),
    /// of the species `usable` says.
    fn populate(
        &mut self,
        plants: &[Plant],
        usable: &[bool; 5],
        view: Option<&ViewRect>,
    ) -> Vec<Bird> {
        let mut old: std::collections::HashMap<String, Bird> = std::mem::take(&mut self.birds)
            .into_iter()
            .map(|b| (b.key.clone(), b))
            .collect();
        let mut birds: Vec<Bird> = Vec::new();
        let (cx, cz) = view.map_or((0.0, 0.0), |v| (v.x + v.w / 2.0, v.z + v.d / 2.0));
        let mut order: Vec<usize> = (0..plants.len())
            .filter(|&i| plants[i].kind != Kind::Roof)
            .collect();
        let far = |i: usize| (plants[i].x - cx).powi(2) + (plants[i].z - cz).powi(2);
        order.sort_by(|&a, &b| {
            (far(a) - far(b))
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let count = self.quality.count;
        for i in order {
            if birds.len() as f64 >= count {
                break;
            }
            let plant = &plants[i];
            let mut r = seeded(plant.seed);
            // A big tree two or three, a small one one or two; a bush or a stretch of hedge now and then.
            let n = if plant.kind == Kind::Tree {
                if plant.top > 6.0 {
                    2.0 + (r.next() * 2.0).floor()
                } else {
                    1.0 + (r.next() * 2.0).floor()
                }
            } else if r.next() < (if plant.top > 1.2 { 0.25 } else { 0.12 }) {
                1.0
            } else {
                0.0
            };
            let mut roosting = 0;
            let mut roost_of = || {
                let k = plant.roosts[roosting % plant.roosts.len()];
                roosting += 1;
                k
            };
            let mut k = 0.0;
            while k < n && (birds.len() as f64) < count {
                let roll = r.next();
                let Some(sp) = self.pick_species(plant, roll, usable) else {
                    break;
                };
                let key = format!(
                    "{},{},{}",
                    js::number_to_string(js::round(plant.x * 10.0)),
                    js::number_to_string(js::round(plant.z * 10.0)),
                    js::number_to_string(k)
                );
                let prior = old.remove(&key);
                let roost_perch = roost_of();
                let first = self.make_bird(prior, key.clone(), sp, i, plants, roost_perch);
                birds.push(first);
                let first_at = birds.len() - 1;
                if SPECIES[sp].pair && (birds.len() as f64) < count {
                    let mate_key = format!("{key}m");
                    let prior = old.remove(&mate_key);
                    let roost_perch = roost_of();
                    let mut mate = self.make_bird(prior, mate_key, sp, i, plants, roost_perch);
                    mate.partner = Some(first_at);
                    mate.follower = true;
                    birds.push(mate);
                    birds[first_at].partner = Some(birds.len() - 1);
                }
                k += 1.0;
            }
        }
        birds
    }

    /// Each species' buffers, sized to its birds, and each bird's slot in them (written whole next frame).
    fn assign_slots(&mut self, usable: &[bool; 5]) {
        let mut in_use = Vec::new();
        for si in 0..SPECIES.len() {
            let drawn = usable[si];
            let mut slot = 0;
            for b in self.birds.iter_mut() {
                if b.sp != si {
                    continue;
                }
                b.look = drawn.then_some(si);
                b.slot = slot;
                slot += 1;
                // (Its slot may have held another bird, its wings spread: every part written anew.)
                b.drawn.fill(f32::NAN);
            }
            if drawn {
                in_use.push(si);
                self.size(si, slot);
            }
        }
        // Species no longer about.
        for si in std::mem::take(&mut self.in_use) {
            if !in_use.contains(&si) {
                self.size(si, 0);
            }
        }
        self.in_use = in_use;
    }

    /// The town's lawn mask per ground tile (the landscape's lawn, less the patios and round the houses), and the houses as boxes.
    fn grids(&mut self, h: &BirdHabitat) {
        let world = &*h.world;
        let w = world.width as usize;
        let d = ground_depth(world) as usize;
        self.width = w;
        self.depth = d;
        let mut blocked = vec![0u8; w * d];
        // Where no lawn grows (paved, fields, indoors, under furniture, the patios).
        let bare = self.bare.bare_tiles(world, None);
        for (i, &b) in bare.iter().enumerate().take(w * d) {
            if b != 0 {
                blocked[i] = 1;
            }
        }
        let mut fill = |x0: f64, z0: f64, x1: f64, z1: f64| {
            let mut z = f64::max(0.0, z0.floor());
            while z < f64::min(d as f64, z1.ceil()) {
                let mut x = f64::max(0.0, x0.floor());
                while x < f64::min(w as f64, x1.ceil()) {
                    blocked[z as usize * w + x as usize] = 1;
                    x += 1.0;
                }
                z += 1.0;
            }
        };
        // Houses: their walls up to their roofs' tops (the viewed one's roof as built, if known).
        let mut boxes: Vec<f64> = Vec::new();
        for p in &world.plots {
            let Some([x0, z0, x1, z1]) = p.house else {
                continue;
            };
            let viewed = h.view.as_ref().is_some_and(|v| p.x == v.x && p.z == v.z);
            let top = match h.roof_top {
                Some(top) if viewed => top,
                _ => (h.house_top)(p),
            };
            boxes.extend([x0, z0, x1, z1, top]);
            fill(x0 - 0.3, z0 - 0.3, x1 + 0.3, z1 + 0.3);
        }
        // The viewed house as it is now (rooms built past its box).
        if let Some(view) = &h.view {
            let (mut x0, mut z0, mut x1, mut z1) = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            let mut z = view.z;
            while z < f64::min(d as f64, view.z + view.d) {
                let mut x = view.x;
                while x < f64::min(w as f64, view.x + view.w) {
                    // (An index past the rooms is a room, as `undefined !== 0`.)
                    let at = z * w as f64 + x;
                    if !(at >= 0.0 && world.rooms.get(at as usize) == Some(&0)) {
                        (x0, z0, x1, z1) = (x0.min(x), z0.min(z), x1.max(x + 1.0), z1.max(z + 1.0));
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            if x1 > x0 {
                boxes.extend([
                    x0,
                    z0,
                    x1,
                    z1,
                    h.roof_top
                        .unwrap_or(world.storeys.unwrap_or(1.0) * WALL_HEIGHT + ROOF_RISE),
                ]);
            }
        }
        self.blocked = blocked;
        self.boxes = boxes.into_iter().map(|v| v as f32).collect();
    }

    /// Whether a bird may stand on the ground here (lawn in the town, clear of everything).
    fn lawn(&self, x: f64, z: f64) -> bool {
        for k in 0..5 {
            // The point and four round it, a bird's reach away.
            let tx = (x + if k == 0 {
                0.0
            } else if k % 2 == 1 {
                0.18
            } else {
                -0.18
            })
            .floor();
            let tz = (z + if k == 0 {
                0.0
            } else if k < 3 {
                0.18
            } else {
                -0.18
            })
            .floor();
            if tx < 0.0
                || tz < 0.0
                || tx >= self.width as f64
                || tz >= self.depth as f64
                || self.blocked[tz as usize * self.width + tx as usize] != 0
            {
                return false;
            }
        }
        true
    }

    /// The top of the house a point is in (m; 0 in the open), its walls widened by `margin` (m) but for the houses
    /// `except` says (bit per box: one a flight starts or ends right by).
    fn top_at(&self, x: f64, z: f64, margin: f64, except: u32) -> f64 {
        let b = &self.boxes;
        let mut top = 0.0;
        let (mut i, mut k) = (0, 0u32);
        while i < b.len() {
            let m = if except & 1u32.wrapping_shl(k) != 0 {
                0.0
            } else {
                margin
            };
            if x > b[i] as f64 - m
                && x < b[i + 2] as f64 + m
                && z > b[i + 1] as f64 - m
                && z < b[i + 3] as f64 + m
                && b[i + 4] as f64 > top
            {
                top = b[i + 4] as f64;
            }
            i += 5;
            k += 1;
        }
        top
    }

    /// The houses (bits, as `top_at`'s `except`) within `margin` of a point.
    fn houses_by(&self, x: f64, z: f64, margin: f64) -> u32 {
        let b = &self.boxes;
        let mut bits = 0;
        let (mut i, mut k) = (0, 0u32);
        while i < b.len() && k < 31 {
            if x > b[i] as f64 - margin
                && x < b[i + 2] as f64 + margin
                && z > b[i + 1] as f64 - margin
                && z < b[i + 3] as f64 + margin
            {
                bits |= 1 << k;
            }
            i += 5;
            k += 1;
        }
        bits
    }

    /// A placed plant's perches in the world, if its model has any.
    fn plant_of(&self, p: &PlantPlacement) -> Option<Plant> {
        let entry = self.assets.plant(&p.key)?;
        if entry.perches.is_empty() || entry.fitted {
            return None;
        }
        let n = entry.perches.len();
        let mut perches = vec![0.0f32; n * 3];
        let mut heights = vec![0.0f32; n];
        let (c, s) = (libm::cos(p.yaw), libm::sin(p.yaw));
        let mut top: f64 = 0.0;
        let mut radius: f64 = 0.0;
        let mut depth = Vec::with_capacity(n);
        for (i, &[x, y, z]) in entry.perches.iter().enumerate() {
            let m = transform_point(&entry.space, x, y, z);
            let (lx, ly, lz) = (m[0] * p.sx, m[1] * p.sy, m[2] * p.sz);
            perches[i * 3] = (p.x + lx * c + lz * s) as f32;
            perches[i * 3 + 1] = (p.y + ly) as f32;
            perches[i * 3 + 2] = (p.z - lx * s + lz * c) as f32;
            // (As the shader: nothing below the model's ground bends.)
            heights[i] = f64::max(0.0, m[1]) as f32;
            top = top.max(ly);
            let out = libm::hypot(lx, lz);
            radius = radius.max(out);
            // Roost deep in the crown, well up.
            depth.push(out - ly * 0.3);
        }
        let mut roosts: Vec<usize> = (0..n).collect();
        roosts.sort_by(|&a, &b| {
            (depth[a] - depth[b])
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let [wx, wz] = wind_direction(p.yaw, p.sx, p.sz);
        let tree = matches!(
            entry.habitat,
            Some(PlantHabitat::Tree | PlantHabitat::Conifer)
        );
        Some(Plant {
            key: p.key.clone(),
            kind: if tree { Kind::Tree } else { Kind::Bush },
            conifer: entry.habitat == Some(PlantHabitat::Conifer),
            x: p.x,
            y: p.y,
            z: p.z,
            perches,
            heights,
            top,
            radius,
            roosts,
            seed: place_hash(p.x, p.z, f64::from(0xb1du32)),
            wind_x: wx,
            wind_z: wz,
            sway: Cell::new(0.0),
            swayed: Cell::new(-1),
        })
    }

    fn pick_species(&self, plant: &Plant, roll: f64, usable: &[bool; 5]) -> Option<usize> {
        let h = if plant.kind == Kind::Bush {
            2
        } else if plant.conifer {
            1
        } else {
            0
        };
        let mut sum = 0.0;
        for i in 0..SPECIES.len() {
            if usable[i] {
                sum += SPECIES[i].habitat[h];
            }
        }
        let mut at = roll * sum;
        for i in 0..SPECIES.len() {
            if !usable[i] {
                continue;
            }
            at -= SPECIES[i].habitat[h];
            if at <= 0.0 {
                return Some(i);
            }
        }
        None
    }

    fn make_bird(
        &mut self,
        old: Option<Bird>,
        key: String,
        sp_i: usize,
        home: usize,
        plants: &[Plant],
        roost_perch: usize,
    ) -> Bird {
        let sp = &SPECIES[sp_i];
        let mut id: u32 = 7;
        for c in key.bytes() {
            id = id.wrapping_mul(31).wrapping_add(c as u32);
        }
        // Its own randoms (the plant's only choose how many live there, and which).
        let mut r = seeded(id as f64 / 4294967296.0);
        let size = sp.show * (0.95 + r.next() * 0.1);
        let wake = sp.wake + (r.next() - 0.5) * 0.5;
        let roost = sp.roost + (r.next() - 0.5) * 0.5;
        if let Some(mut old) = old.filter(|o| o.sp == sp_i) {
            // Carries on where it is: on the same plant if that's still there (found by where it stands), else home.
            old.home = home;
            old.roost_perch = roost_perch;
            if old.plant >= 0 || old.state == State::Fly {
                let was = self.plant_at(old.plant);
                let same = was.and_then(|was| {
                    plants.iter().position(|p| {
                        p.kind == was.kind
                            && (p.x - was.x).abs() < 0.05
                            && (p.z - was.z).abs() < 0.05
                    })
                });
                old.plant = same.unwrap_or(home) as i64;
                let last = plants[old.plant as usize].perch_count() as i64 - 1;
                old.perch = (if old.perch < 0 { 0 } else { old.perch }).min(last);
                if same.is_none() {
                    old.perch = if old.state == State::Roost {
                        roost_perch as i64
                    } else {
                        Self::perch_for(self.clock, &old, &plants[home], &mut self.dice) as i64
                    };
                }
                if old.state == State::Fly && same.is_none() {
                    old.state = State::Perch;
                }
                if old.state == State::Ground {
                    old.state = State::Perch;
                }
            } else if !self.lawn(old.x, old.z) {
                old.plant = home as i64;
                old.perch = Self::perch_for(self.clock, &old, &plants[home], &mut self.dice) as i64;
                old.state = State::Perch;
            }
            old.partner = None;
            old.follower = false;
            return old;
        }
        let plant = &plants[home];
        let yaw = r.next() * PI * 2.0;
        let next_flick = r.next() * 3.0;
        let next_preen = sp.preen[0] + r.next() * (sp.preen[1] - sp.preen[0]);
        let next_hop = sp.hop[0] + r.next() * (sp.hop[1] - sp.hop[0]);
        let next_fly = sp.fly[0] + r.next() * (sp.fly[1] - sp.fly[0]);
        let mut b = Bird {
            key,
            id,
            sp: sp_i,
            look: None,
            slot: 0,
            size,
            home,
            partner: None,
            follower: false,
            wake,
            roost,
            roost_perch,
            state: State::Perch,
            retry_at: 0.0,
            plant: home as i64,
            perch: 0,
            x: plant.x,
            y: plant.y,
            z: plant.z,
            yaw,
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
            next_flick,
            next_preen,
            preen_until: -1.0,
            flick_at: -10.0,
            next_hop,
            next_fly,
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
            fresh: true,
            drawn: [f32::NAN; pose::COUNT],
        };
        // Asleep on its roost when the game starts at night.
        let asleep = !self.awake(&b);
        b.perch = if asleep {
            roost_perch as i64
        } else {
            Self::perch_for(self.clock, &b, plant, &mut || r.next()) as i64
        };
        if asleep {
            b.state = State::Roost;
        }
        let at = self.perch_point(plant, b.perch as usize);
        (b.x, b.y, b.z) = (at[0] as f64, at[1] as f64, at[2] as f64);
        b
    }

    // ---- behaviour ----------------------------------------------------------------------------

    fn awake(&self, b: &Bird) -> bool {
        self.hour >= b.wake && self.hour < b.roost
    }

    fn plant_at(&self, i: i64) -> Option<&Plant> {
        usize::try_from(i).ok().and_then(|i| self.plants.get(i))
    }

    /// Decides what a bird does next.
    fn think(&mut self, b: &mut Bird) {
        let now = self.clock;
        if b.state == State::Roost {
            if self.awake(b) {
                b.state = State::Perch;
                // Wakes with a shake and a preen.
                b.preen_until = now + 1.5 + self.rnd() * 2.0;
                b.next_fly = now + self.between(SPECIES[b.sp].fly) * 0.5;
            }
            return;
        }
        if b.state == State::Fly || now < b.retry_at {
            return;
        }
        let (home, roost_perch) = (b.home as i64, b.roost_perch as i64);
        // Dusk: home to roost; with home out of reach, where it sits, or in the nearest plant.
        if !self.awake(b) {
            if b.state == State::Perch && b.plant == home && b.perch == roost_perch {
                b.state = State::Roost;
            } else if !self.fly_to(b, home, roost_perch, 0.8) {
                let near = self.nearest_plant(b);
                if b.state == State::Perch {
                    b.state = State::Roost;
                } else if near != b.home {
                    let perch = Self::perch_for(self.clock, b, &self.plants[near], &mut self.dice);
                    self.fly_to(b, near as i64, perch as i64, 0.8);
                }
            }
            return;
        }
        if self.scared(b) {
            return;
        }
        // Someone else on the roof ridge's perch when the roof goes: off it.
        if b.state == State::Perch
            && self.plant_at(b.plant).is_some_and(|p| p.kind == Kind::Roof)
            && !self.roof_on
        {
            let (x, z) = (b.x, b.z);
            self.fly_away(b, x, z);
            return;
        }
        if self.calm {
            // Calm: whoever's on the lawn goes home, slowly; nobody else flies about.
            if b.state == State::Ground && now >= b.leave_at {
                let perch = Self::perch_for(self.clock, b, &self.plants[b.home], &mut self.dice);
                self.fly_to(b, home, perch as i64, 0.6);
            }
            return;
        }
        if b.state == State::Ground {
            self.on_lawn(b, now);
        } else {
            self.perched(b, now);
        }
    }

    /// The partner a dove's mate follows about (not while that one's in the air).
    fn leader(&self, b: &Bird) -> Option<usize> {
        match b.partner {
            Some(p) if b.follower && self.birds[p].state != State::Fly => Some(p),
            _ => None,
        }
    }

    /// On the lawn: home when its time's up (or soon after its partner left).
    fn on_lawn(&mut self, b: &mut Bird, now: f64) {
        let mate = self.leader(b);
        // While seed is thrown close by, it stays; nearby on the lawn, it goes over to it rather than home.
        let seed = self.seed_near(b, 12.0);
        if let Some(k) = seed {
            if (self.seed[k * 3] as f64 - b.x).powi(2) + (self.seed[k * 3 + 1] as f64 - b.z).powi(2)
                < 2.5 * 2.5
            {
                b.leave_at = b.leave_at.max(now + 2.0 + self.rnd() * 4.0);
                return;
            }
        }
        if mate.is_some_and(|m| self.birds[m].state != State::Ground) {
            b.leave_at = b.leave_at.min(now + 0.5 + self.rnd());
        }
        if now < b.leave_at {
            return;
        }
        if let Some(k) = seed {
            if self.fly_to_seed(b, k) {
                return;
            }
        }
        match mate.map(|m| (self.birds[m].plant, self.birds[m].perch)) {
            Some((plant, perch)) if plant >= 0 => {
                let near = self.near_perch(plant as usize, perch as usize, b);
                self.fly_to(b, plant, near as i64, 1.0);
            }
            _ => self.fly_home(b),
        }
    }

    /// Perched: now and then off somewhere (after its partner), a hop to the next twig, a turn.
    fn perched(&mut self, b: &mut Bird, now: f64) {
        if b.sing_until > now || b.preen_until > now {
            return;
        }
        let sp = &SPECIES[b.sp];
        let mate = self.leader(b);
        if let Some(m) = mate {
            let (mplant, mstate) = (self.birds[m].plant, self.birds[m].state);
            if (mplant != b.plant || mstate == State::Ground) && b.next_fly > now + 1.5 {
                b.next_fly = now + 0.4 + self.rnd() * 1.2;
            }
        }
        // Seed thrown nearby: down to it before long, a few at a time.
        let seed = self.seed_near(b, 25.0);
        if seed.is_some() && b.next_fly > now + 8.0 {
            b.next_fly = now + 0.5 + self.rnd() * 7.0;
        }
        if now >= b.next_fly {
            b.next_fly = now + self.between(sp.fly) / (0.4 + self.busy);
            if let Some(k) = seed {
                if self.fly_to_seed(b, k) {
                    return;
                }
            }
            match mate {
                Some(m) => self.follow_mate(b, m),
                None => self.fly_off(b, false),
            }
            return;
        }
        if now < b.next_hop {
            return;
        }
        b.next_hop = now + self.between(sp.hop) / (0.5 + self.busy * 0.5);
        let plant = b.plant;
        let (last, roof) = match self.plant_at(plant) {
            Some(p) => (p.perch_count() as f64 - 1.0, p.kind == Kind::Roof),
            None => return,
        };
        if roof {
            // Along the ridge a little, or a turn.
            let step = if self.rnd() < 0.5 { -1.0 } else { 1.0 };
            let perch = f64::max(0.0, f64::min(last, b.perch as f64 + step));
            self.fly_to(b, plant, perch as i64, 1.0);
            return;
        }
        let next = self.near_perch(plant as usize, b.perch as usize, b);
        if next as i64 != b.perch {
            self.fly_to(b, plant, next as i64, 1.0);
        } else {
            // A turn on the spot, in a flick (`sit`).
            let side = if self.rnd() < 0.5 { -1.0 } else { 1.0 };
            b.turn_to = b.yaw + side * (0.6 + self.rnd() * 1.6);
        }
    }

    /// After its partner: down beside it on the lawn, or to a perch near its.
    fn follow_mate(&mut self, b: &mut Bird, m: usize) {
        let (state, x, z, plant, perch) = {
            let mate = &self.birds[m];
            (mate.state, mate.x, mate.z, mate.plant, mate.perch)
        };
        if state == State::Ground {
            let a = self.rnd() * PI * 2.0;
            let r = 0.4 + self.rnd() * 0.5;
            self.fly_down(b, x + libm::cos(a) * r, z + libm::sin(a) * r, 0.7);
        } else {
            let near = self.near_perch(plant as usize, perch as usize, b);
            self.fly_to(b, plant, near as i64, 1.0);
        }
    }

    /// The residents outdoors on the ground (not upstairs, not indoors behind the walls), once a frame.
    fn find_threats(&mut self, f: &BirdFrame) {
        if self.threats.len() < f.resident_count * 2 {
            self.threats = vec![0.0; f.resident_count * 2];
        }
        let mut n = 0;
        for i in 0..f.resident_count {
            if f.visible[i] == 0 || self.feeding(i) {
                continue;
            }
            let hx = f.residents[i * 3] as f64;
            let hz = f.residents[i * 3 + 2] as f64;
            if f.residents[i * 3 + 1] as f64 > THREAT_HEIGHT || self.top_at(hx, hz, 0.0, 0) > 0.0 {
                continue;
            }
            self.threats[n * 2] = hx as f32;
            self.threats[n * 2 + 1] = hz as f32;
            n += 1;
        }
        self.threat_count = n;
    }

    /// Whether resident row `i` is throwing seed now (not a threat).
    fn feeding(&self, i: usize) -> bool {
        (0..self.seed_count).any(|k| self.seed[k * 3 + 2] as f64 == i as f64)
    }

    /// The seed nearest a bird within `range` m (its index in `seed`), None for none; only for the ground birds, not when wary.
    fn seed_near(&self, b: &Bird, range: f64) -> Option<usize> {
        if SPECIES[b.sp].ground <= 0.0 || b.wary_until > self.clock {
            return None;
        }
        let mut pick = None;
        let mut best = range * range;
        for k in 0..self.seed_count {
            let d = (self.seed[k * 3] as f64 - b.x).powi(2)
                + (self.seed[k * 3 + 1] as f64 - b.z).powi(2);
            if d < best {
                (best, pick) = (d, Some(k));
            }
        }
        pick
    }

    /// Down to the seed (`seed[k]`): a spot of lawn round where it lands. False if there's none.
    fn fly_to_seed(&mut self, b: &mut Bird, k: usize) -> bool {
        let sx = self.seed[k * 3] as f64;
        let sz = self.seed[k * 3 + 1] as f64;
        for _ in 0..12 {
            let a = self.rnd() * PI * 2.0;
            let r = 0.35 + self.rnd() * 1.0;
            let x = sx + libm::cos(a) * r;
            let z = sz + libm::sin(a) * r;
            if !self.lawn(x, z) {
                continue;
            }
            self.fly_down(b, x, z, 1.0);
            return b.state == State::Fly;
        }
        false
    }

    /// A resident or the camera close: up into the nearest plant away from them. True if it fled.
    fn scared(&mut self, b: &mut Bird) -> bool {
        if self.calm && b.state != State::Ground {
            return false;
        }
        let sp = &SPECIES[b.sp];
        let mut threat: Option<usize> = None;
        if b.state == State::Ground || b.y < LOW_PERCH {
            let reach = if b.state == State::Ground {
                sp.wary
            } else {
                sp.wary * 0.6
            };
            let t = &self.threats;
            for k in 0..self.threat_count {
                if (t[k * 2] as f64 - b.x).powi(2) + (t[k * 2 + 1] as f64 - b.z).powi(2)
                    < reach * reach
                {
                    threat = Some(k);
                }
            }
        }
        let c = self.eye;
        let camera = (c[0] - b.x).powi(2) + (c[1] - b.y).powi(2) + (c[2] - b.z).powi(2)
            < CAMERA_WARY * CAMERA_WARY;
        if threat.is_none() && !camera {
            return false;
        }
        if threat.is_some() {
            self.stats.scared_by += 1;
        } else {
            self.stats.scared_camera += 1;
        }
        b.wary_until = self.clock + 20.0 + self.rnd() * 40.0;
        if let Some(k) = threat {
            let (tx, tz) = (self.threats[k * 2] as f64, self.threats[k * 2 + 1] as f64);
            self.fly_away(b, tx, tz);
        } else {
            self.fly_away(b, c[0], c[2]);
        }
        true
    }

    /// Off to somewhere else: another plant, the lawn or the roof (by species and the time of day).
    fn fly_off(&mut self, b: &mut Bird, plant_only: bool) {
        let sp = &SPECIES[b.sp];
        let wary = b.wary_until > self.clock;
        let roll = if plant_only { 0.5 } else { self.rnd() };
        let (home, at) = (b.home as i64, b.plant);
        if !wary && !plant_only && sp.ground > 0.0 && roll < sp.ground {
            let spot = match self.lawn_spot(b, home) {
                Some(spot) => Some(spot),
                None => self.lawn_spot(b, at),
            };
            if let Some(spot) = spot {
                self.fly_down(b, spot[0], spot[1], 1.0);
                return;
            }
        }
        if !plant_only && sp.roof > 0.0 && self.roof_on && roll > 1.0 - sp.roof {
            if let Some(roof) = self.plants.iter().position(|p| p.kind == Kind::Roof) {
                if libm::hypot(self.plants[roof].x - b.x, self.plants[roof].z - b.z) < 25.0 {
                    let perch = (self.rnd() * self.plants[roof].perch_count() as f64).floor();
                    self.fly_to(b, roof as i64, perch as i64, 1.0);
                    return;
                }
            }
        }
        // Another plant nearby (mostly back home when away), not too near nor far.
        let from = self.plant_at(at).unwrap_or(&self.plants[b.home]);
        let (fx, fz) = (from.x, from.z);
        if at != home && !plant_only && self.rnd() < 0.55 {
            let perch = Self::perch_for(self.clock, b, &self.plants[b.home], &mut self.dice);
            self.fly_to(b, home, perch as i64, 1.0);
            return;
        }
        let mut pick: Option<usize> = None;
        let mut best = f64::NEG_INFINITY;
        for i in 0..self.plants.len() {
            let p = &self.plants[i];
            if i as i64 == at || p.kind == Kind::Roof {
                continue;
            }
            if p.kind == Kind::Bush && sp.height > 0.7 {
                continue;
            }
            let d = libm::hypot(p.x - fx, p.z - fz);
            if d > 30.0 {
                continue;
            }
            let h = &self.plants[b.home];
            let away = libm::hypot(p.x - h.x, p.z - h.z);
            let u = (self.dice)();
            let score = -(d - 8.0).abs() + u * 8.0 - away * 0.25;
            if score > best {
                (best, pick) = (score, Some(i));
            }
        }
        if let Some(pick) = pick {
            let perch = Self::perch_for(self.clock, b, &self.plants[pick], &mut self.dice);
            self.fly_to(b, pick as i64, perch as i64, 1.0);
        }
    }

    /// Home from the lawn (or the nearest plant to it, if home is far).
    fn fly_home(&mut self, b: &mut Bird) {
        let home = &self.plants[b.home];
        let pick = if libm::hypot(home.x - b.x, home.z - b.z) > 10.0 {
            self.nearest_plant(b)
        } else {
            b.home
        };
        let perch = Self::perch_for(self.clock, b, &self.plants[pick], &mut self.dice);
        self.fly_to(b, pick as i64, perch as i64, 1.0);
    }

    /// Up and away from a threat at (tx, tz): the nearest plant at least 4 m from it, well up.
    fn fly_away(&mut self, b: &mut Bird, tx: f64, tz: f64) {
        let mut pick: Option<usize> = None;
        let mut best = f64::INFINITY;
        for (i, p) in self.plants.iter().enumerate() {
            if p.kind == Kind::Roof && !self.roof_on {
                continue;
            }
            if libm::hypot(p.x - tx, p.z - tz) < 4.0 + p.radius || p.top < 1.5 {
                continue;
            }
            let d = libm::hypot(p.x - b.x, p.z - b.z) - if i == b.home { 2.0 } else { 0.0 };
            if d < best {
                (best, pick) = (d, Some(i));
            }
        }
        let pick = pick.unwrap_or(b.home);
        // The highest perch there.
        let mut perch = 0;
        for k in 0..self.plants[pick].perch_count() {
            let u = (self.dice)();
            let p = &self.plants[pick].perches;
            if p[k * 3 + 1] as f64 > p[perch * 3 + 1] as f64 - u * 0.6 {
                perch = k;
            }
        }
        self.fly_to(b, pick as i64, perch as i64, 1.15);
    }

    /// The plant nearest a bird (its home if there's none).
    fn nearest_plant(&self, b: &Bird) -> usize {
        let mut pick = b.home;
        let mut best = f64::INFINITY;
        for (i, p) in self.plants.iter().enumerate() {
            if p.kind == Kind::Roof {
                continue;
            }
            let d = libm::hypot(p.x - b.x, p.z - b.z);
            if d < best {
                (best, pick) = (d, i);
            }
        }
        pick
    }

    /// A perch of `plant` this bird likes (by its species' height; off low perches while wary); `r` the dice.
    fn perch_for(clock: f64, b: &Bird, plant: &Plant, r: &mut dyn FnMut() -> f64) -> usize {
        let n = plant.perch_count();
        let mut pick = 0;
        let mut best = f64::NEG_INFINITY;
        let wary = b.wary_until > clock;
        for k in 0..n {
            let h = if plant.top > 0.0 {
                (plant.perches[k * 3 + 1] as f64 - plant.y) / plant.top
            } else {
                0.0
            };
            let score = -(h - if wary { 1.0 } else { SPECIES[b.sp].height }).abs() + r() * 0.5;
            if score > best {
                (best, pick) = (score, k);
            }
        }
        pick
    }

    /// A free perch of plant `at` near `perch` (within a hop), or `perch` itself.
    fn near_perch(&mut self, at: usize, perch: usize, b: &Bird) -> usize {
        let n = self.plants[at].perch_count();
        self.occupy(at, n, b);
        let mut pick = perch;
        let mut best = f64::INFINITY;
        for k in 0..n {
            if k == perch || self.taken[k] != 0 {
                continue;
            }
            let u = (self.dice)();
            let p = &self.plants[at].perches;
            let (px, py, pz) = (
                p[perch * 3] as f64,
                p[perch * 3 + 1] as f64,
                p[perch * 3 + 2] as f64,
            );
            let d = hypot3(
                p[k * 3] as f64 - px,
                (p[k * 3 + 1] as f64 - py) * 1.5,
                p[k * 3 + 2] as f64 - pz,
            );
            let score = d + u * 0.6;
            if d < HOP_MAX && score < best {
                (best, pick) = (score, k);
            }
        }
        pick
    }

    /// Which of plant `at`'s `n` perches another bird than `b` sits on or is flying to (1 each). (`b` is out of the
    /// list while it moves, a stand-in on no plant in its place.)
    fn occupy(&mut self, at: usize, n: usize, _b: &Bird) {
        if self.taken.len() < n {
            self.taken = vec![0; n];
        }
        self.taken[..n].fill(0);
        for o in &self.birds {
            if o.plant == at as i64 && o.state != State::Ground && o.perch >= 0 {
                self.taken[o.perch as usize] = 1;
            }
        }
    }

    /// A spot on the lawn near plant `plant`, clear of people.
    fn lawn_spot(&mut self, b: &Bird, plant: i64) -> Option<[f64; 2]> {
        let (px, pz, radius) = {
            let p = self.plant_at(plant)?;
            (p.x, p.z, p.radius)
        };
        for _ in 0..10 {
            let a = self.rnd() * PI * 2.0;
            let r = radius + 0.6 + self.rnd() * GAIT[SPECIES[b.sp].gait].reach;
            let x = px + libm::cos(a) * r;
            let z = pz + libm::sin(a) * r;
            if self.lawn(x, z) {
                return Some([x, z]);
            }
        }
        None
    }

    /// Where a perch is now, bent with its branch by the wind (each plant's sway found once a frame).
    fn perch_point(&self, plant: &Plant, perch: usize) -> [f32; 3] {
        if plant.swayed.get() != self.frame {
            plant.swayed.set(self.frame);
            plant
                .sway
                .set(if plant.wind_x != 0.0 || plant.wind_z != 0.0 {
                    self.view.sway(plant.x, plant.z)
                } else {
                    0.0
                });
        }
        let p = &plant.perches;
        let h = plant.heights[perch] as f64;
        let bend = plant.sway.get() * h * h;
        [
            (p[perch * 3] as f64 + bend * plant.wind_x) as f32,
            p[perch * 3 + 1],
            (p[perch * 3 + 2] as f64 + bend * plant.wind_z) as f32,
        ]
    }

    /// Sets off for `perch` of `plant` (speed: times the species' cruise); false if it can't (then it waits a moment
    /// before deciding again).
    fn fly_to(&mut self, b: &mut Bird, plant: i64, perch: i64, speed: f64) -> bool {
        let Some(target) = self.plant_at(plant) else {
            return false;
        };
        let at = self.perch_point(target, perch as usize);
        let home = plant == b.home as i64;
        if !self.plan(
            b,
            at[0] as f64,
            at[1] as f64,
            at[2] as f64,
            speed,
            false,
            home,
        ) {
            b.retry_at = self.clock + 1.0 + self.rnd() * 1.5;
            return false;
        }
        b.plant = plant;
        b.perch = perch;
        true
    }

    /// Sets off down to the lawn at (x, z).
    fn fly_down(&mut self, b: &mut Bird, x: f64, z: f64, speed: f64) {
        if !self.lawn(x, z) {
            return;
        }
        // (The town's ground is level, at 0.)
        if !self.plan(b, x, 0.0, z, speed, true, false) {
            return;
        }
        b.plant = -1;
        b.perch = -1;
    }

    /// The flight's curve from where the bird is to (x, y, z): out and up, then in to land, lifted over any house in the
    /// way. False (it stays) if the end is inside one.
    fn plan(
        &mut self,
        b: &mut Bird,
        x: f64,
        y: f64,
        z: f64,
        speed: f64,
        down: bool,
        home: bool,
    ) -> bool {
        let sp = &SPECIES[b.sp];
        let d = libm::hypot(x - b.x, z - b.z);
        // (Nothing further than the next garden or two, but home.)
        if d > 40.0 && !home {
            return false;
        }
        // Never to a spot inside a house (its roof ridge is on it).
        if self.top_at(x, z, 0.0, 0) > y + 0.2 {
            return false;
        }
        let hop = d < HOP_MAX && (y - b.y).abs() < 1.2;
        let (ux, uz) = if d > 1e-3 {
            ((x - b.x) / d, (z - b.z) / d)
        } else {
            (libm::sin(b.yaw), libm::cos(b.yaw))
        };
        let style = &FLIGHT[sp.flight];
        let lift0 = if hop {
            0.08 + d * 0.25
        } else {
            style.lift[0] + d * style.lift[1]
        };
        let lift1 = if hop {
            lift0
        } else {
            style.land[if down { 0 } else { 1 }]
        };
        let mut p = [0.0f32; 12];
        p[0] = b.x as f32;
        p[1] = b.y as f32;
        p[2] = b.z as f32;
        p[3] = (b.x + ux * d * 0.3) as f32;
        p[4] = (b.y + lift0) as f32;
        p[5] = (b.z + uz * d * 0.3) as f32;
        p[6] = (x - ux * d * 0.3) as f32;
        p[7] = (y + lift1) as f32;
        p[8] = (z - uz * d * 0.3) as f32;
        p[9] = x as f32;
        p[10] = y as f32;
        p[11] = z as f32;
        // Up over the houses: where the curve dips under a roof (with room to spare), both middle points rise. A house
        // it leaves or lands by (a shrub by its wall, its ridge) is kept to its walls.
        let by =
            self.houses_by(b.x, b.z, CLEAR_SIDE + 0.6) | self.houses_by(x, z, CLEAR_SIDE + 0.6);
        let mut raised = 0.0;
        for _ in 0..4 {
            let mut raise: f64 = 0.0;
            for k in 1..16 {
                let s = k as f64 / 16.0;
                let at = bezier(&p, s);
                let need = self.top_at(at[0] as f64, at[2] as f64, CLEAR_SIDE, by);
                if need <= 0.0 {
                    continue;
                }
                let w = 3.0 * s * (1.0 - s);
                if (at[1] as f64) < need + CLEAR {
                    raise = raise.max((need + CLEAR - at[1] as f64) / f64::max(0.2, w));
                }
            }
            if raise <= 0.0 {
                break;
            }
            p[4] = (p[4] as f64 + raise) as f32;
            p[7] = (p[7] as f64 + raise) as f32;
            raised += raise;
        }
        // Not straight up a wall and over: somewhere else instead (birds go round, or not at all).
        if raised > f64::max(4.0, d * 0.6) {
            return false;
        }
        b.path = p;
        let length = arc(&b.path);
        let v = (if hop { 2.2 } else { sp.speed }) * speed * if self.calm { 0.6 } else { 1.0 };
        b.dur = if hop {
            0.22 + d * 0.16
        } else {
            length / v + 0.35
        };
        b.t = 0.0;
        b.hop = hop;
        // A bound every couple of metres (bounding; a blackbird's shallower ones).
        b.bounds = if style.bound != 0.0 && !hop {
            f64::max(1.0, js::round(length / style.bound))
        } else {
            0.0
        };
        b.state = State::Fly;
        b.turn_to = f64::NAN;
        if hop {
            self.stats.hops += 1;
        } else {
            self.stats.flights += 1;
        }
        if down {
            self.stats.lawn += 1;
        } else if self.debugging && self.top_at(x, z, 0.0, 0) > 0.0 {
            self.stats.roof += 1;
        }
        b.sing_until = -1.0;
        b.preen_until = -1.0;
        true
    }

    /// In flight: along the curve, wings beating, banking, landing.
    fn fly(&mut self, b: &mut Bird, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let sp = &SPECIES[b.sp];
        let style = &FLIGHT[sp.flight];
        b.t = b.dur.min(b.t + dt);
        let tau = b.t / b.dur;
        // Quick away, slowing to land.
        let s = 0.35 * tau + 0.65 * tau * tau * (3.0 - 2.0 * tau);
        // The end moves with its branch.
        if let Some(plant) = self.plant_at(b.plant) {
            let at = self.perch_point(plant, b.perch as usize);
            b.path[9] = at[0];
            b.path[10] = at[1];
            b.path[11] = at[2];
        }
        let at = bezier(&b.path, s);
        // (Where it was: its heading and climb.)
        let (px, py, pz) = (b.x, b.y, b.z);
        let x = at[0] as f64;
        let mut y = at[1] as f64;
        let z = at[2] as f64;
        // Bounding: rising while it flaps, falling with its wings shut.
        let mut flapping = true;
        if b.bounds > 0.0 {
            let cycle = tau * b.bounds;
            y += style.bound_amp * libm::sin(PI * tau) * libm::sin(cycle * PI * 2.0);
            flapping = libm::cos(cycle * PI * 2.0) > style.flaps_above || tau < 0.15 || tau > 0.82;
        }
        b.x = x;
        b.y = y;
        b.z = z;
        // (A check: never through a house, short of perching on its ridge.)
        if self.debugging {
            let top = self.top_at(x, z, 0.0, 0);
            if y < top - 0.3 {
                self.stats.inside += 1;
                if self.debug_inside.len() < 20 {
                    let round2 = |v: f64| js::round(v * 100.0) / 100.0;
                    self.debug_inside.push(InsideNote {
                        species: sp.id.id(),
                        at: [round2(x), round2(y), round2(z)],
                        top,
                        path: b.path.iter().map(|&v| round2(v as f64)).collect(),
                        hop: b.hop,
                    });
                }
            }
        }
        // Heading and bank from the way it goes.
        let vx = (x - px) / dt;
        let vy = (y - py) / dt;
        let vz = (z - pz) / dt;
        let vh = libm::hypot(vx, vz);
        if vh > 0.2 {
            let want = libm::atan2(vx, vz);
            let dy = turn(b.yaw, want);
            let rate = if b.hop { 18.0 } else { 7.0 };
            let step = dy * f64::min(1.0, dt * rate);
            b.yaw += step;
            b.roll = lerp(
                b.roll,
                f64::max(
                    -0.7,
                    f64::min(0.7, (-step / dt) * 0.12 * f64::min(1.0, vh / 4.0)),
                ),
                f64::min(1.0, dt * 6.0),
            );
        }
        let flare = smoothstep(0.78, 1.0, tau) * if b.hop { 0.4 } else { 1.0 };
        let climb = -libm::atan2(vy, f64::max(0.5, vh)) * 0.5;
        let level = b
            .look
            .and_then(|i| self.looks[i].as_ref())
            .map_or(0.0, |l| l.pitch);
        // Level in flight (the model sits nose-up), nose up to land.
        b.pitch = (if b.hop { level * 0.4 } else { level }) * (1.0 - flare) + climb * (1.0 - flare)
            - flare * 0.65;
        // Wings: a burst to take off, beats (or shut, bounding), held out to glide, spread wide to land.
        let hz = f64::min(15.0, sp.flap_hz * if tau < 0.15 { 1.25 } else { 1.0 });
        if b.hop {
            b.spread = if b.t < b.dur * 0.85 { 1.0 } else { 0.0 };
            b.phase += dt * PI * 2.0 * hz;
            b.flap = 0.3 + 0.8 * libm::sin(b.phase);
        } else if flare > 0.05 {
            b.spread = 1.0;
            b.phase += dt * PI * 2.0 * hz * 0.8;
            b.flap = 0.35 + 0.9 * libm::sin(b.phase) * (0.5 + 0.5 * flare);
        } else if style.glides && libm::sin(tau * b.dur * 1.6) > 0.55 && tau > 0.2 {
            // A dove's glide, wings held a little up.
            b.spread = 1.0;
            b.flap = lerp(b.flap, 0.18, f64::min(1.0, dt * 10.0));
        } else if !flapping {
            b.spread = 0.0;
            b.flap = 0.0;
        } else {
            b.spread = 1.0;
            b.phase += dt * PI * 2.0 * hz;
            b.flap = 0.15 + 0.95 * libm::sin(b.phase);
        }
        b.hy = lerp(b.hy, 0.0, f64::min(1.0, dt * 12.0));
        b.hp = lerp(b.hp, -b.pitch * 0.5, f64::min(1.0, dt * 12.0));
        b.hr = 0.0;
        b.bob = 0.0;
        b.tail = lerp(
            b.tail,
            flare * 0.5 + if flapping { 0.05 } else { -0.1 },
            f64::min(1.0, dt * 10.0),
        );
        b.puff = 1.0;
        if b.t >= b.dur {
            self.land(b);
        }
    }

    fn land(&mut self, b: &mut Bird) {
        let sp = &SPECIES[b.sp];
        b.pitch = 0.0;
        b.roll = 0.0;
        b.spread = 0.0;
        b.flap = 0.0;
        b.hp = 0.0;
        // Blackbirds raise the tail as they land; others flick it.
        b.flick_at = self.clock;
        if b.plant >= 0 {
            b.state = State::Perch;
            b.next_hop = self.clock + self.between(sp.hop);
        } else {
            b.state = State::Ground;
            b.y = 0.0;
            b.leave_at = self.clock
                + self.between(sp.ground_stay) * if b.wary_until > self.clock { 0.3 } else { 1.0 };
            b.next_step = self.clock + 0.4 + self.rnd();
            b.steps = 0.0;
            b.step_t = 0.0;
            b.step_dur = 0.0;
        }
    }

    /// Perched or roosting: on its branch as it sways, glancing, flicking, preening, singing, asleep.
    fn sit(&mut self, b: &mut Bird, dt: f64) {
        let Some(plant) = self.plant_at(b.plant) else {
            return;
        };
        let at = self.perch_point(plant, b.perch as usize);
        b.x = at[0] as f64;
        b.y = at[1] as f64;
        b.z = at[2] as f64;
        if dt <= 0.0 {
            return;
        }
        let now = self.clock;
        let sp = &SPECIES[b.sp];
        if b.state == State::Roost {
            // Asleep: head turned back into its feathers, puffed up, still.
            ease(b, 2.5, 0.45, 0.0, dt, 3.0);
            b.puff = lerp(b.puff, 1.1, f64::min(1.0, dt * 0.5));
            b.tail = lerp(b.tail, -0.05, f64::min(1.0, dt));
            return;
        }
        b.puff = lerp(
            b.puff,
            if b.sing_until > now { 1.04 } else { 1.0 },
            f64::min(1.0, dt * 2.0),
        );
        if !b.turn_to.is_nan() {
            // Turning round on the twig: quick, with a little lift off it.
            let left = turn(b.yaw, b.turn_to);
            b.yaw += left * f64::min(1.0, dt * 16.0);
            b.y += f64::min(0.02, left.abs() * 0.012);
            if left.abs() < 0.02 {
                b.turn_to = f64::NAN;
            }
        }
        if b.sing_until > now {
            // Singing: head up, a little sway of it.
            ease(
                b,
                libm::sin(now * 3.0 + b.id as f64) * 0.25,
                -0.45,
                0.0,
                dt,
                10.0,
            );
        } else if b.preen_until > now {
            // Preening: head round to its back and wings, nibbling.
            let side = if b.id % 2 == 1 { 1.0 } else { -1.0 };
            ease(
                b,
                side * 2.2 + libm::sin(now * 17.0) * 0.12,
                0.55 + libm::sin(now * 23.0) * 0.1,
                side * 0.3,
                dt,
                8.0,
            );
        } else {
            if now >= b.next_glance {
                b.next_glance = now + self.between(sp.glance) * if self.calm { 3.0 } else { 1.0 };
                let back = self.rnd() < 0.25;
                b.hy_to = if back { 0.0 } else { (self.rnd() - 0.5) * 2.2 };
                b.hp_to = if back { 0.0 } else { (self.rnd() - 0.6) * 0.5 };
                b.hr_to = if sp.cock && self.rnd() < 0.3 {
                    (self.rnd() - 0.5) * 0.8
                } else {
                    0.0
                };
            }
            ease(
                b,
                b.hy_to,
                b.hp_to,
                b.hr_to,
                dt,
                if self.calm { 3.0 } else { sp.snap },
            );
            if now >= b.next_preen {
                b.next_preen = now + self.between(sp.preen);
                b.preen_until = now + 1.5 + self.rnd() * 2.5;
            }
        }
        self.flick(b, now);
    }

    /// The tail's flick (up fast, down slower; a blackbird holds it up longer).
    fn flick(&mut self, b: &mut Bird, now: f64) {
        let sp = &SPECIES[b.sp];
        if let Some(gap) = sp.flick {
            if !self.calm && now >= b.next_flick {
                b.next_flick = now + self.between(gap);
                b.flick_at = now;
            }
        }
        let t = now - b.flick_at;
        b.tail = if t < 0.0 || t > 2.0 {
            0.0
        } else {
            (if t < 0.05 {
                t / 0.05
            } else {
                libm::exp(-(t - 0.05) / sp.flick_hold)
            }) * sp.flick_amp
        };
    }

    /// On the lawn: hopping, running or walking about, pecking, looking up.
    fn forage(&mut self, b: &mut Bird, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let now = self.clock;
        let sp = &SPECIES[b.sp];
        let gait = &GAIT[sp.gait];
        if b.step_t < b.step_dur {
            // A move under way.
            b.step_t = b.step_dur.min(b.step_t + dt);
            let s = b.step_t / b.step_dur;
            let st = b.step.map(|v| v as f64);
            if gait.bobs {
                // Walking at an even pace, the head thrust forward, then held still as the body catches up.
                b.x = lerp(st[0], st[2], s);
                b.z = lerp(st[1], st[3], s);
                let pace = (s * b.steps) % 1.0;
                let length = b
                    .look
                    .and_then(|i| self.looks[i].as_ref())
                    .map_or(0.0, |l| l.length);
                b.bob = (if pace < 0.4 {
                    pace / 0.4
                } else {
                    1.0 - (pace - 0.4) / 0.6
                }) * 0.075
                    * length;
                b.y = 0.0;
            } else {
                let hops = f64::max(1.0, b.steps);
                let u = s * hops;
                let k = f64::min(hops - 1.0, u.floor());
                let f = u - k;
                let e = (k + f * f * (3.0 - 2.0 * f)) / hops;
                b.x = lerp(st[0], st[2], e);
                b.z = lerp(st[1], st[3], e);
                b.y = libm::sin(PI * f) * gait.lift;
            }
            b.yaw +=
                turn(b.yaw, libm::atan2(st[2] - st[0], st[3] - st[1])) * f64::min(1.0, dt * 20.0);
            ease(b, 0.0, gait.head_pitch, 0.0, dt, 12.0);
            return;
        }
        b.bob = lerp(b.bob, 0.0, f64::min(1.0, dt * 8.0));
        if b.peck >= 0.0 {
            // Pecks: head down and up, quickly.
            b.peck += dt;
            let n = (b.peck / 0.22).floor();
            let f = (b.peck % 0.22) / 0.22;
            b.hp = if f < 0.4 {
                f / 0.4
            } else {
                1.0 - (f - 0.4) / 0.6
            };
            b.hy = lerp(b.hy, 0.0, f64::min(1.0, dt * 10.0));
            b.pitch = lerp(b.pitch, 0.2, f64::min(1.0, dt * 8.0));
            if n >= b.steps {
                b.peck = -1.0;
                b.pitch = 0.0;
            }
            return;
        }
        b.pitch = lerp(b.pitch, 0.0, f64::min(1.0, dt * 8.0));
        if now < b.next_step {
            // Looking about (a blackbird stands tall and cocks its head to listen).
            if now >= b.next_glance {
                b.next_glance = now + self.between(sp.glance) * if self.calm { 3.0 } else { 1.0 };
                b.hy_to = (self.rnd() - 0.5) * 1.6;
                b.hp_to = if gait.listens {
                    -0.25
                } else {
                    (self.rnd() - 0.6) * 0.4
                };
                b.hr_to = if gait.listens && self.rnd() < 0.5 {
                    (self.rnd() - 0.5) * 0.9
                } else {
                    0.0
                };
            }
            ease(
                b,
                b.hy_to,
                b.hp_to,
                b.hr_to,
                dt,
                if self.calm { 3.0 } else { sp.snap },
            );
            self.flick(b, now);
            return;
        }
        // Next: a peck or two, or a move (by the seed, more pecks, and moves towards it).
        let seed = self.seed_near(b, 6.0);
        let (sx, sz) = seed.map_or((0.0, 0.0), |k| {
            (self.seed[k * 3] as f64, self.seed[k * 3 + 1] as f64)
        });
        let to_seed = if seed.is_some() {
            libm::hypot(sx - b.x, sz - b.z)
        } else {
            f64::INFINITY
        };
        if self.rnd() < (if to_seed < 1.4 { 0.8 } else { gait.pecks }) {
            b.peck = 0.0;
            b.steps = 1.0 + (self.rnd() * gait.peck_max).floor();
            b.next_step = now + 0.3 + self.rnd() * 0.6;
            return;
        }
        let hops = gait.steps[0] + (self.rnd() * gait.steps[1]).floor();
        // Keep near where it came down: wander, turning back towards its tree's side as it strays.
        let (hx, hz, hr) = {
            let home = &self.plants[b.home];
            (home.x, home.z, home.radius)
        };
        let away = libm::hypot(b.x - hx, b.z - hz);
        let mut dir = b.yaw + (self.rnd() - 0.5) * 2.2;
        if away > hr + 6.0 {
            dir = libm::atan2(hx - b.x, hz - b.z) + (self.rnd() - 0.5);
        }
        if to_seed < f64::INFINITY && to_seed > 0.6 {
            dir = libm::atan2(sx - b.x, sz - b.z) + (self.rnd() - 0.5) * 0.8;
        }
        for _ in 0..6 {
            let tx = b.x + libm::sin(dir) * hops * gait.stride;
            let tz = b.z + libm::cos(dir) * hops * gait.stride;
            if self.lawn(tx, tz) {
                b.step = [b.x as f32, b.z as f32, tx as f32, tz as f32];
                b.steps = hops;
                b.step_t = 0.0;
                b.step_dur = hops * gait.pace;
                break;
            }
            dir += PI / 3.0 + self.rnd();
        }
        b.next_step = now + b.step_dur + self.between(gait.pause);
    }

    // ---- drawing ------------------------------------------------------------------------------

    /// Writes a bird's matrices into its species' buffers: the parts whose pose changed since they were last written
    /// (all of them if it moved, the wings only while spread). Whether it wrote any.
    fn write(&mut self, b: &mut Bird) -> bool {
        let Some(si) = b.look else { return false };
        let Some(look) = self.looks[si].as_mut() else {
            return false;
        };
        if b.slot >= look.capacity {
            return false;
        }
        let w = &mut b.drawn;
        let moved = changed(w[pose::X], b.x, STILL_M)
            || changed(w[pose::Y], b.y, STILL_M)
            || changed(w[pose::Z], b.z, STILL_M)
            || changed(w[pose::YAW], b.yaw, STILL_RAD)
            || changed(w[pose::PITCH], b.pitch, STILL_RAD)
            || changed(w[pose::ROLL], b.roll, STILL_RAD);
        let mut parts = if moved { ALL_PARTS } else { 0 };
        if !moved {
            if changed(w[pose::PUFF], b.puff, STILL_SCALE) {
                parts |= 1 << BODY;
            }
            if changed(w[pose::HY], b.hy, STILL_RAD)
                || changed(w[pose::HP], b.hp, STILL_RAD)
                || changed(w[pose::HR], b.hr, STILL_RAD)
                || changed(w[pose::BOB], b.bob, STILL_M)
            {
                parts |= 1 << HEAD;
            }
            if changed(w[pose::TAIL], b.tail, STILL_RAD) {
                parts |= 1 << TAIL;
            }
        }
        // Shut wings are hidden (scaled to nothing): written as they shut, open, or beat.
        let wings = changed(w[pose::SPREAD], b.spread, STILL_SCALE)
            || (b.spread > 0.0 && (moved || changed(w[pose::FLAP], b.flap, STILL_RAD)));
        if wings {
            parts |= (1 << WING_L) | (1 << WING_R);
        } else {
            parts &= !((1 << WING_L) | (1 << WING_R));
        }
        if parts == 0 {
            return false;
        }
        let o = b.slot * 16;
        let s = b.size;
        // Placed by the body's middle (it pitches and rolls about that), feet down.
        let q_turn = quat_yaw_pitch_roll(b.yaw, b.pitch, b.roll);
        let mut m_world = [0.0; 16];
        compose(
            s,
            s,
            s,
            &q_turn,
            b.x,
            b.y + look.centre * s,
            b.z,
            &mut m_world,
        );
        r32(&mut m_world);
        let mut m_pose = [0.0; 16];
        translation(0.0, -look.centre, 0.0, &mut m_pose);
        r32(&mut m_pose);
        let mut m_base = [0.0; 16];
        multiply(&m_pose, &m_world, &mut m_base);
        r32(&mut m_base);
        if parts & (1 << BODY) != 0 {
            // Puffed up about its middle.
            scaling(b.puff, b.puff, b.puff, &mut m_pose);
            r32(&mut m_pose);
            about(&mut m_pose, [0.0, look.centre, 0.0], 0.0);
            put(&m_pose, &m_base, &mut look.buffers[BODY], o);
            w[pose::PUFF] = b.puff as f32;
        }
        if parts & (1 << HEAD) != 0 {
            // Yaw, pitch and a cock of it about the neck, and a dove's bob.
            rotation_yaw_pitch_roll(b.hy, b.hp, b.hr, &mut m_pose);
            about(&mut m_pose, look.pivots[HEAD], b.bob);
            put(&m_pose, &m_base, &mut look.buffers[HEAD], o);
            w[pose::HY] = b.hy as f32;
            w[pose::HP] = b.hp as f32;
            w[pose::HR] = b.hr as f32;
            w[pose::BOB] = b.bob as f32;
        }
        if parts & (1 << TAIL) != 0 {
            // Up and down about its base.
            rotation_x(b.tail, &mut m_pose);
            r32(&mut m_pose);
            about(&mut m_pose, look.pivots[TAIL], 0.0);
            put(&m_pose, &m_base, &mut look.buffers[TAIL], o);
            w[pose::TAIL] = b.tail as f32;
        }
        if wings {
            // Beating about the shoulders (up: the tips rise), hidden while shut.
            for part in WING_L..=WING_R {
                let mut m_turn = [0.0; 16];
                scaling(b.spread, b.spread, b.spread, &mut m_pose);
                r32(&mut m_pose);
                rotation_z(if part == WING_L { -b.flap } else { b.flap }, &mut m_turn);
                r32(&mut m_turn);
                let scaled = m_pose;
                multiply(&scaled, &m_turn, &mut m_pose);
                r32(&mut m_pose);
                about(&mut m_pose, look.pivots[part], 0.0);
                put(&m_pose, &m_base, &mut look.buffers[part], o);
            }
            w[pose::SPREAD] = b.spread as f32;
            w[pose::FLAP] = b.flap as f32;
        }
        if moved {
            w[pose::X] = b.x as f32;
            w[pose::Y] = b.y as f32;
            w[pose::Z] = b.z as f32;
            w[pose::YAW] = b.yaw as f32;
            w[pose::PITCH] = b.pitch as f32;
            w[pose::ROLL] = b.roll as f32;
        }
        look.dirty |= parts;
        true
    }

    /// Gives a species' parts room for `count` birds (each written whole when it's next placed).
    fn size(&mut self, si: usize, count: usize) {
        let Some(look) = self.looks[si].as_mut() else {
            return;
        };
        look.count = count;
        if count > look.capacity || count == 0 {
            look.capacity = count.max(1);
            look.buffers = (0..PARTS).map(|_| vec![0.0; look.capacity * 16]).collect();
        }
        self.view.set_buffers(SPECIES[si].id, look, self.visible);
        for b in self.birds.iter_mut() {
            if b.look == Some(si) {
                b.drawn.fill(f32::NAN);
            }
        }
    }
}

/// Turns the head towards a pose, `rate` per second (high: a snap).
fn ease(b: &mut Bird, y: f64, p: f64, r: f64, dt: f64, rate: f64) {
    let k = f64::min(1.0, dt * rate);
    b.hy += (y - b.hy) * k;
    b.hp += (p - b.hp) * k;
    b.hr += (r - b.hr) * k;
}

/// The point `s` of the way along the flight's curve (kept in 32 bits).
fn bezier(p: &[f32; 12], s: f64) -> [f32; 3] {
    let u = 1.0 - s;
    let a = u * u * u;
    let c = 3.0 * u * u * s;
    let e = 3.0 * u * s * s;
    let f = s * s * s;
    let g = |i: usize| p[i] as f64;
    [
        (a * g(0) + c * g(3) + e * g(6) + f * g(9)) as f32,
        (a * g(1) + c * g(4) + e * g(7) + f * g(10)) as f32,
        (a * g(2) + c * g(5) + e * g(8) + f * g(11)) as f32,
    ]
}

/// The curve's length (m), in twelve chords.
fn arc(p: &[f32; 12]) -> f64 {
    let mut length = 0.0;
    let (mut x, mut y, mut z) = (p[0] as f64, p[1] as f64, p[2] as f64);
    for k in 1..=12 {
        let at = bezier(p, k as f64 / 12.0);
        length += hypot3(at[0] as f64 - x, at[1] as f64 - y, at[2] as f64 - z);
        (x, y, z) = (at[0] as f64, at[1] as f64, at[2] as f64);
    }
    length
}

/// The viewed house's roof ridge as the birds' perches: the roofs' highest points (`each` calls its function with every
/// roof vertex, in the world), a perch every half metre along them from end to end; and the roof's top (m), None
/// without a roof.
pub fn roof_ridge(each: impl Fn(&mut dyn FnMut(f64, f64, f64))) -> (Vec<f64>, Option<f64>) {
    let mut top = f64::NEG_INFINITY;
    each(&mut |_x, y, _z| top = top.max(y));
    if top == f64::NEG_INFINITY {
        return (Vec::new(), None);
    }
    // Its ends: the top points' extent along it (a house's ridge runs along x or z), down its middle.
    let (mut x0, mut x1, mut z0, mut z1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    each(&mut |x, y, z| {
        if y <= top - 0.03 {
            return;
        }
        x0 = x0.min(x);
        x1 = x1.max(x);
        z0 = z0.min(z);
        z1 = z1.max(z);
    });
    let (mx, mz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    let (a, b) = if x1 - x0 >= z1 - z0 {
        ([x0, top, mz], [x1, top, mz])
    } else {
        ([mx, top, z0], [mx, top, z1])
    };
    let mut ridge = Vec::new();
    let n = (libm::hypot(b[0] - a[0], b[2] - a[2]) / 0.5).floor();
    // A short ridge (a hipped roof's): its ends, and the point between (in order along it, as hops along it go).
    if n < 3.0 {
        ridge.extend([
            a[0],
            a[1],
            a[2],
            (a[0] + b[0]) / 2.0,
            a[1],
            (a[2] + b[2]) / 2.0,
            b[0],
            b[1],
            b[2],
        ]);
    } else {
        let mut k = 1.0;
        while k < n {
            ridge.extend([
                a[0] + ((b[0] - a[0]) * k) / n,
                a[1],
                a[2] + ((b[2] - a[2]) * k) / n,
            ]);
            k += 1.0;
        }
    }
    (ridge, Some(f64::max(0.0, top)))
}

/// The garden things outdoors that are plants as placed (catalog trees, hedges, roses; a fiddle-leaf fig in the lounge
/// isn't a bird's).
pub fn outdoor_plants(
    world: &WorldStructure,
    content: &Content,
    assets: &dyn BirdAssets,
) -> Vec<PlantPlacement> {
    let mut plants = Vec::new();
    let gd = world.storey_depth.unwrap_or(world.depth);
    for o in &world.objects {
        if o.z >= gd {
            continue;
        }
        let (cx, cz) = client_base::storeys::object_centre(o.x, o.z, o.w, o.d, o.offset);
        let at = cz.floor() * world.width + cx.floor();
        if !(at >= 0.0 && world.rooms.get(at as usize) == Some(&0)) {
            continue;
        }
        let key = content
            .object(&o.def)
            .map_or_else(|| format!("model.{}", o.def), |d| d.model.clone());
        let Some(vary) = assets.model_vary(&key) else {
            continue;
        };
        let v = crate::model_entry::placement_variation(vary, o.x, o.z);
        plants.push(PlantPlacement {
            key,
            x: cx,
            y: o.lift.unwrap_or(0.0),
            z: cz,
            sx: v.size,
            sy: v.size,
            sz: v.size,
            yaw: (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn,
        });
    }
    plants
}

#[cfg(test)]
mod tests;
