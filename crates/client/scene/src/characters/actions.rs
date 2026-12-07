//! How residents move and what they play for what they do (`residents` picks from these): a port of
//! characters/actions.ts (S-03). The gaits and walking in, the clips per action tag (`action`) and the hands' poses,
//! the things used from inside or up against them (`STEP_IN`), rides, cuddles and carrying a baby, held instruments,
//! a station's tools and what is put down there. The data of the residents' state machine, engine-neutral.

use super::clips::games::{
    BOULDER, FOOS, FOOS_LANES, POOL, SMASH, YOGA_AT, dart_in_hand, foos_clip,
};
use super::clips::low::{KNEEL_LANES, KNEEL_TABLE};
use super::clips::play::{BALL_PIT, HOUSE_PLAY, PLAY_TENT};
use super::clips::props::TOSS_LET_GO;
use super::clips::reach::{BOARD, CHEST, CHEST_TO, CLOCK, CUPBOARD_OF, FEEDER, PRESS, put_away};
use super::clips::rides::{
    BUNK_DOWN, BUNK_UP, RIDE_HORSE, RIDE_ROUND, RIDE_SEESAW, RIDE_SPRING, RIDE_SWING, ROW, SLIDE,
};
use super::clips::shot::{SHOT, STREET_SHOT};
use super::clips::street::{CLIMB, CLIMB_LANES, FOUNTAIN, Fit, Fitted, Size, climb_clip};
use super::clips::uses::{
    CUT_ROSE, EYEPIECE, LECTERN, PICK_APPLE, PICK_HIGH, PICK_LEMON, PLATE_HOLD, SHOWER_CHILD,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

/// Hip roll (rad) while walking, per body.
pub fn gait_sway(body: &str) -> Option<f64> {
    match body {
        "female" => Some(0.07),
        "male" => Some(0.015),
        _ => None,
    }
}
/// Standing heights (metres) before a Sim's own height factor.
pub fn base_height(body: &str) -> Option<f64> {
    match body {
        "male" => Some(1.77),
        "female" => Some(1.67),
        _ => None,
    }
}
/// Larger jumps between frames snap instead of sliding.
pub const SNAP_DISTANCE: f64 = 1.6;
/// A placement that isn't a walk (sim-core putting a resident straight onto a bed or a seat, or off it, a settle, a
/// turn on the spot, a small correction: under `SNAP_DISTANCE`) glides from where they're drawn to the snapshot's place
/// over this long (s, real time), whatever the sim's tick rate. (Walkers glide over the step itself.)
pub const GLIDE_SECONDS: f64 = 0.05;
/// A frame this long after the last (s): back from a hidden tab (it draws no frames) or a long stall. The residents
/// went on meanwhile, so each is drawn as if just come into view.
pub const STALL: f64 = 0.5;
/// Walkers glide from snapshot to snapshot as far as they can walk between them: metres walked per tick, the fastest
/// walkers' trait, perk and emotion factors (1.15 x 1.2 x 1.08, angry or energised, in the base game: 1.49) and some
/// slack, times walk mode's run (sim-core `RUN_FACTOR`, 2: a resident run with Shift glides too). Further than that,
/// or not walking in both, is a jump.
pub const WALK_FASTEST: f64 = 1.5;
pub const WALK_SLACK: f64 = 1.2 * 2.0;
/// The walk, jog and run cycles play matched to the ground speed, up to this many times their own pace (faster, they
/// would only flicker; the feet slide instead). A walker who would need the walk faster jogs along (`jogAlong`), one
/// who would need the jog faster runs (`runAlong`, game speeds 3 and up, children from 2), each going back to the
/// slower gait below `JOG_BACK` of its switch. The run, the last, goes on to `RUN_MAX_RATE` (about six strides a
/// second) on a grown-up's legs and quicker on shorter ones (`gait::run_max_rate`).
pub const GAIT_MAX_RATE: f64 = 3.0;
pub const RUN_MAX_RATE: f64 = 4.0;
pub const JOG_BACK: f64 = 0.8;
/// Locomotion cycles, slowest first (they play in real time at the matched rate, and change into each other in step).
pub const GEARS: [&str; 3] = ["walk", "jogAlong", "runAlong"];
pub fn is_gait(key: &str) -> bool {
    GEARS.contains(&key)
}
pub const DEFAULT_FADE: f64 = 0.25;

/// How far back (m) a Sim stands from the middle of the tile in front while using an object whose clip opens
/// something across that tile (negative: steps in to a thing smaller than its tile, or to the part used).
pub fn stand_back(def: &str) -> Option<f64> {
    Some(match def {
        "highChair" => -0.5,
        "dishwasher" | "dishwasherCompact" => 0.15,
        "sofaBed" => 1.0,
        "garden.herbs" | "foodie.herbGarden" => -0.5,
        "sink" => -0.35,
        "sinkPedestal" => -0.5,
        "sinkConsole" | "sinkVessel" | "vanityDouble" | "farmhouseSink" | "counterSinkDouble" => {
            -0.45
        }
        "breakfastCounter" => -0.3,
        "chemistrySet" => -0.35,
        "dumbbells" => -0.6,
        "kind.givingJar" => -0.4,
        "townStatue" => 0.8,
        "ironingBoard" => -0.3,
        // (The toes at the chest freezer: its clips are fitted from there, `CHEST_TO`.)
        "chestFreezer" => CHEST_TO - 1.0,
        _ => return None,
    })
}
/// Things hugged (the giant teddy, sitting on the floor): the hugger crouches down to it this far (m) from the middle
/// of the tile in front and wraps the arms round it, raised as far as their shoulders come down below where the arms
/// go round (`at`, m: the bear's neck).
pub struct Hugged {
    pub reach: f64,
    pub at: f64,
}
pub fn hugged(def: &str) -> Option<Hugged> {
    (def == "teddyBear").then_some(Hugged {
        reach: 0.58,
        at: 0.6,
    })
}
/// Things talked to, looked at or listened to with the head level, not tipped down to them: the telescope, and the
/// mirrors, looked into at eye height.
pub fn level_gaze(def: &str) -> bool {
    [
        "telescope",
        "mirror",
        "mirrorWall",
        "mirrorRound",
        "mirrorFloor",
    ]
    .contains(&def)
}
/// Crouched (the `crouch` clip): the shoulders' height for a body's standing height.
pub const CROUCH_SHOULDER: f64 = 0.55;

/// Where the feet go in a use stepped in to: `to` m from the object's middle (along its facing), `up` m above the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepAt {
    pub to: f64,
    pub up: Option<f64>,
}
/// One size of a stepped-in use: the shortest resident (m), the clips played there instead of the action's, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct StepBy {
    pub min: f64,
    pub clips: Vec<String>,
    pub at: StepAt,
}
/// A rim stepped over on the way in and out (`at` m from the middle, `h` m high).
pub use super::clips::play::Over;

/// Things used from inside or up against them, while sim-core stands their users on the tile in front (`stepIn`): they
/// step up to the object (walking) and use it there, and step back out to the tile when done. `by`: by the user's
/// height (m, the tallest first), the clip played there instead of the action's (none: the action's own, up at the
/// part used), and where; `lanes`: the one nearest where sim-core stood them no one else using it has taken; `sides`:
/// used from its front or its back; `wait`: seconds into the use before stepping in, and `out` seconds after the use
/// before stepping out; `per_lane`: the clips are one per lane; `over`: a rim stepped over on the way in and out;
/// `square`: they face the way the object faces, squared to it at their lane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepIn {
    pub by: Vec<StepBy>,
    pub lanes: Option<Vec<f64>>,
    pub sides: bool,
    pub wait: Option<f64>,
    pub back: Option<f64>,
    pub out: Option<f64>,
    pub per_lane: bool,
    pub over: Option<Over>,
    pub square: bool,
}

/// `StepIn.by` from a clip's sizes, each from its shortest resident up: the size's clip, or the clips `clips` plays for it.
pub fn by_size<F: Fitted>(sizes: &[Size<F>], clips: impl Fn(&str) -> Vec<String>) -> Vec<StepBy> {
    sizes
        .iter()
        .map(|s| {
            let fit: Fit = s.fit.base();
            StepBy {
                min: s.min,
                clips: clips(&s.clip),
                at: StepAt {
                    to: fit.to,
                    up: fit.up,
                },
            }
        })
        .collect()
}
fn own<F: Fitted>(sizes: &[Size<F>]) -> Vec<StepBy> {
    by_size(sizes, |c| vec![c.to_string()])
}
fn one(clips: &[&str], to: f64, up: Option<f64>) -> Vec<StepBy> {
    vec![StepBy {
        min: 0.0,
        clips: clips.iter().map(|c| c.to_string()).collect(),
        at: StepAt { to, up },
    }]
}
/// Eating a picked fruit (after the pick), bite by bite.
pub const EAT_FRUIT: [&str; 6] = ["eat", "idle", "eat", "idle", "eat", "idle"];

