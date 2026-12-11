//! Sound names.

/// Two channels of samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Stereo {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// The water's loops (`crates/sound/src/water.rs`); the flush is played once.
pub const WATER: [&str; 11] = [
    "shower",
    "tap",
    "washUp",
    "bathFill",
    "bathSoak",
    "washer",
    "dryer",
    "dishwasher",
    "crockery",
    "fountain",
    "flush",
];
pub const ONCE: [&str; 1] = ["flush"];

/// The things' sounds (`things.rs`); those played once as something happens.
pub const THINGS: [&str; 37] = [
    "treadmill",
    "bike",
    "rower",
    "tools",
    "bikeTools",
    "pool",
    "foosball",
    "pingPong",
    "darts",
    "arcade",
    "sewing",
    "potteryWheel",
    "bubbling",
    "espresso",
    "blender",
    "mixer",
    "microwave",
    "toaster",
    "ovenFan",
    "hood",
    "fire",
    "basketball",
    "singing",
    "cello",
    "punchBag",
    "smash",
    "fridgeDoor",
    "lidThud",
    "binLid",
    "vendSnack",
    "vendCan",
    "phoneBox",
    "hangUp",
    "ping",
    "doorbell",
    "toastPop",
    "pour",
];
pub const ONCE_THINGS: [&str; 11] = [
    "fridgeDoor",
    "lidThud",
    "binLid",
    "vendSnack",
    "vendCan",
    "phoneBox",
    "hangUp",
    "ping",
    "doorbell",
    "toastPop",
    "pour",
];

/// The things' sounds at home and in the garden (`things/home.rs`); the one played once.
pub const HOME_THINGS: [&str; 14] = [
    "vacuum",
    "iron",
    "sweep",
    "mop",
    "mower",
    "hose",
    "wateringCan",
    "shears",
    "kettle",
    "typing",
    "saunaStove",
    "fireplaceElectric",
    "cutlery",
    "kettleOff",
];
pub const ONCE_HOME: [&str; 1] = ["kettleOff"];

/// The sounds of things happening (`things/events.rs`), all played once.
pub const EVENT_THINGS: [&str; 12] = [
    "doorOpen",
    "doorClose",
    "curtain",
    "slats",
    "carDoor",
    "carStart",
    "letterbox",
    "till",
    "drawer",
    "cloth",
    "cushion",
    "woodLatch",
];
pub const ONCE_EVENTS: [&str; 12] = [
    "doorOpen",
    "doorClose",
    "curtain",
    "slats",
    "carDoor",
    "carStart",
    "letterbox",
    "till",
    "drawer",
    "cloth",
    "cushion",
    "woodLatch",
];

/// Every sound made off the main thread: the water's, the things' (at home and in the garden too) and those of things happening.
pub fn made() -> Vec<&'static str> {
    [&WATER[..], &THINGS, &HOME_THINGS, &EVENT_THINGS].concat()
}

/// The outdoors' loops (`outdoors.rs`): one channel for what has a place (a car), two for what is all round.
pub const OUTDOORS: [&str; 5] = ["carEngine", "carTyres", "town", "leaves", "rain"];

/// The pieces of music the game plays (`music.rs`).
pub const MUSIC: [&str; 15] = [
    "musicFolk",
    "musicDance",
    "musicSlow",
    "musicMenu1",
    "musicMenu2",
    "musicMenu3",
    "musicNeighbourhood1",
    "musicNeighbourhood2",
    "musicNeighbourhood3",
    "musicBuy1",
    "musicBuy2",
    "musicBuy3",
    "musicBuild1",
    "musicBuild2",
    "musicBuild3",
];

/// The sounds of one channel (`mono.rs`), and those played once (the rest loop).
pub const MONO: [&str; 8] = [
    "sizzle", "chop", "tv", "drums", "bed", "crickets", "knock", "roomTone",
];
pub const ONCE_MONO: [&str; 1] = ["knock"];

/// The interface's blips (`blips.rs`).
pub const BLIPS: [&str; 21] = [
    "pick",
    "place",
    "sell",
    "rotate",
    "error",
    "build",
    "remove",
    "paint",
    "upgrade",
    "tab",
    "open",
    "close",
    "menu",
    "choose",
    "speed",
    "pause",
    "resume",
    "moneyIn",
    "moneyOut",
    "notify",
    "notifyLow",
];

/// Footsteps (`steps.rs`): what is walked on, in what, and the versions of each step.
pub const SURFACES: [&str; 5] = ["wood", "tile", "carpet", "grass", "paving"];
pub const FOOTWEAR: [&str; 2] = ["shoe", "bare"];
pub const STEP_VERSIONS: u32 = 4;

