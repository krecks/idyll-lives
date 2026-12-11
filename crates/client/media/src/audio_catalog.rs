//! Playback levels, playlist, guard bands.
//!
//! Every sound the game makes and the level it plays each at: what the world and the interface play by, what
//! `cargo sounds` renders and what the tests hold to the mix. No DOM or audio context here: a sound is samples made at
//! a sample rate (`everySound`'s `heard` makes them with the `sound` crate).
//!
//! The level is a plain gain on the sound as made (the water's and the things' are made to an average
//! level each, `crates/sound` `set_level`; the others to a peak of 1). A sound of one channel goes through a
//! stereo panner, which in the middle of the picture gives each side 0.71 of it: `heard` is what comes
//! out there, so one sound against another reads here as it does in the game.

use crate::audio_kinds::{
    BLIPS, FOOTWEAR, MONO, MUSIC, ONCE, ONCE_EVENTS, ONCE_HOME, ONCE_MONO, ONCE_THINGS, SPECIES,
    SURFACES, Stereo,
};

/// Every sound played once (`ONCE`, `ONCE_THINGS`, `ONCE_HOME`, `ONCE_EVENTS`), not looped.
pub fn once_kinds() -> Vec<&'static str> {
    [&ONCE[..], &ONCE_THINGS, &ONCE_HOME, &ONCE_EVENTS].concat()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopDef {
    pub level: f64,
    /// How far the speed (and with it the pitch) wanders either way, so a loop doesn't sound the same each time round.
    pub drift: Option<f64>,
}

/// The diegetic music's level, whichever piece it is.
const MUSIC_LEVEL: f64 = 0.235;
/// The non-diegetic soundtrack's level (menu, neighbourhood, Build mode), shared by the catalog and `Soundtrack`.
pub const SOUNDTRACK_LEVEL: f64 = 0.19;