fn step_in_entries() -> Vec<(String, StepIn)> {
    let e = |k: &str, v: StepIn| (k.to_string(), v);
    let by = |by: Vec<StepBy>| StepIn {
        by,
        ..StepIn::default()
    };
    let lanes = |by: Vec<StepBy>, l: &[f64]| StepIn {
        by,
        lanes: Some(l.to_vec()),
        ..StepIn::default()
    };
    let mut v = vec![
        e("drinkingFountain", by(own(&FOUNTAIN))),
        // Onto its floor (the plinth, 12 cm), facing the phone at the back.
        e(
            "phoneBooth",
            StepIn {
                by: one(&["phone"], -0.04, Some(0.12)),
                wait: Some(1.0),
                back: Some(0.25),
                out: Some(0.25),
                ..StepIn::default()
            },
        ),
        // Side by side on the net (0.9 m wide, from -0.75 m), each round over the deck and down the pole.
        e(
            "climbingFrame",
            StepIn {
                by: by_size(&CLIMB, |c| {
                    (0..CLIMB_LANES.len()).map(|l| climb_clip(c, l)).collect()
                }),
                lanes: Some(CLIMB_LANES.to_vec()),
                per_lane: true,
                ..StepIn::default()
            },
        ),
        // A round from the run-out's foot: round to the ladder, up it, down the chute and back.
        e("slide", by(own(&SLIDE))),
        // Games and sport up against the thing: bent over the pool table's long rail (two players, one on each long
        // side), at a pair of the foosball rods (one each side), at the plate stack and the crate, up on the
        // bouldering wall's crash mat, and on the yoga mat's front end, facing along it.
        e(
            "poolTable",
            StepIn {
                by: own(&POOL),
                lanes: Some(vec![-0.55, 0.55]),
                sides: true,
                ..StepIn::default()
            },
        ),
        e(
            "foosball",
            StepIn {
                by: by_size(&FOOS, |c| {
                    (0..FOOS_LANES.len()).map(|l| foos_clip(c, l)).collect()
                }),
                lanes: Some(FOOS_LANES.to_vec()),
                per_lane: true,
                square: true,
                sides: true,
                ..StepIn::default()
            },
        ),
        e("hotHeaded.smashBin", by(own(&SMASH))),
        e("energetic.boulderingWall", lanes(own(&BOULDER), &[0.0])),
        e("yogaMat", by(one(&["yoga"], YOGA_AT.to, Some(YOGA_AT.up)))),
        // Up to the board on the wall, writing on it at shoulder to head height; up to the wall cupboards over the
        // worktop and the china cabinet, the doors opened and the clean things put away up in them; to the clock's
        // hood, winding it at the dial (a child at the trunk's chains).
        e("whiteboard", by(own(&BOARD))),
    ];
    for (def, name) in CUPBOARD_OF {
        if let Some(sizes) = put_away(name) {
            v.push(e(&format!("{def}:fetch"), by(own(sizes))));
        }
    }
    v.extend([
        e("grandfatherClock:tinker", by(own(&CLOCK))),
        // Knelt up against the raised flower bed's box (its front 0.47 m from the middle), tending or cutting over its
        // rim, not at the grass in front of it; smelling its flowers knelt up against it too, leant in over the rim.
        e("flowerbed:tend", by(one(&["kneelBed"], 0.78, None))),
        e("flowerbed:smell", by(one(&["smellBed"], 0.78, None))),
        // Up to the lawnmower's handle (its grip 0.97 m in front of the middle), pushing it, not a pace short of it.
        e("lawnMower", by(one(&["push"], 1.25, None))),
        // Out on the court (2.5 m from the hoop's middle, a lane each for two), shooting; the streetball hoop's shot
        // from its two places 2.2 m out, a pace apart.
        e("basketballHoop:exercise", lanes(own(&SHOT), &[-0.45, 0.45])),
        e(
            "energetic.streetballHoop:exercise",
            lanes(own(&STREET_SHOT), &[-0.45, 0.45]),
        ),
        // The arbour's roses tended at its front posts, the bloom there cut, not at the seat.
        e(
            "romantic.roseArbourSwing:prune",
            lanes(own(&CUT_ROSE), &[-0.84, 0.84]),
        ),
        // Reading the cookbook open on the lectern, the hands on it, from its place 0.52 m out.
        e("foodie.cookbookLectern:read", by(own(&LECTERN))),
        // Kneeling at the low train table's edge, the hands on its track and its little town, a lane each.
        e("trainTable:play", lanes(own(&KNEEL_TABLE), &KNEEL_LANES)),
        // Into the taxi rank's shelter at the fares' end, on the back glass past the bench.
        e("busStop", lanes(one(&[], 0.05, None), &[-0.95])),
        // At the feeder's post, at its back left, clear of the bird bath: its house filled from a scoop.
        e("kind.songbirdFeeder:garden", lanes(own(&FEEDER), &[-0.2])),
        // Up to the pedal bin (its lid lifting), the dish held over it and tapped to scrape the food off, not from a
        // tile back with the arms spread.
        e("trashCan:clean", by(one(&["scrape"], 0.3, None))),
        // At the microwave on the counter's right, the hands at its door.
        e("microwave", lanes(one(&[], 0.55, None), &[-0.2])),
        // At the mic stand, singing into it; up on the stage, each at a mic stand.
        e(
            "cheerful.karaokeMachine",
            lanes(one(&[], 0.45, None), &[0.18]),
        ),
        e(
            "outgoing.karaokeStage",
            lanes(one(&[], 0.36, Some(0.146)), &[-0.36, 0.36]),
        ),
        // Bent down to the eyepiece of the tube aimed up, from nearer than the tile.
        e("telescope:look", by(own(&EYEPIECE))),
        // Picking the fruit hanging at the front, then eating it; lemons are picked for the kitchen, one after another.
        e(
            "garden.apple:eat",
            by(by_size(&PICK_APPLE, |c| {
                std::iter::once(c.to_string())
                    .chain(EAT_FRUIT.iter().map(|s| s.to_string()))
                    .collect()
            })),
        ),
        e("garden.lemonTree:harvest", by(own(&PICK_LEMON))),
        // Children's play: over the ball pit's rim into its middle, wading, jumping and sitting in the balls; down at
        // the play tent's door, crawling in to play on its mat and back out.
        e(
            "ballPit",
            StepIn {
                by: own(&BALL_PIT),
                over: Some(BALL_PIT[0].fit.over),
                ..StepIn::default()
            },
        ),
        e("playTent", by(own(&PLAY_TENT))),
        // (And down at the playhouse's doorway, crawling in.)
        e("playhouse", by(own(&HOUSE_PLAY))),
        // Up to the doorbell on the wall, as to the whiteboard, its press the manner's (`press`, by height:
        // clips/reach.rs); up to the coat hooks, a coat hung up on them as things are put away up in a wall cupboard
        // (`high`).
        e("doorbell", by(by_size(&PRESS, |_| Vec::new()))),
        e("coatHooks:fetch", by(one(&[], -0.05, None))),
    ]);
    v
}

struct StepInOf {
    all: Option<StepIn>,
    uses: HashMap<String, StepIn>,
}

/// `STEP_IN` by object: its entry for all its uses and those for one use (`def:tag`), so a frame's lookup builds no key.
static STEP_IN_OF: LazyLock<HashMap<String, StepInOf>> = LazyLock::new(|| {
    let mut m: HashMap<String, StepInOf> = HashMap::new();
    for (key, entry) in step_in_entries() {
        let (def, tag) = match key.find(':') {
            Some(at) => (key[..at].to_string(), Some(key[at + 1..].to_string())),
            None => (key.clone(), None),
        };
        let of = m.entry(def).or_insert_with(|| StepInOf {
            all: None,
            uses: HashMap::new(),
        });
        match tag {
            None => of.all = Some(entry),
            Some(t) => {
                of.uses.insert(t, entry);
            }
        }
    }
    m
});

/// `STEP_IN`, by key as the TS has it (`def` or `def:tag`).
pub fn step_in(key: &str) -> Option<&'static StepIn> {
    match key.find(':') {
        None => STEP_IN_OF.get(key).and_then(|o| o.all.as_ref()),
        Some(at) => STEP_IN_OF
            .get(&key[..at])
            .and_then(|o| o.uses.get(&key[at + 1..])),
    }
}

/// The `STEP_IN` entry for using `def` with action `tag`: the use's own (`def:tag`), else the object's.
pub fn step_in_for(def: &str, tag: &str) -> Option<&'static StepIn> {
    let of = STEP_IN_OF.get(def)?;
    of.uses.get(tag).or(of.all.as_ref())
}

/// How far (s) into someone else's round on the same thing one stepped in may still start theirs (`inTurn`).
pub const LANE_SYNC: f64 = 0.4;
/// Stepping in (m/s, game time) and out again (s).
pub const STEP_IN_SPEED: f64 = 1.05;
pub const STEP_OUT_S: f64 = 1.1;
/// Walking in (`Characters.walksIn`): a step of more than `min` m that sim-core makes a standing resident take in one
/// tick is walked, at `pace` of the walk's own speed for the body, then they turn to the way sim-core faces them (up
/// to `turn` s). Round a built-in chair, to or from a tile behind it, by a corner `side` m to its side.
pub struct WalkIn {
    pub min: f64,
    pub pace: f64,
    pub turn: f64,
    pub side: f64,
}
pub const WALK_IN: WalkIn = WalkIn {
    min: 0.25,
    pace: 0.8,
    turn: 0.8,
    side: 0.55,
};
/// Showers with a door: seconds of standing while it slides open before stepping in (`in_`), and when the use ends
/// before stepping out, through the opening (`door`: its middle, m to the shower's right of its middle and ahead of it).
pub struct WalkWait {
    pub in_: f64,
    pub out: f64,
    pub door: [f64; 2],
}
pub fn walk_wait(def: &str) -> Option<WalkWait> {
    (def == "shower").then_some(WalkWait {
        in_: 0.7,
        out: 0.7,
        door: [0.21, 0.45],
    })
}
/// Over a rim (`StepIn.over`): up on it from this far (m) either side.
pub const STEP_OVER: f64 = 0.3;