/// A species of bird as the player plays it (its song is made in `birdsong.rs`): its range of an individual's own
/// pitch (Hz), its level, the songs in a bout, the seconds between them and of rest after the bout when birds are
/// busiest, and whether it takes turns with the other birds (waits for a quiet moment, sometimes answers one).
#[derive(Clone, Debug, PartialEq)]
pub struct Species {
    pub name: &'static str,
    pub pitch: [f64; 2],
    pub level: f64,
    pub bout: [f64; 2],
    pub pause: [f64; 2],
    pub rest: [f64; 2],
    pub turns: bool,
}

pub const SPECIES: [Species; 5] = [
    Species {
        name: "tit",
        pitch: [3700.0, 4300.0],
        level: 0.8,
        bout: [3.0, 6.0],
        pause: [2.0, 4.0],
        rest: [25.0, 60.0],
        turns: true,
    },
    Species {
        name: "finch",
        pitch: [3300.0, 3800.0],
        level: 0.75,
        bout: [4.0, 8.0],
        pause: [5.0, 9.0],
        rest: [30.0, 80.0],
        turns: true,
    },
    Species {
        name: "warbler",
        pitch: [2900.0, 3300.0],
        level: 0.75,
        bout: [3.0, 6.0],
        pause: [6.0, 12.0],
        rest: [30.0, 80.0],
        turns: true,
    },
    Species {
        name: "blackbird",
        pitch: [1900.0, 2300.0],
        level: 0.9,
        bout: [4.0, 9.0],
        pause: [2.5, 5.0],
        rest: [30.0, 70.0],
        turns: true,
    },
    Species {
        name: "dove",
        pitch: [470.0, 560.0],
        level: 1.6,
        bout: [3.0, 6.0],
        pause: [1.4, 2.2],
        rest: [90.0, 200.0],
        turns: false,
    },
];

/// What makes one bird's song its own (sent to the worker that makes it).
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// Its species' `name`.
    pub species: String,
    pub seed: f64,
    /// Its own pitch (Hz), pace (1 = as written) and nearness (1 = nearest).
    pub pitch: f64,
    pub pace: f64,
    pub near: f64,
}

/// Versions of its song each bird has.
pub const VERSIONS: u32 = 3;

/// A room up to `area` m² (the game's tiles) is this size; its reverb is `send` of the sound made in it (0.2: 14 dB under).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomDef {
    pub area: f64,
    pub send: f64,
}

/// A room's size (`rooms.rs` makes each one's reverb), in the order of the sizes.
pub const ROOMS: [(&str, RoomDef); 3] = [
    (
        "small",
        RoomDef {
            area: 9.0,
            send: 0.2,
        },
    ),
    (
        "medium",
        RoomDef {
            area: 28.0,
            send: 0.18,
        },
    ),
    (
        "large",
        RoomDef {
            area: f64::INFINITY,
            send: 0.22,
        },
    ),
];

pub const ROOM_SIZES: [&str; 3] = ["small", "medium", "large"];

/// The size of a room of `area` m².
pub fn room_size(area: f64) -> &'static str {
    ROOMS
        .iter()
        .find(|(_, r)| area <= r.area)
        .map_or("large", |(s, _)| s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name is one `crates/sound` makes (its own lists).
    #[test]
    fn every_name_is_one_the_sound_crate_makes() {
        assert_eq!(WATER, sound::water::WATER);
        assert_eq!(ONCE, sound::water::ONCE);
        assert_eq!(THINGS, sound::things::THINGS);
        assert_eq!(ONCE_THINGS, sound::things::ONCE_THINGS);
        assert_eq!(HOME_THINGS, sound::things::HOME);
        assert_eq!(ONCE_HOME, sound::things::ONCE_HOME);
        assert_eq!(EVENT_THINGS, sound::things::events::EVENTS);
        assert_eq!(ONCE_EVENTS, sound::things::events::ONCE_EVENTS);
        assert_eq!(MONO, sound::mono::KINDS);
        assert_eq!(BLIPS, sound::blips::NAMES);
        assert_eq!(SURFACES, sound::steps::SURFACES);
        assert_eq!(FOOTWEAR, sound::steps::FOOTWEAR);
        assert_eq!(STEP_VERSIONS, sound::steps::STEP_VERSIONS);
        let music: Vec<&str> = sound::music::PIECES.iter().map(|p| p.0).collect();
        assert_eq!(MUSIC.to_vec(), music);
        assert_eq!(made().len(), 11 + 37 + 14 + 12);
    }

    #[test]
    fn rooms() {
        assert_eq!(ROOM_SIZES, ROOMS.map(|r| r.0));
        assert_eq!(room_size(9.0), "small");
        assert_eq!(room_size(9.5), "medium");
        assert_eq!(room_size(28.0), "medium");
        assert_eq!(room_size(1000.0), "large");
        assert_eq!(room_size(f64::NAN), "large");
    }
}