/// The loops of things in use, by the key the content names them with (`sound`, `sounds`, `ambient`). `music` is
/// whichever piece suits the hour and the dancing (`pieceAt`); a thing can name a piece of its own (`musicSlow`
/// for a gramophone's waltz).
pub const LOOPS: [(&str, LoopDef); 69] = [
    (
        "sizzle",
        LoopDef {
            level: 0.22,
            drift: None,
        },
    ),
    (
        "chop",
        LoopDef {
            level: 0.3,
            drift: None,
        },
    ),
    (
        "shower",
        LoopDef {
            level: 0.28,
            drift: Some(0.04),
        },
    ),
    (
        "tap",
        LoopDef {
            level: 0.22,
            drift: Some(0.04),
        },
    ),
    (
        "washUp",
        LoopDef {
            level: 0.24,
            drift: Some(0.03),
        },
    ),
    (
        "bathFill",
        LoopDef {
            level: 0.26,
            drift: Some(0.04),
        },
    ),
    (
        "bathSoak",
        LoopDef {
            level: 0.35,
            drift: Some(0.03),
        },
    ),
    (
        "washer",
        LoopDef {
            level: 0.2,
            drift: Some(0.02),
        },
    ),
    (
        "dryer",
        LoopDef {
            level: 0.18,
            drift: Some(0.02),
        },
    ),
    (
        "dishwasher",
        LoopDef {
            level: 0.16,
            drift: Some(0.02),
        },
    ),
    (
        "crockery",
        LoopDef {
            level: 0.35,
            drift: None,
        },
    ),
    (
        "fountain",
        LoopDef {
            level: 0.2,
            drift: Some(0.03),
        },
    ),
    (
        "tv",
        LoopDef {
            level: 0.35,
            drift: None,
        },
    ),
    (
        "music",
        LoopDef {
            level: MUSIC_LEVEL,
            drift: None,
        },
    ),
    (
        "musicFolk",
        LoopDef {
            level: MUSIC_LEVEL,
            drift: None,
        },
    ),
    (
        "musicDance",
        LoopDef {
            level: MUSIC_LEVEL,
            drift: None,
        },
    ),
    (
        "musicSlow",
        LoopDef {
            level: MUSIC_LEVEL,
            drift: None,
        },
    ),
    (
        "musicMenu1",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicMenu2",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicMenu3",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicNeighbourhood1",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicNeighbourhood2",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicNeighbourhood3",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuy1",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuy2",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuy3",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuild1",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuild2",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "musicBuild3",
        LoopDef {
            level: SOUNDTRACK_LEVEL,
            drift: None,
        },
    ),
    (
        "drums",
        LoopDef {
            level: 0.2,
            drift: None,
        },
    ),
    (
        "treadmill",
        LoopDef {
            level: 0.21,
            drift: Some(0.02),
        },
    ),
    (
        "bike",
        LoopDef {
            level: 0.2,
            drift: Some(0.04),
        },
    ),
    (
        "rower",
        LoopDef {
            level: 0.2,
            drift: Some(0.03),
        },
    ),
    (
        "tools",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "bikeTools",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "pool",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "foosball",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "pingPong",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "darts",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "arcade",
        LoopDef {
            level: 0.25,
            drift: None,
        },
    ),
    (
        "sewing",
        LoopDef {
            level: 0.33,
            drift: None,
        },
    ),
    (
        "potteryWheel",
        LoopDef {
            level: 0.15,
            drift: Some(0.02),
        },
    ),
    (
        "bubbling",
        LoopDef {
            level: 0.25,
            drift: Some(0.04),
        },
    ),
    (
        "espresso",
        LoopDef {
            level: 0.195,
            drift: None,
        },
    ),
    (
        "blender",
        LoopDef {
            level: 0.28,
            drift: Some(0.03),
        },
    ),
    (
        "mixer",
        LoopDef {
            level: 0.22,
            drift: Some(0.02),
        },
    ),
    (
        "microwave",
        LoopDef {
            level: 0.24,
            drift: None,
        },
    ),
    (
        "toaster",
        LoopDef {
            level: 0.37,
            drift: None,
        },
    ),
    (
        "ovenFan",
        LoopDef {
            level: 0.275,
            drift: None,
        },
    ),
    (
        "hood",
        LoopDef {
            level: 0.23,
            drift: Some(0.02),
        },
    ),
    (
        "fire",
        LoopDef {
            level: 0.21,
            drift: Some(0.04),
        },
    ),
    (
        "basketball",
        LoopDef {
            level: 0.27,
            drift: None,
        },
    ),
    (
        "singing",
        LoopDef {
            level: 0.26,
            drift: None,
        },
    ),
    (
        "cello",
        LoopDef {
            level: 0.29,
            drift: None,
        },
    ),
    (
        "punchBag",
        LoopDef {
            level: 0.33,
            drift: None,
        },
    ),
    (
        "smash",
        LoopDef {
            level: 0.33,
            drift: None,
        },
    ),
    (
        "vacuum",
        LoopDef {
            level: 0.22,
            drift: Some(0.02),
        },
    ),
    (
        "mower",
        LoopDef {
            level: 0.25,
            drift: Some(0.02),
        },
    ),
    (
        "hose",
        LoopDef {
            level: 0.17,
            drift: Some(0.03),
        },
    ),
    (
        "wateringCan",
        LoopDef {
            level: 0.115,
            drift: Some(0.03),
        },
    ),
    (
        "kettle",
        LoopDef {
            level: 0.28,
            drift: Some(0.03),
        },
    ),
    (
        "saunaStove",
        LoopDef {
            level: 0.29,
            drift: None,
        },
    ),
    (
        "sweep",
        LoopDef {
            level: 0.24,
            drift: None,
        },
    ),
    (
        "mop",
        LoopDef {
            level: 0.26,
            drift: None,
        },
    ),
    (
        "shears",
        LoopDef {
            level: 0.235,
            drift: None,
        },
    ),
    (
        "iron",
        LoopDef {
            level: 0.155,
            drift: None,
        },
    ),
    (
        "typing",
        LoopDef {
            level: 0.22,
            drift: None,
        },
    ),
    (
        "cutlery",
        LoopDef {
            level: 0.13,
            drift: None,
        },
    ),
    (
        "fireplaceElectric",
        LoopDef {
            level: 0.115,
            drift: None,
        },
    ),
];

/// The loop of `name` (`LOOPS[name]`).
pub fn loop_def(name: &str) -> Option<&'static LoopDef> {
    LOOPS.iter().find(|(k, _)| *k == name).map(|(_, d)| d)
}