/// Rides, sat astride with the hands on the grips: the clip for the rider's height, in time with the ride's loop
/// (`sync`: the swing's pumping legs).
#[derive(Clone, Debug)]
pub struct Ride {
    pub sizes: Vec<(String, f64)>,
    pub sync: bool,
}
fn ride_of<F>(s: &[Size<F>], sync: bool) -> Ride {
    Ride {
        sizes: s.iter().map(|z| (z.clip.clone(), z.min)).collect(),
        sync,
    }
}
/// Rides sat astride, in a frame (`walksIn`: not walked onto).
pub const STRADDLED: [&str; 3] = ["rockingHorse", "springRider", "seesaw"];
pub fn ride(def: &str) -> Option<Ride> {
    Some(match def {
        "rockingHorse" => ride_of(&RIDE_HORSE, false),
        "springRider" => ride_of(&RIDE_SPRING, false),
        "seesaw" => ride_of(&RIDE_SEESAW, false),
        "merryGoRound" => ride_of(&RIDE_ROUND, false),
        "swingSet" => ride_of(&RIDE_SWING, true),
        // (Sat on its seat, which carries them; the stroke in time with its `stroke` loop.)
        "rowingMachine" => ride_of(&ROW, true),
        _ => return None,
    })
}
/// The upper bunk's ladder: getting into the upper bunk the sleeper climbs up it from the tile in front of the foot
/// end and lies down (`up`), and getting up climbs back down it to the tile (`down`), the clip for their height. Both
/// are made in the bed's frame; faded in from standing over `fade` s; to and from lying over `lie` s.
pub struct BunkLadder {
    pub fade: f64,
    pub lie: f64,
}
pub const BUNK_LADDER: BunkLadder = BunkLadder {
    fade: 0.3,
    lie: 0.12,
};
/// The clips of the ladder's `up` and `down`, by size (clip name, shortest resident).
pub fn bunk_up() -> Vec<(String, f64)> {
    BUNK_UP.iter().map(|z| (z.clip.clone(), z.min)).collect()
}
pub fn bunk_down() -> Vec<(String, f64)> {
    BUNK_DOWN.iter().map(|z| (z.clip.clone(), z.min)).collect()
}
/// A baby in the crib plays its own lying clips, asleep or awake, at their own speed; crossfaded over `BABY_LIE_FADE`
/// s when the baby falls asleep or wakes.
pub const BABY_LIE_ASLEEP: &str = "babyLieAsleep";
pub const BABY_LIE_AWAKE: &str = "babyLieAwake";
pub const BABY_LIE_FADE: f64 = 1.6;
/// Every lying clip (`lie`, the side lies of the window seat and the daybed, and the baby's).
pub fn is_lying(key: &str) -> bool {
    ["lie", "lieCurl", "lieSide", BABY_LIE_ASLEEP, BABY_LIE_AWAKE].contains(&key)
}
/// A cuddle at the crib (action `cuddle`): the grown-up steps up to the rail, leans over it and lifts the baby out,
/// holds them cradled in the arms rocking gently, and near the end lays them back down; the sim keeps the baby in
/// the crib throughout (render only). `pick` / `put`: seconds of animation for picking up and putting back; `rail`:
/// the rail's distance from the baby lying in the crib; `reach`: the feet's distance from it while reaching in,
/// `clear` while holding the baby; `lean`: the bend over the rail (rad, for a grown-up of `height` m; taller ones bend
/// further), `arms` the arms' angle forward of it.
pub struct Cuddle {
    pub pick: f64,
    pub put: f64,
    pub rail: f64,
    pub reach: f64,
    pub clear: f64,
    pub lean: f64,
    pub height: f64,
    pub arms: f64,
}
pub const CUDDLE: Cuddle = Cuddle {
    pick: 2.6,
    put: 2.4,
    rail: 0.25,
    reach: 0.22,
    clear: 0.52,
    lean: 0.9,
    height: 1.7,
    arms: 0.4,
};
/// Carrying a baby (sim-core `carry.rs`): the grown-up lifts them out of the crib as for a cuddle (fitted into the
/// sim's `lift` game minutes), carries them cradled in the arms on the way, and lays them from the arms into the high
/// chair (or back in the crib) as the cuddle puts them back, in the next `lift` minutes.
pub const CARRY_LIFT: f64 = 1.5;
/// Changing the baby at the crib (action `change`): the carer, standing at the changing table beside the cot, lifts
/// the baby out of the cot (as `CUDDLE`), lays them on the changing pad across it, the head to the right, works at
/// them there and near the end lifts them back into the cot; render only. `pad`: the pad's top (m), `back`: its middle
/// behind the crib's middle (m, along its facing), `turn`: the baby turned on the pad (rad, about the vertical).
pub struct Change {
    pub pad: f64,
    pub back: f64,
    pub turn: f64,
}
pub const CHANGE: Change = Change {
    pad: 0.865,
    back: -0.19,
    turn: -std::f64::consts::FRAC_PI_2,
};
/// The held baby: its middle forward of the forearms' (body scale of the one holding them) and its back above them
/// (its own); its head end raised (rad) and turned towards the one holding them.
pub struct Cradle {
    pub forward: f64,
    pub lift: f64,
    pub tilt: f64,
    pub roll: f64,
}
pub const CRADLE: Cradle = Cradle {
    forward: 0.08,
    lift: -0.03,
    tilt: 0.22,
    roll: -0.55,
};
/// A held guitar: where its body rests, from the spine's base (m, body scale 1: out to the front, to the right, up;
/// `up_short` more for a short one, held higher), and how far up the instrument that is (its share of the
/// instrument's height). Instruments `short` m long and shorter are held as short, `long` and longer as long.
pub struct Guitar {
    pub out: f64,
    pub right: f64,
    pub up: f64,
    pub up_short: f64,
    pub body: f64,
    pub short: f64,
    pub long: f64,
}
pub const GUITAR: Guitar = Guitar {
    out: 0.17,
    right: 0.08,
    up: -0.03,
    up_short: 0.12,
    body: 0.27,
    short: 0.7,
    long: 0.9,
};
/// Playing a guitar or a ukulele (`strumShort` for a short one).
pub const STRUM: [&str; 1] = ["strum"];
pub const STRUM_SHORT: [&str; 1] = ["strumShort"];
/// A use sequence of the idle alone, and of pushing (a mop).
pub const IDLE_ONLY: [&str; 1] = ["idle"];
pub const PUSH_ONLY: [&str; 1] = ["push"];
/// Seconds the towel stays on after a shower without a step out of it (`toweled`).
pub const TOWEL_OUT: f64 = 0.8;
/// Things stood on holding their grips (content `stand`): the vibration plate, its clip in a size per height.
pub fn gripped(def: &str) -> Option<Vec<(String, f64)>> {
    (def == "lazy.vibePlate").then(|| PLATE_HOLD.iter().map(|z| (z.clip.clone(), z.min)).collect())
}
/// Relaxing on foot: standing about, the arms folded now and then.
pub const RELAX_STAND: [&str; 2] = ["idle", "foldArms"];
/// Showering, a grown-up's and a child's.
pub const SHOWER_ONLY: [&str; 1] = ["shower"];
pub const SHOWER_SMALL: [&str; 1] = ["showerChild"];
/// A use sequence of one clip in sizes (the tallest first): the size for the user's height (m).
fn sized<F>(sizes: &[Size<F>], height: f64) -> Vec<String> {
    let found = sizes
        .iter()
        .find(|z| height >= z.min)
        .unwrap_or(&sizes[sizes.len() - 1]);
    vec![found.clip.clone()]
}
/// Crouched down (to hug the teddy).
pub const CROUCH_ONLY: [&str; 1] = ["crouch"];
/// Seated objects whose activity uses the hands on a desk / keys.
pub fn sit_hands(def: &str) -> bool {
    ["computerDesk", "piano"].contains(&def)
}
/// Standing object use: clip sequence (looped).
pub fn use_seq(def: &str) -> Option<&'static [&'static str]> {
    Some(match def {
        "fridge" => &["interact", "eat", "eat"],
        "sink" => &["interact"],
        "shower" => &["interact", "idle"],
        "tv" => &["foldArms"],
        "bookshelf" => &["interact", "phone", "phone"],
        "plant" => &["water"],
        "flowerbed" => &["kneel"],
        "treadmill" => &["jog"],
        "easel" => &["interact"],
        "mirror" => &["talk"],
        "workbench" => &["interact", "pickUp"],
        "telescope" => &["rail"],
        "tree" => &["idle"],
        _ => return None,
    })
}
/// Per finger and per joint (knuckle, middle, tip): share of the hand pose's opening (see `fingerMask`).
pub fn finger_open(finger: &str) -> Option<f64> {
    Some(match finger {
        "index" => 1.0,
        "middle" => 0.93,
        "ring" => 0.86,
        "pinky" => 0.8,
        "thumb" => 0.9,
        "fingers" => 1.0,
        _ => return None,
    })
}
pub const JOINT_OPEN: [f64; 3] = [0.78, 0.9, 1.0];
/// Finger pose: 0 = the clip's grip, 1 = open hand (rest pose).
pub struct Hands {
    pub grip: f64,
    pub hold: f64,
    pub relaxed: f64,
    /// Standing at rest: fingers loosely open along the thighs.
    pub rest: f64,
    pub keys: f64,
    pub open: f64,
}
pub const HANDS: Hands = Hands {
    grip: 0.1,
    hold: 0.35,
    relaxed: 0.6,
    rest: 0.78,
    keys: 0.75,
    open: 0.85,
};

