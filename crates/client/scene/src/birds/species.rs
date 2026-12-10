//! The five species' numbers: their parts, flight and gait tables, models and looks.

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

    /// Its id (`"blueTit"`), also the end of its model key.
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

pub(super) const PARTS: usize = 5;

pub(super) const BODY: usize = 0;

pub(super) const HEAD: usize = 1;

pub(super) const TAIL: usize = 2;

pub(super) const WING_L: usize = 3;

pub(super) const WING_R: usize = 4;

pub(super) const ALL_PARTS: u32 = (1 << PARTS) - 1;

/// How a kind of flight goes: the curve's lift (m) out of the start (plus per metre flown) and into the end (to the
/// lawn, to a perch), and its bounds.
pub(super) struct Flight {
    pub(super) lift: [f64; 2],
    pub(super) land: [f64; 2],
    /// Metres a bound (0: none), how far it rises and falls (m), and the beat's phase above which it flaps (cos).
    pub(super) bound: f64,
    pub(super) bound_amp: f64,
    pub(super) flaps_above: f64,
    /// Glides on held wings now and then.
    pub(super) glides: bool,
}

/// `bounding`: flap bursts with shut wings between; `direct`: low and straight, short glides; `steady`: even flapping with glides.
pub(super) const FLIGHT: [Flight; 3] = [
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
pub(super) struct Gait {
    /// How far from its plant's edge it comes down (m, up to).
    pub(super) reach: f64,
    /// A move: so many hops or paces (fewest, and up to how many more), each so long (m) and taking so long (s); its
    /// hops' height (m; a walk: none, the head bobs).
    pub(super) steps: [f64; 2],
    pub(super) stride: f64,
    pub(super) pace: f64,
    pub(super) lift: f64,
    pub(super) bobs: bool,
    /// The head while moving (pitch), and the pause after a move (s).
    pub(super) head_pitch: f64,
    pub(super) pause: [f64; 2],
    /// Share of its turns that are pecks, and the most pecks at once.
    pub(super) pecks: f64,
    pub(super) peck_max: f64,
    /// Stands tall and cocks its head to listen (a blackbird).
    pub(super) listens: bool,
}

pub(super) const GAIT: [Gait; 3] = [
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
pub(super) struct Species {
    pub(super) id: BirdSpecies,
    /// Its song's name.
    pub(super) song: &'static str,
    /// Drawn this much larger than life.
    pub(super) show: f64,
    pub(super) flight: usize,
    /// Cruising speed (m/s) and wingbeats a second.
    pub(super) speed: f64,
    pub(super) flap_hz: f64,
    /// Seconds between glances, and how fast the head snaps round (1/s); whether it cocks its head.
    pub(super) glance: [f64; 2],
    pub(super) snap: f64,
    pub(super) cock: bool,
    /// Seconds between tail flicks (None: none, but as it lands), how far the tail flicks up and how long it's held there (s).
    pub(super) flick: Option<[f64; 2]>,
    pub(super) flick_amp: f64,
    pub(super) flick_hold: f64,
    pub(super) preen: [f64; 2],
    /// Seconds between hops within its plant and between flights away, at the busiest time of day.
    pub(super) hop: [f64; 2],
    pub(super) fly: [f64; 2],
    /// Share of its flights that go down to the lawn, and how long it stays there.
    pub(super) ground: f64,
    pub(super) ground_stay: [f64; 2],
    pub(super) gait: usize,
    /// Share of its flights to the roof ridge.
    pub(super) roof: f64,
    /// How close (m) a resident may come before it flies up (on the lawn; 0.6 of that perched low).
    pub(super) wary: f64,
    /// Hours it wakes and goes to roost.
    pub(super) wake: f64,
    pub(super) roost: f64,
    /// Lives in pairs (the second follows the first about).
    pub(super) pair: bool,
    /// Where in its plant it likes to sit: 0 low, 1 the top.
    pub(super) height: f64,
    /// Where it lives: weights in broadleaved trees, conifers and bushes.
    pub(super) habitat: [f64; 3],
}

pub(super) static SPECIES: [Species; 5] = [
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