/// Which piece the music is (`crates/sound/src/music.rs` makes them): a dance while someone dances; else a slow one from `evening` o'clock
/// to `morning`, and a folk tune by day.
pub struct Playlist {
    pub evening: f64,
    pub morning: f64,
}

pub const PLAYLIST: Playlist = Playlist {
    evening: 20.0,
    morning: 6.0,
};

/// The piece that plays at `hour` (0..24), `dancing` or not.
pub fn piece_at(hour: f64, dancing: bool) -> &'static str {
    if dancing {
        return "musicDance";
    }
    if hour >= PLAYLIST.evening || hour < PLAYLIST.morning {
        "musicSlow"
    } else {
        "musicFolk"
    }
}

/// Levels of the sounds played once.
pub const ONCE_LEVEL: [(&str, f64); 25] = [
    ("flush", 0.3),
    ("fridgeDoor", 0.27),
    ("lidThud", 0.24),
    ("binLid", 0.29),
    ("vendSnack", 0.25),
    ("vendCan", 0.25),
    ("phoneBox", 0.23),
    ("hangUp", 0.23),
    ("ping", 0.21),
    ("doorbell", 0.2),
    ("toastPop", 0.27),
    ("pour", 0.21),
    ("kettleOff", 0.295),
    ("doorOpen", 0.22),
    ("doorClose", 0.135),
    ("curtain", 0.067),
    ("slats", 0.13),
    ("carDoor", 0.34),
    ("carStart", 0.105),
    ("letterbox", 0.17),
    ("till", 0.107),
    ("drawer", 0.22),
    ("cloth", 0.16),
    ("cushion", 0.16),
    ("woodLatch", 0.16),
];