/// How a prop is held (`HandProp.grip`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropGrip {
    Level,
    Hand,
    Face,
    Line,
    Bite,
    Cue,
    Ball,
    Aim,
    Span,
}

/// A prop in the hand (G-70), drawn by `residents` `writeHand` while the use goes on: a `tool.*` model, held by its
/// `grip` (see the TS's list: `level`, `hand`, `face`, `line`, `bite`, `cue`, `aim`, `span`, `ball`). `hand`: the hand
/// that holds it, `r` (the default) or `l`. `clips`: only while one of these plays (the clip, or the upper layer
/// seated), and only in `during` of it (shares of its length). Drawn the size of the hands (children's smaller), never
/// while walking, talking, sitting down or getting up.
#[derive(Clone, Debug, PartialEq)]
pub struct HandProp {
    pub key: &'static str,
    pub grip: PropGrip,
    pub hand: Option<char>,
    pub at: Option<[f64; 3]>,
    pub turn: Option<[f64; 3]>,
    pub sip: bool,
    pub clips: Vec<String>,
    pub during: Vec<[f64; 2]>,
    /// Taken from the object, where it is drawn at rest (`REST_PROPS`): gone from there while it is in the hand.
    pub rest: bool,
    /// With `aim`: how far its tip is from its foot (m: a bottle's teat), which it reaches to the point with.
    pub reach: Option<f64>,
    /// Seed scattered from it: the ground birds come down to it.
    pub feeds: bool,
}

fn hp(key: &'static str, grip: PropGrip) -> HandProp {
    HandProp {
        key,
        grip,
        hand: None,
        at: None,
        turn: None,
        sip: false,
        clips: Vec::new(),
        during: Vec::new(),
        rest: false,
        reach: None,
        feeds: false,
    }
}
impl HandProp {
    fn at(mut self, at: [f64; 3]) -> HandProp {
        self.at = Some(at);
        self
    }
    fn turn(mut self, t: [f64; 3]) -> HandProp {
        self.turn = Some(t);
        self
    }
    fn sip(mut self) -> HandProp {
        self.sip = true;
        self
    }
    fn clips(mut self, c: &[&str]) -> HandProp {
        self.clips = c.iter().map(|s| s.to_string()).collect();
        self
    }
    fn clip_list(mut self, c: Vec<String>) -> HandProp {
        self.clips = c;
        self
    }
    fn during(mut self, d: Vec<[f64; 2]>) -> HandProp {
        self.during = d;
        self
    }
}

/// The props in hand, by what they are (`ACTIONS[tag].prop` picks one).
pub static PROPS: LazyLock<BTreeMap<&'static str, HandProp>> = LazyLock::new(|| {
    use PropGrip::*;
    let bite = |key: &'static str| hp(key, Bite).at([0.0, 0.004, 0.04]).clips(&["eatFork"]);
    let tool = |key: &'static str, turn: [f64; 3]| hp(key, Hand).at([0.0; 3]).turn(turn);
    let mut m: Vec<(&'static str, HandProp)> = vec![
        (
            "book",
            hp("tool.book", Face)
                .at([0.0, 0.012, 0.03])
                .clips(&["lantern"]),
        ),
        (
            "phoneEar",
            hp("tool.phone", Hand)
                .at([-0.012, 0.0, -0.02])
                .turn([90.0, -90.0, 0.0])
                .clips(&["phone"]),
        ),
        (
            "phoneHeld",
            hp("tool.phone", Face)
                .at([0.0, 0.012, 0.0])
                .clips(&["phoneText"]),
        ),
        ("mug", hp("tool.mug", Level).at([-0.06, -0.045, 0.01]).sip()),
        (
            "glass",
            hp("tool.glass", Level).at([-0.035, -0.05, 0.01]).sip(),
        ),
        (
            "wine",
            hp("tool.wineGlass", Level).at([-0.03, -0.1, 0.01]).sip(),
        ),
        (
            "can",
            hp("tool.can", Level).at([-0.035, -0.055, 0.01]).sip(),
        ),
        (
            "shaker",
            hp("tool.shaker", Line)
                .at([0.0, -0.08, 0.035])
                .clips(&["shake"]),
        ),
        (
            "fork",
            hp("tool.fork", Bite)
                .at([0.0, 0.004, 0.0])
                .clips(&["eatFork"]),
        ),
        (
            "spoon",
            hp("tool.spoon", Bite)
                .at([0.0, 0.004, 0.0])
                .clips(&["eatFork"]),
        ),
        (
            "chopsticks",
            hp("tool.chopsticks", Bite)
                .at([0.0, 0.004, -0.02])
                .clips(&["eatFork"]),
        ),
        // (The ice cream cart's flat wooden spoon; the cup has none of its own.)
        (
            "paddle",
            hp("tool.paddle", Bite)
                .at([0.0, 0.004, 0.0])
                .clips(&["eatFork"]),
        ),
        // A drink served at the table as a plate is (`SIPPED`): the glass itself to the lips, as a cup is.
        (
            "smoothie",
            hp("item.smoothie", Level).at([-0.04, -0.06, 0.01]).sip(),
        ),
        (
            "coin",
            hp("tool.coin", Hand)
                .at([-0.01, -0.02, 0.0])
                .turn([0.0, 0.0, 90.0])
                .clips(&["toss"])
                .during(vec![[0.0, TOSS_LET_GO]]),
        ),
        (
            "jarCoin",
            hp("tool.coin", Hand)
                .at([-0.01, -0.02, 0.0])
                .turn([0.0, 0.0, 90.0])
                .clips(&["interact"])
                .during(vec![[0.0, 0.45]]),
        ),
        (
            "seed",
            HandProp {
                hand: Some('l'),
                feeds: true,
                ..hp("tool.seedBag", Level).at([0.0, 0.01, 0.0])
            },
        ),
        (
            "dart",
            hp("tool.dart", Hand)
                .at([0.0; 3])
                .turn([0.0, 180.0, 0.0])
                .clips(&["dartThrow"])
                .during(dart_in_hand().to_vec()),
        ),
        (
            "bat",
            hp("tool.bat", Hand)
                .at([0.0; 3])
                .turn([0.0, 0.0, 90.0])
                .clips(&["pingPong"]),
        ),
        (
            "cue",
            hp("tool.cue", Cue)
                .at([0.0, 0.0, 0.32])
                .clip_list(POOL.iter().map(|z| z.clip.clone()).collect()),
        ),
        // The rest of G-70: the tools, the post box's card, the basketball.
        (
            "wateringCan",
            hp("tool.wateringCan", Level).at([0.0, -0.262, 0.0]),
        ),
        // Held by its handle's middle, 13.8 cm over its soleplate, the point ahead.
        ("iron", hp("tool.iron", Level).at([0.0, -0.138, 0.0])),
        ("secateurs", tool("tool.secateurs", [0.0; 3])),
        ("paintbrush", tool("tool.paintbrush", [90.0, 0.0, 0.0])),
        ("chalk", tool("tool.chalk", [90.0, 0.0, 0.0])),
        ("postcard", tool("tool.postcard", [90.0, 0.0, 0.0])),
        (
            "receiver",
            HandProp {
                rest: true,
                ..hp("tool.receiver", Span)
                    .at([0.0, 0.02, 0.0])
                    .clips(&["phone"])
            },
        ),
        ("pen", tool("tool.pen", [90.0, 0.0, 0.0])),
        ("pencil", tool("tool.pencil", [90.0, 0.0, 0.0])),
        ("marker", tool("tool.marker", [90.0, 0.0, 0.0])),
        (
            "babyBottle",
            HandProp {
                reach: Some(0.171),
                ..hp("tool.babyBottle", Aim)
            },
        ),
        (
            "basketball",
            hp("tool.basketball", Ball).clip_list(
                SHOT.iter()
                    .chain(STREET_SHOT.iter())
                    .map(|z| z.clip.clone())
                    .collect(),
            ),
        ),
        // Cooking (2026-11-03): the step's tool in the right hand at the station (the board, the pot, the grill, the bowl).
        ("knife", tool("tool.knife", [134.0, -46.0, 9.0])),
        (
            "woodenSpoon",
            tool("tool.woodenSpoon", [-175.0, 28.0, 118.0]),
        ),
        ("spatula", tool("tool.spatula", [87.0, 45.0, 69.0])),
        ("whisk", tool("tool.whisk", [178.0, 28.0, 118.0])),
        // Bites of what is eaten by hand at the table (`BITES`), from the hand to the mouth as the fork is.
        ("biteSandwich", bite("tool.biteSandwich")),
        ("biteToast", bite("tool.biteToast")),
        ("bitePizza", bite("tool.bitePizza")),
        ("biteCookie", bite("tool.biteCookie")),
        ("biteBurger", bite("tool.biteBurger")),
        ("biteHotDog", bite("tool.biteHotDog")),
        ("biteCracker", bite("tool.biteCracker")),
        ("biteCroissant", bite("tool.biteCroissant")),
        ("biteCrisps", bite("tool.biteCrisps")),
        ("biteApple", bite("item.apple")),
    ];
    m.sort_by_key(|(k, _)| *k);
    m.into_iter().collect()
});

fn prop(name: &str) -> &'static HandProp {
    &PROPS[name]
}

/// Items a use holds (content `holds`, the snapshot's `held` and `plate`) that are drawn as the prop in the hand, not
/// carried: the baby's bottle, fed with the baby in the arms.
pub fn prop_item(item: &str) -> bool {
    item == "babyBottle"
}
/// Props drawn on an object at rest by code, not in its model, that a resident takes in hand while using it
/// (`HandProp.rest`): the phone box's receiver on its hook. `at` is where its origin is in the model (game axes, m),
/// `turn` how it is turned there (degrees about x, then y, then z).
pub struct RestProp {
    pub key: &'static str,
    pub at: [f64; 3],
    pub turn: [f64; 3],
}
pub fn rest_prop(def: &str) -> Option<RestProp> {
    (def == "phoneBooth").then_some(RestProp {
        key: "tool.receiver",
        at: [-0.1, 1.42, -0.31],
        turn: [-90.0, 0.0, 0.0],
    })
}
/// What a plate is eaten with at the table (`ACTIONS.eat`; content `items`): the rest by hand.
fn eaten_with(plate: &str) -> Option<&'static HandProp> {
    Some(match plate {
        "mealPlate" | "leftovers" | "pieSlice" | "cakeSlice" | "freshPlate" | "bbqPlate"
        | "tastingPlate" => prop("fork"),
        "iceCream" => prop("spoon"),
        "iceCreamCone" => prop("paddle"),
        "noodles" => prop("chopsticks"),
        _ => return None,
    })
}
/// Whether `plate` (content `items`) is eaten with a fork: then eating sounds of cutlery (`audio/world.ts`).
pub fn eaten_with_fork(plate: &str) -> bool {
    eaten_with(plate).is_some_and(|p| p.key == "tool.fork")
}
/// What is eaten by hand at the table (content `items`), a bite of it in the right hand (`bite_of`): the rest of it
/// stays on the plate, as what is eaten with a fork does.
fn bites(plate: &str) -> Option<&'static HandProp> {
    Some(prop(match plate {
        "sandwich" | "shopSandwich" => "biteSandwich",
        "toast" => "biteToast",
        "pizzaSlice" => "bitePizza",
        "treatPlate" | "snack" => "biteCookie",
        "takeout" => "biteBurger",
        "cheeseBoard" => "biteCracker",
        "hotDog" => "biteHotDog",
        "fruit" => "biteApple",
        "pastry" => "biteCroissant",
        "crisps" => "biteCrisps",
        _ => return None,
    }))
}
/// Drinks served at the table as a plate is: the glass in the right hand, sipped from (`drink`, held between sips:
/// `holdCup`). The one on the table stays, as the plate does under a bite.
fn sipped(plate: &str) -> Option<&'static HandProp> {
    (plate == "smoothie").then(|| prop("smoothie"))
}
/// What is itself the food, not a plate of it: carried, it goes to the mouth as it is, with nothing in the other hand.
fn whole(plate: &str) -> bool {
    ["hotDog", "fruit", "pastry", "crisps", "smoothie"].contains(&plate)
}
/// What is in the right hand for a bite of `plate` (content `items` id), `carried` in the hand or on the table: its
/// cutlery, else a bite of it (not of a thing `whole` carried); then the bite is `eatFork`, the hand a fork's length
/// off the mouth, and a plate carried is on the left palm.
pub fn bite_of(plate: &str, carried: bool) -> Option<&'static HandProp> {
    if let Some(w) = eaten_with(plate) {
        return Some(w);
    }
    if carried && whole(plate) {
        return None;
    }
    bites(plate).or_else(|| sipped(plate))
}
/// The clip a bite of `plate` plays in place of `eat` (`carried` as for `bite_of`): `drink` for a drink in the hand,
/// `eatFork` for the fork or a bite, else `eat` (the hand, or what it holds, to the mouth).
pub fn eat_clip(plate: &str, carried: bool) -> &'static str {
    match bite_of(plate, carried) {
        None => "eat",
        Some(p) if p.sip => "drink",
        Some(_) => "eatFork",
    }
}
/// What an action tag animates (`layout.actions`, from the content's `animations`), and per manner (`manner`: what
/// differs, done that way at a thing): `stand`: clip sequence while standing at the object (looped; looping clips play
/// ~4 s per step); `sit`: seated clip (default `sit`); `upper`: upper-body layer while seated (`eat` and `drink` play
/// now and then; '' for none); `hands`: finger pose; `between`: seated, the upper layer between the now-and-then `eat`
/// or `drink`; `prop`: what is in the hand. Procedural layers on top (reclining, instruments, gazes, ...) are in
/// `activityPose`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionAnim {
    pub stand: Option<Vec<String>>,
    pub sit: Option<String>,
    pub upper: Option<String>,
    pub hands: Option<f64>,
    pub between: Option<&'static str>,
    pub prop: Option<&'static HandProp>,
}

fn seq(c: &[&str]) -> Option<Vec<String>> {
    Some(c.iter().map(|s| s.to_string()).collect())
}

/// The animation of action `tag` done in manner `how` (the object's content `how[tag]`, '' for none; an unknown one:
/// the tag's own) for a resident `height` (m), eating `plate` (content `items` id, '' for none), `seated` and `carried`
/// (what they eat in the hand, not on the table before them). None for a tag it doesn't know.
pub fn action(
    tag: &str,
    how: &str,
    height: f64,
    plate: &str,
    seated: bool,
    carried: bool,
) -> Option<ActionAnim> {
    let mut act = own_action(tag, height, plate, carried)?;
    let _ = seated;
    if let Some(m) = manner(how, height) {
        act.stand = m.stand.or(act.stand);
        act.sit = m.sit.map(String::from).or(act.sit);
        act.upper = m.upper.map(String::from).or(act.upper);
        act.hands = m.hands.or(act.hands);
        if let Some(p) = m.prop {
            act.prop = p;
        }
    }
    Some(act)
}

/// A manner (content `how`, by action tag: `"how": {"bake": "low"}`): how a thing is used, laid over the tag's own
/// entry (`action`). A new thing picks a manner; only a new manner needs code. (Fitted clips, the body touching the
/// thing, stay by the object: `step_in`, `ride`.) `prop`: Some(None) takes the tag's prop out of the hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manner {
    pub stand: Option<Vec<String>>,
    pub sit: Option<&'static str>,
    pub upper: Option<&'static str>,
    pub hands: Option<f64>,
    pub prop: Option<Option<&'static HandProp>>,
}

/// Every manner's name, in `manner`'s order.
pub const MANNERS: [&str; 50] = [
    "low",
    "high",
    "floor",
    "rack",
    "waist",
    "soil",
    "bough",
    "staked",
    "raised",
    "watering",
    "mist",
    "upright",
    "counter",
    "hair",
    "warm",
    "darts",
    "bat",
    "cue",
    "grip",
    "crouch",
    "open",
    "seed",
    "wish",
    "coin",
    "chest",
    "press",
    "shoes",
    "handsFree",
    "punch",
    "workout",
    "hoop",
    "stretch",
    "knees",
    "push",
    "laundry",
    "iron",
    "wine",
    "can",
    "glass",
    "shaker",
    "noCup",
    "pencil",
    "brush",
    "chalk",
    "marker",
    "post",
    "near",
    "board",
    "screen",
    "receiver",
];