/// The level of the sound played once, `name` (`ONCE_LEVEL[name]`).
pub fn once_level(name: &str) -> Option<f64> {
    ONCE_LEVEL.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

pub struct Bed {
    pub night: f64,
    pub day: f64,
}

/// The outdoors and indoor ambience: the bed of wind (its level at night, and how much the day adds), the crickets
/// at night, the indoor room tone, the birds (times each species' own level and how near the bird is; `far`: the unseen
/// birds' share while birds in view sing), a visitor's knock at the door, and the share the outdoor beds (the wind,
/// the crickets, the rain, the leaves, the town) keep under Build mode's music (`under_music`), so the rain doesn't drown it.
pub struct Ambience {
    pub bed: Bed,
    pub crickets: f64,
    pub rain: f64,
    pub room_tone: f64,
    pub birds: f64,
    pub far: f64,
    pub knock: f64,
    pub under_music: f64,
}

pub const AMBIENCE: Ambience = Ambience {
    bed: Bed {
        night: 0.05,
        day: 0.03,
    },
    crickets: 0.1,
    rain: 0.22,
    room_tone: 0.075,
    birds: 0.05,
    far: 0.55,
    knock: 1.0,
    under_music: 0.35,
};

/// Footsteps: the level of a step by what is walked on and in what (shoes on tiles the
/// loudest, bare feet on carpet next to nothing), what a jog and a run add (`gear`, by gait), how the level of
/// each falls with the walkers in view (`crowd` over the square root of how many), how many can sound at once
/// (`voices`) and start on one look (`perLook`), how far ahead a step is started (`ahead` s) and how close two of
/// one walker's may fall (`apart` s), and the least of the camera's distance gain at which steps are still made
/// (`farthest`: to about 68 m).
pub struct Steps {
    /// By surface (the order of `SURFACES`), then `[shoe, bare]` (the order of `FOOTWEAR`).
    pub level: [[f64; 2]; 5],
    pub gear: [f64; 3],
    pub crowd: f64,
    pub voices: f64,
    pub per_look: f64,
    pub ahead: f64,
    pub apart: f64,
    pub farthest: f64,
}

impl Steps {
    /// `STEPS.level[surface][wear]`; a name that is no surface or footwear is a bug: `expect`.
    pub fn level_of(&self, surface: &str, wear: &str) -> f64 {
        let s = SURFACES
            .iter()
            .position(|v| *v == surface)
            .expect("surface");
        let w = FOOTWEAR.iter().position(|v| *v == wear).expect("footwear");
        self.level[s][w]
    }
}

pub const STEPS: Steps = Steps {
    level: [
        [0.09, 0.057],
        [0.16, 0.077],
        [0.045, 0.03],
        [0.038, 0.031],
        [0.094, 0.061],
    ],
    gear: [1.0, 1.25, 1.5],
    crowd: 1.5,
    voices: 8.0,
    per_look: 4.0,
    ahead: 0.18,
    apart: 0.15,
    farthest: 0.35,
};

pub struct DoorEvents {
    pub gate: f64,
    pub voices: f64,
    pub within: f64,
    pub apart: f64,
    pub farthest: f64,
    pub fastest: f64,
}

pub struct CurtainEvents {
    pub most: f64,
}

pub struct CarEvents {
    pub near: f64,
    pub per_look: f64,
}

/// Things that happen: doors and gates (`gate`: a gate's share of a door's level; at most `voices`
/// within `within` s and never two closer than `apart` s; none past `farthest` of the camera's distance gain, nor
/// above game speed `fastest`), curtains (`most` a change) and cars (heard from nearness `near` up, `perLook` a look).
pub struct Events {
    pub door: DoorEvents,
    pub curtain: CurtainEvents,
    pub car: CarEvents,
}

pub const EVENTS: Events = Events {
    door: DoorEvents {
        gate: 0.6,
        voices: 3.0,
        within: 0.6,
        apart: 0.15,
        farthest: 0.35,
        fastest: 2.0,
    },
    curtain: CurtainEvents { most: 2.0 },
    car: CarEvents {
        near: 0.25,
        per_look: 2.0,
    },
};

pub struct OutsideCar {
    pub engine: f64,
    pub tyres: f64,
    pub idle: f64,
    pub full: f64,
    pub reach: f64,
    pub least: f64,
    pub drop: f64,
    pub voices: f64,
}

pub struct OutsideTown {
    pub level: f64,
    pub night: f64,
}

pub struct OutsideLeaves {
    pub level: f64,
    pub calm: f64,
    pub indoors: f64,
    pub far: f64,
}

/// The street and the weather (the loops of `crates/sound/src/outdoors.rs`).
/// - `car`: a car driving past: its engine's and its tyres' level right by the middle of the picture at `full` m/s
///   on screen or more (a street's 32 km/h on the traffic's clock, four times as fast as real time: 35 m/s; stood at a light the engine idles at `idle` of that, the tyres are silent); how near it
///   counts as (`reach` of the camera's distance, `least` m at least: half the level that far from where the
///   camera looks, nothing under `drop` of it); and how many cars sound at once (`voices`: the nearest).
/// - `town`: the town from above, at the full town view by day (`night` of it at night); nothing at the play
///   camera's distances.
/// - `leaves`: the wind in the leaves and the grass at a full gust (`calm` of it between gusts), `indoors` of it
///   with the camera in on a room, `far` of it from the full town view.
pub struct Outside {
    pub car: OutsideCar,
    pub town: OutsideTown,
    pub leaves: OutsideLeaves,
}

pub const OUTSIDE: Outside = Outside {
    car: OutsideCar {
        engine: 0.2,
        tyres: 0.12,
        idle: 0.35,
        full: 30.0,
        reach: 0.9,
        least: 14.0,
        drop: 0.06,
        voices: 3.0,
    },
    town: OutsideTown {
        level: 0.13,
        night: 0.6,
    },
    leaves: OutsideLeaves {
        level: 0.045,
        calm: 0.15,
        indoors: 0.3,
        far: 0.5,
    },
};

/// The interface's sounds are quiet by design: the level of their bus.
pub use client_base::audio_lifecycle::EFFECTS_LEVEL;

/// What a sound belongs to: a thing in the world, a resident's feet, the outdoors, or the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Things,
    Steps,
    Ambience,
    Interface,
}

impl Group {
    /// The group's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Group::Things => "things",
            Group::Steps => "steps",
            Group::Ambience => "ambience",
            Group::Interface => "interface",
        }
    }
}

/// Where each group's sounds sit as the game plays them (LUFS, `loudness`; `cargo sounds` lists them):
/// things in use between a pottery wheel's hum (-35) and a shower (-20), one footstep under the quietest of
/// them (shoes on tiles -38, bare feet on carpet -48: they are many), the outdoors under most of them (it is
/// always there: -40 to -32), the interface's blips from a tab's tick (-45) to a wall's thump (-28; they are a
/// fraction of a second, measured over their own length). A sound outside its group's range is a level left off, or a sound made much louder or quieter than
/// it was without the mix having been looked at.
pub const GUARD: [(Group, [f64; 2]); 4] = [
    (Group::Things, [-40.0, -18.0]),
    (Group::Steps, [-52.0, -34.0]),
    (Group::Ambience, [-46.0, -28.0]),
    (Group::Interface, [-50.0, -24.0]),
];