/// Manner `how` for a resident `height` (m) tall; None for '' or a name that isn't one.
pub fn manner(how: &str, height: f64) -> Option<Manner> {
    let hs = HANDS;
    let m = Manner::default;
    let st = |c: &[&str]| Manner {
        stand: seq(c),
        ..m()
    };
    let held = |p: &str| Manner {
        prop: Some(Some(prop(p))),
        ..m()
    };
    let none = Some(None);
    Some(match how {
        // Bent down to an oven under the hob (`bake`).
        "low" => st(&["pickUp", "idle", "foldArms", "idle"]),
        // Up to a thing on the wall at head height, no squat to the floor (`fetch`: the wall cupboards, each with its
        // putting away, `CUPBOARD_OF`; the coat hooks).
        "high" => st(&["interact", "idle"]),
        // Down on the floor at it (`play`: toys at the box, as the play mat and the doll house).
        "floor" => st(&["kneel"]),
        // Bent down to a dishwasher's lower rack its open door slides out, not at the worktop, a thing put in or taken
        // out each time (`wash`, `clean`).
        "rack" => Manner {
            stand: seq(&["pickUp", "interact", "pickUp", "idle"]),
            hands: Some(hs.hold),
            ..m()
        },
        // Garden (`tend`, `harvest`, `smell`, `water`, `garden`, `prune`): a waist-high thing leant over standing (the
        // greenhouse's staging, the herb planters, the compost bin; flowers that bloom above about 0.7 m, a bloom held
        // to the nose), not crouched under; crops picked down at the soil (strawberries, pumpkins, a meadow's flowers),
        // the `plant` clip's crouch; a fruit tree's crop reached up for in its low boughs (`pickHigh*`, by height); the
        // staked tomatoes tied up standing; a raised bed's soil bent over; a house plant watered from a can; misted, no
        // can (the terrarium, the bonsai's leaves, the hose reel's nozzle mimed).
        "waist" => st(&["pick"]),
        "soil" => st(&["plant", "kneel"]),
        "bough" => Manner {
            stand: Some(sized(&PICK_HIGH, height)),
            ..m()
        },
        "staked" => st(&["harvest", "water"]),
        "raised" => st(&["harvest"]),
        "watering" => Manner {
            stand: seq(&["water"]),
            prop: Some(Some(prop("wateringCan"))),
            ..m()
        },
        "mist" => Manner {
            stand: seq(&["water"]),
            prop: none,
            ..m()
        },
        // Standing at it, the hands at work at its height, no stoop to the floor (`garden` at the bird feeder's box on
        // its post; `tinker` at the longcase clock's trunk door; `relax` beside the massage table, the hands at work on
        // the one lying there); at an appliance on a counter (`cook` at the microwave, the toaster).
        "upright" => st(&["interact", "spell"]),
        "counter" => st(&["spell", "interact"]),
        // Seated at the dressing table, getting ready (`wash`): brushing the hair in the mirror (clips/self_.rs).
        "hair" => Manner {
            upper: Some("brushHair"),
            hands: Some(hs.grip),
            ..m()
        },
        // At a fire on foot (`relax`), warming the hands at it, held out to it and rubbed.
        "warm" => st(&["warmHands"]),
        // Games (`play`): darts thrown and the table-tennis bat swung (mimed, closed hands: clips/games.rs); the pool
        // table's cue and the foosball rods gripped (their clips in `step_in`); crouched at the low train table.
        "darts" => Manner {
            stand: seq(&["dartThrow"]),
            hands: Some(hs.grip),
            prop: Some(Some(prop("dart"))),
            ..m()
        },
        "bat" => Manner {
            stand: seq(&["pingPong"]),
            hands: Some(hs.grip),
            prop: Some(Some(prop("bat"))),
            ..m()
        },
        "cue" => Manner {
            hands: Some(hs.grip),
            prop: Some(Some(prop("cue"))),
            ..m()
        },
        "grip" => Manner {
            hands: Some(hs.grip),
            ..m()
        },
        "crouch" => st(&["crouch"]),
        // Open hands (`exercise` on the yoga mat, its clip in `step_in`).
        "open" => Manner {
            hands: Some(hs.open),
            ..m()
        },
        // On a park bench (`feed`), seed scattered for the birds from a bag on the lap.
        "seed" => Manner {
            upper: Some("scatter"),
            prop: Some(Some(prop("seed"))),
            ..m()
        },
        // A coin tossed in for a wish (`look` at the town fountain), or put in (`idle` at the giving jar).
        "wish" => Manner {
            stand: seq(&["toss", "idle", "foldArms"]),
            prop: Some(Some(prop("coin"))),
            ..m()
        },
        "coin" => Manner {
            stand: seq(&["interact", "idle"]),
            prop: Some(Some(prop("jarCoin"))),
            ..m()
        },
        // Into the chest freezer (`fetch`): the lid lifted, bent over the rim and down into the well, up again, the lid
        // let down (clips/reach.rs, by height, from `stand_back`).
        "chest" => Manner {
            stand: Some(sized(&CHEST, height)),
            ..m()
        },
        // The doorbell rung (`knock`): a short press with the fingertips, by height, up at the wall (`step_in`).
        "press" => Manner {
            stand: Some(sized(&PRESS, height)),
            hands: Some(hs.open),
            ..m()
        },
        // Sat on a bench putting shoes on (`sit` at the hall stand): bent down tying each in turn (clips/seated.rs).
        "shoes" => Manner {
            sit: Some("sitTieShoes"),
            hands: Some(hs.hold),
            ..m()
        },
        // Nothing in the hand (`prune` at the bonsai, shaped with wire by hand; `read` at the cookbook lectern, whose
        // book is the lectern's; `phone` at the shortwave radio's microphone).
        "handsFree" => Manner { prop: none, ..m() },
        // Sport (`exercise`): punching a bag; a fitness game's dance and punches; shooting at a hoop, the basketball in
        // the hands; stretching (and, `choose`, bouncing and vibrating): the idle with `activityPose` on top.
        "punch" => st(&["punchJab", "punchCross"]),
        "workout" => st(&["dance", "punchJab", "punchCross"]),
        "hoop" => Manner {
            stand: seq(&["pickUp", "interact"]),
            prop: Some(Some(prop("basketball"))),
            ..m()
        },
        "stretch" => st(&["idle"]),
        // Seated with the instrument held upright between the knees, not at the desk-hands clip (`music`: a cello).
        "knees" => Manner {
            sit: Some("sit"),
            ..m()
        },
        // Cleaning (`clean`): a mower or a mop pushed; laundry sorted, loaded and lifted out; ironing, the iron in the
        // hand (the board's own hidden meanwhile, its `iron_off`).
        "push" => st(&["push"]),
        "laundry" => st(&["spell", "interact", "pickUp"]),
        "iron" => Manner {
            stand: seq(&["stir"]),
            prop: Some(Some(prop("iron"))),
            ..m()
        },
        // What is drunk from (`drink`, else a mug): wine from a glass, a cold drink from the can, at a bar a tumbler; a
        // cocktail mixed in a shaker (the `shake` clip); none at the drinking fountain.
        "wine" => held("wine"),
        "can" => held("can"),
        "glass" => held("glass"),
        "shaker" => Manner {
            stand: seq(&["shake"]),
            prop: Some(Some(prop("shaker"))),
            ..m()
        },
        "noCup" => Manner {
            stand: seq(&["drink", "idle", "idle"]),
            prop: none,
            ..m()
        },
        // What is written, drawn and painted with (`write`, `paint`; else a pen, or nothing): a pencil at the
        // children's desks and their little table, a brush at an easel, chalk at the chalkboard, a marker at the
        // whiteboard; a card posted at the post box or read at the letterbox (`read`).
        "pencil" => held("pencil"),
        "brush" => held("paintbrush"),
        "chalk" => held("chalk"),
        "marker" => held("marker"),
        "post" => held("postcard"),
        // Writing desks with their chair built in close, the top only about 0.3 m ahead of the hips: written at with
        // the hands nearer (`sitHandsNear`), on the top, not through its front.
        "near" => Manner {
            sit: Some("sitHandsNear"),
            ..m()
        },
        // A notice board or the taxi rank's fares (`read`) read looking at them, not at a book in the hands.
        "board" => st(&["idle"]),
        // Calls (`phone`) made to a screen, talked to, hands free, not with a phone at the ear; in the phone box with
        // its receiver (its model's, `rest_prop`: a part of its own would be a fifth draw call).
        "screen" => Manner {
            sit: Some("sitTalk"),
            upper: Some(""),
            prop: none,
            ..m()
        },
        "receiver" => held("receiver"),
        _ => return None,
    })
}

/// The tag's own animation (`action` without a manner).
fn own_action(tag: &str, height: f64, plate: &str, carried: bool) -> Option<ActionAnim> {
    let hs = HANDS;
    let a = |hands: f64| ActionAnim {
        hands: Some(hands),
        ..ActionAnim::default()
    };
    let st = |c: &[&str], hands: f64| ActionAnim {
        stand: seq(c),
        hands: Some(hands),
        ..ActionAnim::default()
    };
    Some(match tag {
        // (With a fork, a spoon or chopsticks, for what wants them, or a bite of what is eaten by hand (`bite_of`),
        // seated at the table or standing with the plate on the left palm: the bite is `eatFork` (`eat_clip`), the
        // plate held in front between bites standing (`holdPlate`); a drink served as a plate sipped from its glass.)
        "eat" => ActionAnim {
            stand: seq(&["eat", "idle"]),
            upper: Some("eat".into()),
            hands: Some(hs.hold),
            prop: bite_of(plate, carried),
            ..ActionAnim::default()
        },
        // Sips from a mug (coffee, tea), spaced out.
        "drink" => ActionAnim {
            stand: seq(&["drink", "holdCup", "holdCup"]),
            upper: Some("drink".into()),
            between: Some("holdCup"),
            hands: Some(hs.hold),
            prop: Some(prop("mug")),
            ..ActionAnim::default()
        },
        "cook" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["spell", "interact", "spell", "pickUp"], hs.hold)
        },
        "wash" => ActionAnim {
            upper: Some(String::new()),
            ..st(&["spell", "interact"], hs.relaxed)
        },
        // Washing the hair, turning round, soaping, rinsing (clips/uses.rs; a child turns only the chest).
        "shower" => ActionAnim {
            stand: if height < SHOWER_CHILD {
                seq(&SHOWER_SMALL)
            } else {
                seq(&SHOWER_ONLY)
            },
            hands: Some(hs.open),
            ..ActionAnim::default()
        },
        "bath" | "sleep" | "nap" | "sit" => a(hs.open),
        "toilet" => a(hs.relaxed),
        "relax" => st(&RELAX_STAND, hs.open),
        "type" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["spell"], hs.keys)
        },
        // (At a desk with a pen.)
        "write" => ActionAnim {
            sit: Some("sitHands".into()),
            prop: Some(prop("pen")),
            ..st(&["interact", "spell"], hs.hold)
        },
        // (The book in the hands.)
        "read" => ActionAnim {
            upper: Some("lantern".into()),
            prop: Some(prop("book")),
            ..st(&["lantern"], hs.hold)
        },
        "watch" => st(&["foldArms", "idle"], hs.open),
        // Games (the arcade's panel): the hands busy at it.
        "play" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["spell"], hs.keys)
        },
        // Keys and drums on the desk-hands clip; a cello is held upright between the knees (`knees`).
        "music" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["spell"], hs.keys)
        },
        "paint" => st(&["spell", "interact", "spell"], hs.hold),
        // (The plate-smash bin, the bouldering wall and the yoga mat have their clips in `step_in`.)
        "exercise" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["jog"], hs.grip)
        },
        "run" => st(&["jog"], hs.grip),
        "lift" => st(&["pickUp"], hs.grip),
        "dance" => st(&["dance"], hs.relaxed),
        // At the mic stand (`step_in`), the hands free.
        "talk" | "sing" => st(&["talk"], hs.relaxed),
        "clean" => st(&["interact", "spell"], hs.hold),
        // Gardening, by task (older content and packs: `garden`).
        "water" => ActionAnim {
            prop: Some(prop("wateringCan")),
            ..st(&["water"], hs.hold)
        },
        // Kneeling at the soil.
        "tend" => st(&["kneel"], hs.relaxed),
        // The baby picked up out of the crib and held (`CUDDLE`); fed from a bottle at the crib.
        "cuddle" => ActionAnim {
            prop: if plate == "babyBottle" {
                Some(prop("babyBottle"))
            } else {
                None
            },
            ..st(&["idle"], hs.relaxed)
        },
        // Spoon-feeding the baby in the high chair, from beside it: the hand out to the baby's mouth and back.
        "feed" => ActionAnim {
            sit: Some("sit".into()),
            upper: Some(String::new()),
            ..st(&["interact", "idle", "interact", "spell"], hs.hold)
        },
        // At the changing table, the baby on the pad (`CHANGE`): the hands busy over them.
        "change" => st(&["interact", "spell"], hs.relaxed),
        "harvest" => st(&["harvest", "plant"], hs.hold),
        "prune" => ActionAnim {
            prop: Some(prop("secateurs")),
            ..st(&["interact", "spell", "interact"], hs.grip)
        },
        "garden" => st(&["harvest", "plant"], hs.hold),
        "tinker" => ActionAnim {
            sit: Some("sitHands".into()),
            ..st(&["interact", "spell", "pickUp"], hs.grip)
        },
        // (At the telescope bent down to its eyepiece: `step_in`.)
        "look" => st(&["idle", "foldArms"], hs.relaxed),
        // Down to low flowers / up into a tree's crown (`activityPose` turns the head).
        "smell" => st(&["crouch"], hs.relaxed),
        "admire" => st(&["idle", "foldArms"], hs.relaxed),
        // (A mobile at the ear.)
        "phone" => ActionAnim {
            sit: Some("sit".into()),
            upper: Some("phone".into()),
            prop: Some(prop("phoneEar")),
            ..st(&["phone"], hs.hold)
        },
        // Texting and scrolling (content `phone.actions[].anim`): the phone held in front, the head bowed over it, the
        // thumbs moving.
        "phoneScreen" => ActionAnim {
            sit: Some("sit".into()),
            upper: Some("phoneText".into()),
            prop: Some(prop("phoneHeld")),
            ..st(&["phoneText"], hs.hold)
        },
        "listen" => st(&["idle", "foldArms"], hs.open),
        "meditate" => st(&["idle"], hs.open),
        "idle" => st(&["idle"], hs.relaxed),
        // A visitor at the front door: a knock, then waiting.
        "knock" => st(&["interact", "idle"], hs.relaxed),
        // Cooking, step by step (content `recipes`): ingredients from the fridge, chopping on the board, stirring the
        // pan, turning things on the grill, putting a dish down.
        "fetch" => st(&["interact", "pickUp", "idle"], hs.hold),
        // (A knife on the board, a wooden spoon in the pot, a turner at the grill, a whisk in the bowl: `PROPS`.)
        "chop" => ActionAnim {
            prop: Some(prop("knife")),
            ..st(&["chop", "interact", "chop"], hs.grip)
        },
        "stir" => ActionAnim {
            prop: Some(prop("woodenSpoon")),
            ..st(&["stir", "interact", "stir"], hs.grip)
        },
        "flip" => ActionAnim {
            prop: Some(prop("spatula")),
            ..st(&["flip", "interact", "flip"], hs.grip)
        },
        // The dish set down on the table: bent over it, held at the top's height until it's let go (not a squat to the floor).
        "serve" => st(&["setDown"], hs.hold),
        // Batter stirred in a mixing bowl, pastry made (the bowl is drawn on the counter).
        "mix" => ActionAnim {
            prop: Some(prop("whisk")),
            ..st(&["stir", "interact", "stir"], hs.grip)
        },
        // A dish put in the oven or the microwave, then watched, bending to look in now and then: at chest height to an
        // oven tower's, a pizza oven's mouth or a microwave (down to a cooker's oven: `low`).
        "bake" => st(&["interact", "idle", "foldArms", "idle"], hs.relaxed),
        // Bought from a vendor at a cart, a stall or a counter, and served from behind it: once each, then standing by.
        "buy" => st(&["buy", "idle"], hs.hold),
        "sell" => st(&["sell", "idle"], hs.hold),
        _ => return None,
    })
}

/// The prop drawn on a station's top while a Sim works there (by action tag; held.py models). Nothing for a bake: the
/// dish is in the oven. Stirred in the stew pot they then carry away (`item.mealPot`), not a frying pan.
pub fn station_prop(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "chop" => "tool.board",
        "stir" => "item.mealPot",
        "flip" => "tool.grillFood",
        "mix" => "tool.mixingBowl",
        _ => return None,
    })
}
/// A place on a station, in its own frame: m to its right and forward of its middle, and the height it stands at.
pub type StationSpot = [f64; 3];
/// A station's place for a step: one, or one for each half of a station two cook at side by side (left, right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StationSpots {
    One(StationSpot),
    Two(StationSpot, StationSpot),
}
use StationSpots::{One, Two};