/// `GUARD[group]`.
pub fn guard(group: Group) -> [f64; 2] {
    GUARD.iter().find(|(g, _)| *g == group).expect("group").1
}

/// Whether a sound loops or is played once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plays {
    Loop,
    Once,
}

/// A sound as `cargo sounds` renders it and the tests measure it.
pub struct Listed {
    pub name: String,
    pub group: Group,
    pub plays: Plays,
    /// The level the game plays it at (a gain on the sound as made); `note` says where that varies.
    pub level: f64,
    pub note: Option<String>,
    /// Who sounds it, where no content names it and its group doesn't say.
    pub who: Option<&'static str>,
    /// What comes out in the middle of the picture at that level.
    pub heard: Box<dyn Fn(f64) -> Stereo>,
}

/// A sound of one channel through a stereo panner in the middle: 0.71 of it each side.
fn centred(samples: &[f32], level: f64) -> Stereo {
    let left: Vec<f32> = samples
        .iter()
        .map(|&v| (v as f64 * level * std::f64::consts::FRAC_1_SQRT_2) as f32)
        .collect();
    Stereo {
        right: left.clone(),
        left,
    }
}

fn scaled(s: &Stereo, level: f64) -> Stereo {
    let by = |c: &[f32]| c.iter().map(|&v| (v as f64 * level) as f32).collect();
    Stereo {
        left: by(&s.left),
        right: by(&s.right),
    }
}

/// `makeSound(kind, rate)` (`sound::make`); a kind it does not know is a bug.
fn make_sound(kind: &str, rate: f64) -> sound::Made {
    sound::make(kind, rate).unwrap_or_else(|| panic!("synth: no sound {kind}"))
}

fn made_stereo(kind: &str, rate: f64) -> Stereo {
    match make_sound(kind, rate) {
        sound::Made::Stereo(s) => Stereo {
            left: s.left,
            right: s.right,
        },
        sound::Made::Mono(_) => panic!("synth: {kind} is not two channels"),
    }
}

fn made_mono(kind: &str, rate: f64) -> Vec<f32> {
    match make_sound(kind, rate) {
        sound::Made::Mono(m) => m,
        sound::Made::Stereo(_) => panic!("synth: {kind} is not one channel"),
    }
}

fn mono_samples(kind: &str, rate: f64) -> Vec<f32> {
    sound::mono::make(kind, rate).unwrap_or_else(|| panic!("synth: no sound {kind}"))
}

fn blip_samples(name: &str, rate: f64) -> Vec<f32> {
    sound::blips::make(name, rate).unwrap_or_else(|| panic!("synth: no sound {name}"))
}

fn step_samples(surface: &str, wear: &str, version: u32, rate: f64) -> Vec<f32> {
    sound::steps::make(surface, wear, version, rate)
        .unwrap_or_else(|| panic!("synth: no sound {surface} {wear}"))
}

/// A typical unseen bird of a species (`FLOCK`): the middle of its pitch range, a garden away.
const FLOCK_NEAR: f64 = 0.575;

/// Who sounds the things happening that no content names (the rest are named by content).
fn happens(name: &str) -> Option<&'static str> {
    match name {
        "doorOpen" => Some("a resident opening a door or a gate"),
        "doorClose" => Some("the door or gate falling shut behind them"),
        "curtain" => Some("curtains drawn or opened"),
        "carDoor" => Some("a car door shut (right by the middle of the picture)"),
        "carStart" => Some("a parked car setting off"),
        "cloth" => Some("bedding or fabric rustled"),
        "cushion" => Some("an upholstered seat sinking in"),
        "woodLatch" => Some("a wooden cabinet door or latch"),
        _ => None,
    }
}