/// The place in `table` on `def` for a step `tag`, for a cook standing `side` m to the station's right of its middle
/// (`StationSpots`: the half they're on).
pub fn spot_on(spots: Option<StationSpots>, side: f64) -> Option<StationSpot> {
    match spots? {
        One(s) => Some(s),
        Two(l, r) => Some(if side < 0.0 { l } else { r }),
    }
}
/// Where on a station its prop goes, by object def and action tag (else the top's middle, a little towards the cook;
/// the cook steps in to it, `stationReach`): the pot on the front burner the cooker's clip lights, at its grate's or
/// glass's height; the board, the bowl and the food on the grill clear of what the model has on its top.
pub fn station_spots(def: &str, tag: &str) -> Option<StationSpots> {
    Some(match (def, tag) {
        ("stoveGas", "stir") => One([-0.26, 0.014, 0.891]),
        // (The front ring on the side of the knob that turns, glowing red while it's on.)
        ("stoveElectric", "stir") => One([-0.16, -0.02, 0.893]),
        ("rangeCooker", "stir") => One([0.0, 0.03, 0.911]),
        ("cooktopCounter", "stir") => One([0.16, 0.01, 0.954]),
        ("chefStove", "stir") => One([0.0, 0.0, 0.963]),
        // (The left ring, which glows; the board and the bowl at the free end of the top on the cook's half.)
        ("foodie.chefsIsland", "stir") => One([-0.145, 0.27, 0.908]),
        ("foodie.chefsIsland", "chop") => Two([-0.7, 0.32, 0.9], [0.7, 0.32, 0.9]),
        ("foodie.chefsIsland", "mix") => Two([-0.7, 0.3, 0.9], [0.7, 0.3, 0.9]),
        // (On the floured end of the worktop by the range.)
        ("kind.neighbourlyOven", "chop") => One([0.105, 0.0, 0.905]),
        ("kind.neighbourlyOven", "mix") => One([0.13, -0.01, 0.905]),
        ("breakfastCounter", "chop" | "mix") => One([0.28, 0.05, 0.95]),
        // (On its grate: it has no top of its own, `surface`, so these give the height.)
        ("grill", "flip" | "chop") => One([0.0, 0.06, 0.769]),
        // (Chopping on its free right counter, off the grate.)
        ("grillStation", "chop") => One([0.65, 0.0, 0.9]),
        ("grillStation", "flip") => One([0.0, -0.12, 0.914]),
        _ => return None,
    })
}
/// Station steps worked with the hands free (by action tag): what the cook carried in is put down on the station's
/// top beside its tool while chopping, mixing, stirring or grilling, and picked up again to move on; for a bake it's
/// in the oven, not drawn. `true`: on the top; false: in.
pub fn set_down(tag: &str) -> Option<bool> {
    Some(match tag {
        "chop" | "mix" | "stir" | "flip" => true,
        "bake" => false,
        _ => return None,
    })
}
/// Where on a station what the cook carried in is put down, by object def and action tag (else beside its tool,
/// `SET_DOWN_SIDE`): on a cool, free part of its top, clear of the lit burner, the grate and what the model has on it.
pub fn set_down_spots(def: &str, tag: &str) -> Option<StationSpots> {
    Some(match (def, tag) {
        ("stoveGas", "stir") => One([0.26, -0.22, 0.891]),
        ("stoveElectric", "stir") => One([0.15, -0.165, 0.89]),
        ("rangeCooker", "stir") => One([0.55, 0.03, 0.911]),
        ("cooktopCounter", "stir") => One([-0.16, -0.19, 0.954]),
        ("chefStove", "stir") => One([0.5, 0.03, 0.963]),
        // (Between the hob and the board on the cook's half.)
        ("foodie.chefsIsland", "stir") => One([-0.7, 0.29, 0.9]),
        ("foodie.chefsIsland", "chop" | "mix") => Two([-0.41, 0.32, 0.9], [0.41, 0.32, 0.9]),
        ("kind.neighbourlyOven", "chop" | "mix") => One([0.13, -0.31, 0.905]),
        ("breakfastCounter", "chop" | "mix") => One([-0.03, 0.06, 0.95]),
        ("grill", "flip" | "chop") => One([0.333, 0.333, 0.7]),
        ("grillStation", "chop") => One([0.65, -0.3, 0.9]),
        ("grillStation", "flip") => One([0.65, -0.12, 0.9]),
        _ => return None,
    })
}
/// How far (m) to the side of the station's tool a thing put down beside it stands.
pub const SET_DOWN_SIDE: f64 = 0.3;
/// How far (m, body scale) below the palms' centres a carried thing's base rests.
pub const HOLD_DROP: f64 = 0.02;
/// The palm centre's offset from the wrist (left hand, body scale) for sets without `grip`.
pub const DEFAULT_GRIP: [f64; 3] = [-0.023, -0.062, 0.0];
/// Looping clips in a use sequence play this long (s) per step.
pub const LOOP_STEP: f64 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every clip an action, a step in, a ride or a use plays is a clip the set bakes (the TS's `check:clips`).
    #[test]
    fn every_named_clip_exists() {
        let set = crate::characters::data::testing::set();
        let has = |c: &str| set.clips.get(c).is_some() || c.starts_with("turn");
        let mut missing = Vec::new();
        for tag in [
            "eat",
            "drink",
            "cook",
            "wash",
            "shower",
            "relax",
            "type",
            "write",
            "read",
            "watch",
            "play",
            "music",
            "paint",
            "exercise",
            "run",
            "lift",
            "dance",
            "talk",
            "clean",
            "water",
            "tend",
            "cuddle",
            "feed",
            "change",
            "harvest",
            "prune",
            "garden",
            "tinker",
            "look",
            "smell",
            "admire",
            "phone",
            "phoneScreen",
            "listen",
            "meditate",
            "idle",
            "knock",
            "fetch",
            "chop",
            "stir",
            "flip",
            "serve",
            "mix",
            "bake",
            "buy",
            "sell",
        ] {
            for how in std::iter::once("").chain(MANNERS) {
                for height in [1.12, 1.47, 1.77] {
                    let Some(a) = action(tag, how, height, "", false, false) else {
                        continue;
                    };
                    for c in a
                        .stand
                        .iter()
                        .flatten()
                        .chain(a.sit.iter())
                        .chain(a.upper.iter())
                    {
                        if !c.is_empty() && !has(c) {
                            missing.push(format!("{tag}/{how}: {c}"));
                        }
                    }
                }
            }
        }
        for (key, s) in step_in_entries() {
            for by in &s.by {
                for c in &by.clips {
                    if !has(c) {
                        missing.push(format!("{key}: {c}"));
                    }
                }
            }
        }
        for def in [
            "rockingHorse",
            "springRider",
            "seesaw",
            "merryGoRound",
            "swingSet",
            "rowingMachine",
        ] {
            for (c, _) in ride(def).unwrap().sizes {
                if !has(&c) {
                    missing.push(c);
                }
            }
        }
        assert!(missing.is_empty(), "clips that don't exist: {missing:?}");
    }

    #[test]
    fn eating_picks_the_bite() {
        assert_eq!(eat_clip("mealPlate", false), "eatFork");
        assert_eq!(eat_clip("smoothie", false), "drink");
        assert_eq!(eat_clip("smoothie", true), "eat");
        assert_eq!(eat_clip("unknown", false), "eat");
        assert!(eaten_with_fork("pieSlice") && !eaten_with_fork("iceCream"));
        let drunk = |how: &str| action("drink", how, 1.7, "", false, false).unwrap().prop;
        assert_eq!(drunk("wine").unwrap().key, "tool.wineGlass");
        assert_eq!(drunk("").unwrap().key, "tool.mug");
        assert!(drunk("noCup").is_none());
    }

    #[test]
    fn step_in_has_the_ts_keys() {
        assert!(step_in("poolTable").unwrap().sides);
        assert!(step_in("garden.apple:eat").is_some());
        assert_eq!(step_in_for("telescope", "look").unwrap().by.len(), 5);
        assert_eq!(
            step_in("climbingFrame").unwrap().by[0].clips,
            vec!["climb172a".to_string(), "climb172b".to_string()]
        );
        assert!(step_in_for("wallCabinet", "fetch").is_some());
        assert_eq!(step_in("ballPit").unwrap().over.unwrap().h, 0.4);
        assert_eq!(PROPS.len(), 45);
    }

    /// `ACTIONS` with its functions called, on a spread of tags, objects, heights and plates, and `STEP_IN`, against
    /// the TS's (tests/golden/make_misc.ts `actions`), recorded before the per-object checks became manners: each
    /// object's manner now comes from its content `how`, and gives what its id did then. But for what the manners
    /// changed on purpose (`CHANGED`): the robot vacuum's dock is no longer pushed as a mop, and a bean bag is no
    /// longer punched as a punch bag (both matched by name: `Vacuum`, `Bag`); and the recording's made-up ids.
    #[test]
    fn actions_equal_the_ts() {
        use crate::characters::data::golden::misc;
        const CHANGED: [(&str, &str); 3] = [
            ("clean", "neat.robotVacuumDock"),
            ("exercise", "beanBag"),
            ("exercise", "beanBagKids"),
        ];
        let content =
            client_base::content_index::Content::new(client_base::testing::merged_content())
                .unwrap();
        let g = misc();
        let list = g["actions"].as_array().unwrap();
        assert!(list.len() > 3_000);
        let mut changed = 0;
        for c in list {
            let (tag, def, height, plate, carried) = (
                c["tag"].as_str().unwrap(),
                c["def"].as_str().unwrap(),
                c["height"].as_f64().unwrap(),
                c["plate"].as_str().unwrap(),
                c["carried"].as_bool().unwrap(),
            );
            let how = content
                .object(def)
                .and_then(|d| d.how.as_ref())
                .and_then(|h| h.get(tag))
                .map_or("", String::as_str);
            let a =
                action(tag, how, height, plate, false, carried).unwrap_or_else(|| panic!("{tag}"));
            let what = format!("{tag}/{def}/{height}/{plate}/{carried}");
            // (Made-up ids the recording matched by name, `Mop`, `cello`, ...: no object, so no manner.)
            if CHANGED.contains(&(tag, def)) || (!def.is_empty() && content.object(def).is_none()) {
                changed += 1;
                continue;
            }
            let strs = |v: &serde_json::Value| -> Option<Vec<String>> {
                v.as_array()
                    .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            };
            assert_eq!(a.stand, strs(&c["stand"]), "{what} stand");
            assert_eq!(a.sit.as_deref(), c["sit"].as_str(), "{what} sit");
            assert_eq!(a.upper.as_deref(), c["upper"].as_str(), "{what} upper");
            assert_eq!(a.hands, c["hands"].as_f64(), "{what} hands");
            assert_eq!(a.between, c["between"].as_str(), "{what} between");
            assert_eq!(a.prop.map(|p| p.key), c["prop"].as_str(), "{what} prop");
        }
        assert!(changed > 0, "the changed ones are in the recording");
        // (The new things' steps in came after the recording.)
        const NEW: [&str; 3] = ["playhouse", "doorbell", "coatHooks:fetch"];
        assert_eq!(
            step_in_entries().len() as u64,
            g["stepInCount"].as_u64().unwrap() + NEW.len() as u64
        );
        for (key, s) in step_in_entries() {
            if NEW.contains(&key.as_str()) {
                continue;
            }
            let t = &g["stepIn"][&key];
            assert!(t.is_object(), "{key}");
            assert_eq!(s.by.len(), t["by"].as_array().unwrap().len(), "{key} by");
            for (i, b) in s.by.iter().enumerate() {
                let tb = &t["by"][i];
                assert!(
                    (b.min - tb[0].as_f64().unwrap()).abs() < 1e-12,
                    "{key} min {i}"
                );
                let clips: Vec<&str> = tb[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_str().unwrap())
                    .collect();
                assert_eq!(
                    b.clips.iter().map(String::as_str).collect::<Vec<_>>(),
                    clips,
                    "{key} clips {i}"
                );
                assert!(
                    (b.at.to - tb[2]["to"].as_f64().unwrap()).abs() < 1e-12,
                    "{key} to {i}"
                );
                assert_eq!(b.at.up, tb[2]["up"].as_f64(), "{key} up {i}");
            }
            let lanes: Option<Vec<f64>> = t["lanes"]
                .as_array()
                .map(|a| a.iter().map(|x| x.as_f64().unwrap()).collect());
            assert_eq!(s.lanes, lanes, "{key} lanes");
            assert_eq!(
                s.sides,
                t["sides"].as_bool().unwrap_or(false),
                "{key} sides"
            );
            assert_eq!(
                s.per_lane,
                t["perLane"].as_bool().unwrap_or(false),
                "{key} perLane"
            );
            assert_eq!(
                s.square,
                t["square"].as_bool().unwrap_or(false),
                "{key} square"
            );
            assert_eq!(s.wait, t["wait"].as_f64(), "{key} wait");
            assert_eq!(s.back, t["back"].as_f64(), "{key} back");
            assert_eq!(s.out, t["out"].as_f64(), "{key} out");
            assert_eq!(
                s.over.map(|o| (o.at, o.h)),
                t["over"]
                    .as_object()
                    .map(|o| (o["at"].as_f64().unwrap(), o["h"].as_f64().unwrap())),
                "{key} over"
            );
        }
    }
}