/// Every sound the game makes, in the order `cargo sounds` lists them.
pub fn every_sound() -> Vec<Listed> {
    let mut list: Vec<Listed> = Vec::new();
    let mut once: Vec<&str> = once_kinds();
    once.extend(ONCE_MONO);
    let mut things: Vec<&'static str> = Vec::new();
    for name in LOOPS
        .iter()
        .map(|(k, _)| *k)
        .chain(ONCE_LEVEL.iter().map(|(k, _)| *k))
    {
        if !things.contains(&name) {
            things.push(name);
        }
    }
    for name in things {
        let level = match loop_def(name) {
            Some(d) => d.level,
            None => once_level(name).expect("level"),
        };
        // (`music` is one of the three pieces, listed by their own names.)
        if name == "music" {
            continue;
        }
        if MUSIC.contains(&name) {
            let when = match name {
                "musicFolk" => "by day".to_string(),
                "musicDance" => "while someone dances".to_string(),
                "musicMenu1" | "musicMenu2" | "musicMenu3" => "on the main menu".to_string(),
                "musicNeighbourhood1" | "musicNeighbourhood2" | "musicNeighbourhood3" => {
                    "in neighbourhood and town setup".to_string()
                }
                "musicBuy1" | "musicBuy2" | "musicBuy3" => "in Build › Furnish mode".to_string(),
                "musicBuild1" | "musicBuild2" | "musicBuild3" => {
                    "in Build › Construct and Land mode".to_string()
                }
                _ => format!(
                    "from {} to {} o'clock",
                    client_base::js::number_to_string(PLAYLIST.evening),
                    client_base::js::number_to_string(PLAYLIST.morning)
                ),
            };
            list.push(Listed {
                name: name.to_string(),
                group: Group::Things,
                plays: Plays::Loop,
                level,
                note: Some(format!(
                    "the music {when} (`music`: a stereo, a radio, an instrument played), and where a thing names it"
                )),
                who: None,
                heard: Box::new(move |rate| scaled(&made_stereo(name, rate), level)),
            });
            continue;
        }
        let heard: Box<dyn Fn(f64) -> Stereo> = if MONO.contains(&name) {
            Box::new(move |rate| centred(&mono_samples(name, rate), level))
        } else {
            Box::new(move |rate| scaled(&made_stereo(name, rate), level))
        };
        list.push(Listed {
            name: name.to_string(),
            group: Group::Things,
            plays: if once.contains(&name) {
                Plays::Once
            } else {
                Plays::Loop
            },
            level,
            note: None,
            who: happens(name),
            heard,
        });
    }
    list.push(Listed {
        name: "knock".to_string(),
        group: Group::Things,
        plays: Plays::Once,
        level: AMBIENCE.knock,
        note: None,
        who: Some("a visitor at the door"),
        heard: Box::new(|rate| centred(&mono_samples("knock", rate), AMBIENCE.knock)),
    });
    for (si, surface) in SURFACES.iter().copied().enumerate() {
        for (wi, wear) in FOOTWEAR.iter().copied().enumerate() {
            let level = STEPS.level[si][wi];
            list.push(Listed {
                name: format!("step-{surface}-{wear}"),
                group: Group::Steps,
                plays: Plays::Once,
                level,
                note: Some("one step at a walk, one walker".to_string()),
                who: None,
                heard: Box::new(move |rate| centred(&step_samples(surface, wear, 0, rate), level)),
            });
        }
    }
    list.push(Listed {
        name: "car".to_string(),
        group: Group::Things,
        plays: Plays::Loop,
        level: OUTSIDE.car.engine,
        who: Some("a car or the work taxi driving past"),
        note: Some(format!(
            "a car passing right by at speed: its engine, and its tyres at {}; the game plays both higher the faster it goes",
            client_base::js::number_to_string(OUTSIDE.car.tyres)
        )),
        heard: Box::new(|rate| {
            let engine: Vec<f32> = made_mono("carEngine", rate)
                .iter()
                .map(|&v| (v as f64 * OUTSIDE.car.engine) as f32)
                .collect();
            let tyres: Vec<f32> = made_mono("carTyres", rate)
                .iter()
                .map(|&v| (v as f64 * OUTSIDE.car.tyres) as f32)
                .collect();
            let mixed: Vec<f32> = engine
                .iter()
                .enumerate()
                .map(|(i, &v)| v + tyres.get(i).copied().unwrap_or(f32::NAN))
                .collect();
            centred(&mixed, 1.0)
        }),
    });
    let day = AMBIENCE.bed.night + AMBIENCE.bed.day;
    list.push(Listed {
        name: "bed".to_string(),
        group: Group::Ambience,
        plays: Plays::Loop,
        level: day,
        note: Some(format!(
            "by day; {} at night",
            client_base::js::number_to_string(AMBIENCE.bed.night)
        )),
        who: None,
        heard: Box::new(move |rate| centred(&mono_samples("bed", rate), day)),
    });
    list.push(Listed {
        name: "crickets".to_string(),
        group: Group::Ambience,
        plays: Plays::Loop,
        level: AMBIENCE.crickets,
        note: Some("at night".to_string()),
        who: None,
        heard: Box::new(|rate| centred(&mono_samples("crickets", rate), AMBIENCE.crickets)),
    });
    list.push(Listed {
        name: "roomTone".to_string(),
        group: Group::Ambience,
        plays: Plays::Loop,
        level: AMBIENCE.room_tone,
        note: Some("indoors".to_string()),
        who: None,
        heard: Box::new(|rate| centred(&mono_samples("roomTone", rate), AMBIENCE.room_tone)),
    });
    list.push(Listed {
        name: "town".to_string(),
        group: Group::Ambience,
        plays: Plays::Loop,
        level: OUTSIDE.town.level,
        note: Some(format!(
            "from the full town view by day; {} of it at night, nothing from the play camera",
            client_base::js::number_to_string(OUTSIDE.town.night)
        )),
        who: None,
        heard: Box::new(|rate| scaled(&made_stereo("town", rate), OUTSIDE.town.level)),
    });
    list.push(Listed {
        name: "leaves".to_string(),
        group: Group::Ambience,
        plays: Plays::Loop,
        level: OUTSIDE.leaves.level,
        note: Some(format!(
            "at a full gust; {} of it between gusts",
            client_base::js::number_to_string(OUTSIDE.leaves.calm)
        )),
        who: None,
        heard: Box::new(|rate| scaled(&made_stereo("leaves", rate), OUTSIDE.leaves.level)),
    });
    for (i, sp) in SPECIES.iter().enumerate() {
        let level = AMBIENCE.birds * sp.level * FLOCK_NEAR;
        let voice = sound::birdsong::Voice {
            species: sp.name.to_string(),
            seed: i as f64,
            pitch: (sp.pitch[0] + sp.pitch[1]) / 2.0,
            pace: 1.0,
            near: FLOCK_NEAR,
        };
        list.push(Listed {
            name: format!("bird-{}", sp.name),
            group: Group::Ambience,
            plays: Plays::Once,
            level,
            note: Some("an unseen bird by day; one in view up to twice that".to_string()),
            who: None,
            heard: Box::new(move |rate| {
                let song = sound::birdsong::song(&voice, 0, rate)
                    .unwrap_or_else(|| panic!("synth: no sound {}", voice.species));
                centred(&song, level)
            }),
        });
    }
    for name in BLIPS {
        // (No panner: both sides get all of it.)
        list.push(Listed {
            name: format!("ui-{name}"),
            group: Group::Interface,
            plays: Plays::Once,
            level: EFFECTS_LEVEL,
            note: None,
            who: None,
            heard: Box::new(move |rate| {
                scaled(
                    &Stereo {
                        left: blip_samples(name, rate),
                        right: blip_samples(name, rate),
                    },
                    EFFECTS_LEVEL,
                )
            }),
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_kinds::made;

    const RATE: f64 = 48000.0;

    #[test]
    fn every_made_kind_has_a_level() {
        assert!(every_sound().len() >= 85);
        for kind in made() {
            assert!(
                loop_def(kind).is_some() || once_level(kind).is_some(),
                "{kind}"
            );
        }
    }

    #[test]
    fn piece_at_by_hour() {
        assert_eq!(piece_at(12.0, true), "musicDance");
        assert_eq!(piece_at(20.0, false), "musicSlow");
        assert_eq!(piece_at(5.9, false), "musicSlow");
        assert_eq!(piece_at(6.0, false), "musicFolk");
        assert_eq!(piece_at(19.9, false), "musicFolk");
    }

    /// Every sound as the game plays it: whole, under full scale.
    #[test]
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(sum > 0.0)`: a NaN is not whole either
    fn every_sound_is_whole_and_under_full_scale() {
        let mut off: Vec<String> = Vec::new();
        for l in every_sound() {
            let s = (l.heard)(RATE);
            let mut peak = 0f32;
            let mut sum = 0f64;
            for v in s.left.iter().chain(s.right.iter()) {
                peak = peak.max(v.abs());
                sum += (*v as f64) * (*v as f64);
            }
            if s.left.len() != s.right.len()
                || s.left.is_empty()
                || !sum.is_finite()
                || !(sum > 0.0)
            {
                off.push(format!("{}: not whole", l.name));
            }
            if peak > 1.0 {
                off.push(format!("{}: peak {peak}", l.name));
            }
            if l.plays != Plays::Loop {
                continue;
            }
            for ch in [&s.left, &s.right] {
                let mut inside = 0f32;
                for i in 1..ch.len() {
                    inside = inside.max((ch[i] - ch[i - 1]).abs());
                }
                let seam = (ch[0] - ch[ch.len() - 1]).abs();
                if seam > inside {
                    off.push(format!(
                        "{}: a step of {seam} at its seam, {inside} at most inside",
                        l.name
                    ));
                }
            }
        }
        assert_eq!(off, Vec::<String>::new());
    }

    /// Content keys are sounds the world plays.
    #[test]
    fn content_keys_are_sounds_the_world_plays() {
        assert!(LOOPS.len() > 30);
        let mut known: Vec<&str> = LOOPS.iter().map(|(k, _)| *k).collect();
        known.extend(once_kinds());
        known.push("none");
        fn visit(v: &serde_json::Value, path: &str, known: &[&str], unknown: &mut Vec<String>) {
            match v {
                serde_json::Value::Array(a) => {
                    for (i, x) in a.iter().enumerate() {
                        visit(x, &format!("{path}[{i}]"), known, unknown);
                    }
                }
                serde_json::Value::Object(o) => {
                    for (k, x) in o {
                        let plain = matches!(
                            k.as_str(),
                            "sound" | "endSound" | "ambient" | "ambientWhile"
                        );
                        if let (true, Some(s)) = (plain, x.as_str()) {
                            if !known.contains(&s) {
                                unknown.push(format!("{path}.{k}: {s}"));
                            }
                        } else if let (true, Some(m)) = (k == "sounds", x.as_object()) {
                            for (tag, s) in m {
                                if let Some(s) = s.as_str()
                                    && !known.contains(&s)
                                {
                                    unknown.push(format!("{path}.sounds.{tag}: {s}"));
                                }
                            }
                        }
                        visit(x, &format!("{path}.{k}"), known, unknown);
                    }
                }
                _ => {}
            }
        }
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "json") {
                    out.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/public");
        let mut files = Vec::new();
        walk(&root.join("content"), &mut files);
        assert!(files.len() > 10);
        let mut unknown = Vec::new();
        for file in files {
            let rel = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let v: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            visit(&v, &rel, &known, &mut unknown);
        }
        assert_eq!(unknown, Vec::<String>::new());
    }

    /// As the game plays them, the sounds are within the mix (`GUARD`).
    #[test]
    fn as_the_game_plays_them_the_sounds_are_within_the_mix() {
        let mut off: Vec<String> = Vec::new();
        for l in every_sound() {
            let s = (l.heard)(RATE);
            let lufs = crate::loudness::loudness(&s.left, &s.right, RATE);
            let [low, high] = guard(l.group);
            if !(lufs > low && lufs < high) {
                off.push(format!(
                    "{} {lufs:.1} ({}: {low} to {high})",
                    l.name,
                    l.group.as_str()
                ));
            }
        }
        assert_eq!(off, Vec::<String>::new());
    }

    #[test]
    fn which_piece_plays() {
        for hour in [0.0, 8.0, 13.0, 22.0] {
            assert_eq!(piece_at(hour, true), "musicDance");
        }
        assert_eq!(piece_at(8.0, false), "musicFolk");
        assert_eq!(piece_at(PLAYLIST.evening - 0.1, false), "musicFolk");
        assert_eq!(piece_at(PLAYLIST.evening, false), "musicSlow");
        assert_eq!(piece_at(2.0, false), "musicSlow");
        assert_eq!(piece_at(PLAYLIST.morning, false), "musicFolk");
    }
}
