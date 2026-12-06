//! The pose bench (`debug/poses.ts`, `/rs/?dev=poses`): residents at real furniture, driven through the game's own
//! `Characters` with a synthetic snapshot, to check activity animations without a game. Each station is one object and
//! one resident (two for a social one) doing an activity tag; a station with a `script` cycles through poses.
//! `Spec` is the page's flags and stations, `layout` where everything stands (pure, tested natively); `Bench` is the
//! residents running on it (`lot_view::poses_page` places the objects).
//!
//! Flags as the TS page has them: `only`, `cols`, `gap`, `focus` (an index, a label or an object id), `alpha`, `beta`,
//! `radius`, `manual` (the page stands after its first 2 s, stepped at 1/30 s as `render.mjs` advances the TS's),
//! `clip` (every resident plays it), `strip` (a filmstrip of `clip`: no stations), `stage`, `bottom`, `top`, `hair`,
//! `plate`, `ground=0`, `labels=0`; the problems (a station asked for that is not there) in red at the top
//! (`labels.rs`) and on the console.
//! Not here: `seats` and `beds` (with their objects' clips held open), `renderer=webgl`, the `__poses` hooks.

use super::query::Query;
use client_base::content_index::Content;
use client_base::household_types::Appearance;
use client_base::protocol_build::{ObjectPlacement, SimInfo, SimLook};
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_render::device::Gpu;
use client_render::lot::{Camera, Lot};
use client_render::residents::{self, View};
use client_scene::characters::expressions::StageDirection;
use client_scene::characters::residents::{CharacterFiles, Characters, Keep, ResidentFrame, World};
use client_scene::characters::rig::MAX_CHARACTERS;
use client_scene::environment::{Lighting, RGB, XYZ};
use client_scene::object_motion::slot_place;
use std::f64::consts::PI;
use std::rc::Rc;

const STAND: u8 = 0;
const SIT: u8 = 1;
const LIE: u8 = 2;

/// Conversation animation codes (`social::ANIMATIONS` + 1).
const SOCIAL: [(&str, f64); 8] = [
    ("talk", 1.0),
    ("laugh", 2.0),
    ("flirt", 3.0),
    ("argue", 4.0),
    ("fight", 5.0),
    ("hug", 6.0),
    ("kiss", 7.0),
    ("wave", 8.0),
];

/// One step of a station's script.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub seconds: f64,
    pub pose: u8,
    pub tag: &'static str,
}

/// A station: an object and who uses it how (`poses.ts` `Station`).
#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    pub label: String,
    pub def: Option<String>,
    pub tag: Option<String>,
    pub pose: u8,
    pub social: Option<&'static str>,
    pub script: Vec<Step>,
    pub female: bool,
    /// Filmstrip frame: the clip time as a share of its length.
    pub strip: Option<f64>,
    pub stage: Option<String>,
    pub held: Option<String>,
    pub plate: Option<String>,
    pub walk: bool,
    /// A baby lies in the crib's first slot (`Some(true)`: asleep).
    pub baby: Option<bool>,
    pub alone: bool,
    pub pair: bool,
    pub height: f64,
    pub build: f64,
}

fn st(label: &str) -> Station {
    Station {
        label: label.into(),
        def: None,
        tag: None,
        pose: STAND,
        social: None,
        script: Vec::new(),
        female: false,
        strip: None,
        stage: None,
        held: None,
        plate: None,
        walk: false,
        baby: None,
        alone: false,
        pair: false,
        height: 1.0,
        build: 1.0,
    }
}

/// `poses.ts` `STATIONS` but the socials, in its order: label, object, activity tag, and the rest (`sit` or `lie`; `f` a
/// woman; a life stage; `held=` and `plate=` an item; `walk`; `baby` a baby awake in the crib, `asleep` asleep; `alone`
/// the baby alone; `pair` a woman beside; `tall` or `short` the resident's height and build; a script: `cuddle`, `cut`
/// (a cuddle cut short), `bed` (into and out of bed), `chair` (sitting down and standing up)).
const STATIONS: [(&str, &str, &str, &str); 128] = [
    // Gardening
    ("water flowers", "garden.tulips", "water", ""),
    ("water houseplant", "garden.monstera", "water", ""),
    ("tend veg (weed)", "garden.vegPatch", "tend", ""),
    ("harvest tomatoes", "garden.tomatoes", "harvest", ""),
    ("prune roses", "garden.roses", "prune", ""),
    ("trim hedge", "garden.hedge", "prune", ""),
    ("garden (legacy tag)", "flowerbed", "garden", ""),
    // Looking
    ("smell flowers", "garden.tulips", "smell", "f"),
    ("admire blossom", "garden.cherry", "look", ""),
    ("look birdbath", "garden.birdbath", "look", "f"),
    ("talk to plant", "garden.monstera", "talk", "f"),
    // Lying
    ("sleep", "bed", "sleep", "lie"),
    ("sleep two", "bedDouble", "sleep", "lie pair"),
    ("nap hammock", "natureLover.gardenHammock", "nap", "lie f"),
    ("swing hammock", "cheerful.rainbowHammock", "relax", "lie"),
    ("bench press", "weightBench", "lift", "lie"),
    ("hammock", "hammock", "relax", "lie f"),
    ("car bed", "kidsBedCar", "sleep", "lie child"),
    ("kids bed", "kidsBed", "sleep", "lie child"),
    // The baby's crib: on their own (asleep, and awake), feeding, and a cuddle.
    ("baby asleep in crib", "crib", "", "asleep alone"),
    ("baby awake in crib", "crib", "", "baby alone"),
    ("feed baby", "crib", "tend", "f baby"),
    ("cuddle baby", "crib", "", "f baby cuddle"),
    ("cuddle baby tall broad", "crib", "", "baby tall cuddle"),
    ("cuddle baby short slim", "crib", "", "f baby short cuddle"),
    ("cuddle baby elder", "crib", "", "elder baby cuddle"),
    // Cut short (the sim ends it early): the baby settles back into the crib.
    ("cuddle baby cut short", "crib", "", "baby cut"),
    ("get into / out of bed", "bed", "", "f bed"),
    ("sit down / stand up", "armchair", "", "chair"),
    // Seats
    ("sofa", "sofa", "sit", "sit"),
    ("tv sofa", "sofaThree", "watch", "sit f"),
    ("texting on the sofa", "sofa", "phoneScreen", "sit f"),
    ("a call on the sofa", "sofa", "phone", "sit"),
    ("dining chair", "diningChair", "sit", "sit f"),
    ("bar stool", "barStool", "sit", "sit"),
    ("office chair", "officeChair", "sit", "sit f"),
    ("eat dining table", "diningTable", "eat", "sit"),
    ("eat dining oak", "diningOak", "eat", "sit f"),
    ("child at desk", "kidsDesk", "write", "sit child"),
    ("elder armchair", "armchair", "relax", "sit f elder"),
    // Kitchen and carrying
    ("chop", "counter", "chop", ""),
    ("stir", "stoveGas", "stir", "f"),
    ("flip", "grill", "flip", ""),
    ("mix", "counter", "mix", "f"),
    ("carry plate", "", "", "f held=mealPlate walk"),
    ("carry pot", "", "", "held=mealPot walk"),
    ("hold ingredients", "", "", "held=ingredients"),
    ("child carries", "", "", "child held=sandwich walk"),
    ("walk elder", "", "", "elder walk"),
    // Eating / drinking
    ("eat (fridge)", "fridge", "eat", ""),
    ("drink (espresso)", "foodie.espressoBar", "drink", "f"),
    ("eat seated", "romantic.candlelitTable", "eat", "sit"),
    // Props in hand (G-70)
    (
        "eat with a fork",
        "diningChair",
        "eat",
        "sit plate=mealPlate",
    ),
    (
        "ice cream with a spoon",
        "diningChair",
        "eat",
        "sit child plate=iceCream",
    ),
    // Eaten by hand (`BITES`): a bite of it in the hand.
    (
        "sandwich by hand",
        "diningChair",
        "eat",
        "sit plate=sandwich",
    ),
    (
        "pizza by hand",
        "diningChair",
        "eat",
        "sit f plate=pizzaSlice",
    ),
    (
        "a cookie",
        "diningChair",
        "eat",
        "sit child plate=treatPlate",
    ),
    ("a hot dog", "diningChair", "eat", "sit plate=hotDog"),
    ("coffee seated", "diningChair", "drink", "sit f"),
    ("coffee standing", "coffeeMachine", "drink", ""),
    ("cold drink", "fridge", "drink", "f"),
    ("wine", "wineFridge", "drink", ""),
    ("shake a cocktail", "barCart", "drink", "f"),
    ("wish at the fountain", "fountainTown", "look", ""),
    ("feed the birds", "parkBench", "feed", "sit f"),
    // The rest of G-70
    ("water the plant", "plant", "water", "f"),
    ("water the flowers", "planterBox", "water", ""),
    ("trim the shrub", "bush", "prune", ""),
    ("paint with a brush", "kidsEasel", "paint", "child"),
    ("draw with chalk", "kidsChalkboard", "paint", "f child"),
    ("post a card", "postBox", "write", "f"),
    ("write with a pen", "deskWriting", "write", "sit"),
    ("homework with a pencil", "kidsDesk", "write", "sit f child"),
    ("plan on the whiteboard", "whiteboard", "paint", "f"),
    ("call from the phone box", "phoneBooth", "phone", ""),
    ("shoot hoops", "basketballHoop", "exercise", ""),
    (
        "cake at the café",
        "cafeChair",
        "eat",
        "sit f held=cakeSlice plate=cakeSlice",
    ),
    ("bottle feed", "crib", "", "plate=babyBottle baby cuddle"),
    // Seated
    ("relax recliner", "couchPotato.recliner", "relax", "sit"),
    ("bath", "whirlpoolTub", "bath", "sit f"),
    ("toilet", "toilet", "toilet", "sit"),
    ("meditate", "hotHeaded.coolDownCushion", "meditate", "sit f"),
    ("read seated", "bookworm.readingNook", "read", "sit"),
    ("type", "computerDesk", "type", "sit f"),
    ("piano", "piano", "music", "sit"),
    ("chaise feet up", "chaise", "relax", "sit f"),
    ("daybed on its side", "bedDaybed", "relax", "lie f"),
    ("exercise bike", "exerciseBike", "exercise", "sit"),
    ("cello", "gloomy.cello", "music", "sit f"),
    ("drums", "hotHeaded.thunderDrums", "music", "sit"),
    // Standing work
    ("cook", "chefStove", "cook", "f"),
    ("wash (sink)", "sink", "wash", ""),
    ("paint", "easel", "paint", "f"),
    ("tinker", "workbench", "tinker", ""),
    ("read bookshelf", "bookshelf", "read", "f"),
    ("mop", "neat.steamMopDock", "clean", ""),
    ("laundry", "neat.laundryCenter", "clean", "f"),
    ("sing", "cheerful.karaokeMachine", "sing", "f"),
    // Showers (used standing inside)
    ("shower", "shower", "shower", ""),
    ("shower stall", "showerStall", "shower", "f"),
    ("shower walk-in", "showerWalkIn", "shower", ""),
    ("shower cedar", "natureLover.cedarShower", "shower", "f"),
    ("shower contrast", "energetic.contrastShower", "shower", ""),
    ("shower rain tower", "neat.rainShowerTower", "shower", "f"),
    // Exercise
    ("trampoline", "energetic.trampoline", "exercise", ""),
    ("treadmill", "treadmill", "run", "f"),
    ("dumbbells", "dumbbells", "lift", ""),
    ("guitar acoustic", "guitarAcoustic", "music", "f"),
    ("guitar electric", "guitarElectric", "music", ""),
    ("ukulele", "ukulele", "music", "child"),
    ("ukulele grown-up", "ukulele", "music", "f"),
    ("bouldering", "energetic.boulderingWall", "exercise", "f"),
    ("vibe plate", "lazy.vibePlate", "exercise", ""),
    ("heavy bag", "hotHeaded.heavyBag", "exercise", ""),
    ("streetball", "energetic.streetballHoop", "exercise", "f"),
    ("sunrise lamp", "cheerful.sunriseLamp", "exercise", ""),
    (
        "bouldering child",
        "energetic.boulderingWall",
        "exercise",
        "child",
    ),
    (
        "bouldering teen",
        "energetic.boulderingWall",
        "exercise",
        "teen",
    ),
    ("smash plates", "hotHeaded.smashBin", "exercise", ""),
    (
        "smash plates child",
        "hotHeaded.smashBin",
        "exercise",
        "f child",
    ),
    ("yoga", "yogaMat", "exercise", "f"),
    ("yoga elder", "yogaMat", "exercise", "elder"),
    // Games
    ("darts", "dartboard", "play", ""),
    ("pool", "poolTable", "play", "f"),
    ("pool child", "poolTable", "play", "child"),
    ("foosball", "foosball", "play", ""),
    ("foosball child", "foosball", "play", "f child"),
    ("ping-pong", "pingPongTable", "play", "f"),
];

fn step(seconds: f64, pose: u8, tag: &'static str) -> Step {
    Step { seconds, pose, tag }
}

/// A station's script by name.
fn script(name: &str) -> Vec<Step> {
    match name {
        // At the crib: a cuddle (as long as the content's 15 minutes: picked up, held, put back), and standing by.
        "cuddle" => vec![
            step(3.0, STAND, "idle"),
            step(15.0, STAND, "cuddle"),
            step(3.0, STAND, "idle"),
        ],
        // Cut short (the sim ends it early): the baby settles back into the crib.
        "cut" => vec![
            step(2.0, STAND, "idle"),
            step(7.0, STAND, "cuddle"),
            step(3.0, STAND, "idle"),
        ],
        "bed" => vec![
            step(2.5, STAND, ""),
            step(6.0, LIE, "sleep"),
            step(4.0, STAND, ""),
        ],
        "chair" => vec![
            step(2.5, STAND, ""),
            step(5.0, SIT, "sit"),
            step(4.0, STAND, ""),
        ],
        _ => Vec::new(),
    }
}

/// `poses.ts` `STATIONS`, in its order. (Read from a table: a literal of them all overflows a debug build's stack.)
pub fn stations() -> Vec<Station> {
    let mut out = Vec::with_capacity(STATIONS.len() + SOCIALS.len());
    for &(label, def, tag, rest) in &STATIONS {
        let mut s = st(label);
        s.def = (!def.is_empty()).then(|| def.into());
        s.tag = (!tag.is_empty()).then(|| tag.into());
        for w in rest.split(' ').filter(|w| !w.is_empty()) {
            match w {
                "sit" => s.pose = SIT,
                "lie" => s.pose = LIE,
                "f" => s.female = true,
                "walk" => s.walk = true,
                "baby" => s.baby = Some(false),
                "asleep" => s.baby = Some(true),
                "alone" => s.alone = true,
                "pair" => s.pair = true,
                "tall" => (s.height, s.build) = (1.15, 1.2),
                "short" => (s.height, s.build) = (0.85, 0.85),
                "cuddle" | "cut" | "bed" | "chair" => s.script = script(w),
                _ => match w.split_once('=') {
                    Some(("held", item)) => s.held = Some(item.into()),
                    Some(("plate", item)) => s.plate = Some(item.into()),
                    _ => s.stage = Some(w.into()),
                },
            }
        }
        out.push(s);
    }
    for (kind, label) in SOCIALS {
        out.push(Station {
            social: Some(kind),
            ..st(label)
        });
    }
    out
}

/// The socials' stations: the conversation and its label.
const SOCIALS: [(&str, &str); 7] = [
    ("hug", "hug"),
    ("kiss", "kiss"),
    ("wave", "wave goodbye"),
    ("laugh", "laugh"),
    ("flirt", "flirt"),
    ("argue", "argue"),
    ("fight", "fight"),
];

/// An orbit: alpha, beta, radius, target.
pub type Orbit = (f64, f64, f64, [f64; 3]);

/// The page's flags and its stations.
#[derive(Clone, Debug)]
pub struct Spec {
    /// The page's address (the content is read beside it).
    pub page: String,
    pub stations: Vec<Station>,
    pub cols: Option<usize>,
    pub gap: Option<f64>,
    pub focus: Option<usize>,
    pub alpha: f64,
    pub beta: f64,
    pub radius: Option<f64>,
    pub manual: bool,
    pub clip: Option<String>,
    pub strip: usize,
    /// `?stage`: everyone placed is at it where sim-core lets them be.
    pub stage: Option<String>,
    pub bottom: Option<String>,
    pub top: Option<String>,
    pub hair: Option<String>,
    pub plate: Option<String>,
    pub ground: bool,
    /// Each station's number and name on the floor in front of it (`labels=0`: none).
    pub labels: bool,
    /// What the page could not do as asked (said on the console, as the TS says it on the page).
    pub problems: Vec<String>,
}

impl Spec {
    pub fn of(url: &str, q: &Query) -> Result<Spec, String> {
        let strip = q
            .num("strip")
            .filter(|n| *n >= 1.0)
            .map_or(0, |n| n as usize);
        let stage = q.get("stage").map(String::from);
        let mut problems = Vec::new();
        let named = |o: &str, s: &Station| {
            o == s.label || s.def.as_deref() == Some(o) || s.tag.as_deref() == Some(o)
        };
        let all = stations();
        let stations: Vec<Station> = if strip > 0 {
            let rows: Vec<(String, bool, Option<String>)> = match &stage {
                Some(s) => vec![
                    (format!("{s} man"), false, Some(s.clone())),
                    (format!("{s} woman"), true, Some(s.clone())),
                ],
                None => vec![
                    ("man".into(), false, None),
                    ("woman".into(), true, None),
                    ("child".into(), false, Some("child".into())),
                    ("teen".into(), true, Some("teen".into())),
                    ("elder".into(), false, Some("elder".into())),
                ],
            };
            rows.into_iter()
                .flat_map(|(label, female, stage)| {
                    (0..strip).map(move |k| Station {
                        female,
                        stage: stage.clone(),
                        strip: Some(k as f64 / strip as f64),
                        ..st(&format!("{label} {k}/{strip}"))
                    })
                })
                .collect()
        } else if let Some(only) = q
            .list("only")
            .map(|l| l.into_iter().filter(|o| !o.is_empty()).collect::<Vec<_>>())
        {
            for o in &only {
                if !all.iter().any(|s| named(o, s)) {
                    problems.push(format!(
                        "only={o}: no station with that label, object id or tag"
                    ));
                }
            }
            all.into_iter()
                .filter(|s| only.iter().any(|o| named(o, s)))
                .collect()
        } else {
            all
        };
        let focus = q.get("focus").and_then(|f| {
            let n = match f.parse::<usize>() {
                Ok(n) => Some(n),
                Err(_) => stations
                    .iter()
                    .position(|s| s.label == f || s.def.as_deref() == Some(f)),
            }
            .filter(|n| *n < stations.len());
            if n.is_none() {
                problems.push(format!(
                    "focus={f}: no such station (an index, a label or an object id)"
                ));
            }
            n
        });
        if q.has("seats") || q.has("beds") {
            problems.push("seats and beds are not on the Rust page".into());
        }
        Ok(Spec {
            page: url.into(),
            stations,
            cols: q.num("cols").filter(|c| *c >= 1.0).map(|c| c as usize),
            gap: q.num("gap").filter(|g| *g > 0.0),
            focus,
            alpha: q.num("alpha").unwrap_or(PI / 2.0 + 0.5),
            beta: q.num("beta").unwrap_or(1.15),
            radius: q.num("radius").filter(|r| *r > 0.0),
            manual: q.has("manual"),
            clip: q.get("clip").map(String::from),
            strip,
            stage,
            bottom: q.get("bottom").map(String::from),
            top: q.get("top").map(String::from),
            hair: q.get("hair").map(String::from),
            plate: q.get("plate").map(String::from),
            ground: q.get("ground") != Some("0"),
            labels: q.get("labels") != Some("0"),
            problems,
        })
    }

    /// The stage's light (`poses.ts` `createStage`: sky 0.6, a sun of 3 along (-0.45, -1, -0.35), the environment at 1,
    /// `pcStage.ts`'s exposure 1.1).
    pub fn lighting() -> Lighting {
        let rgb = |r, g, b| RGB { r, g, b };
        let n = (0.45f64 * 0.45 + 1.0 + 0.35 * 0.35).sqrt();
        Lighting {
            sun_direction: XYZ {
                x: -0.45 / n,
                y: -1.0 / n,
                z: -0.35 / n,
            },
            sun_intensity: 3.0,
            sun_color: rgb(1.0, 0.96, 0.88),
            sky_intensity: 0.6,
            sky_color: rgb(1.0, 1.0, 1.0),
            ground_color: rgb(0.32, 0.36, 0.25),
            env_intensity: 1.0,
            exposure: 1.1,
            night: 0.0,
            sun_up: 1.0,
            lamps: 0.0,
            ..Lighting::default()
        }
    }
}

/// A resident's place on the page (`poses.ts` `Actor`).
#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    pub station: usize,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    /// The object's index in `Layout::objects` (-1: none).
    pub object: f64,
    pub partner: f64,
    pub role: f64,
    /// Standing use: the front tile's centre facing the object, or its slot's own place.
    pub front: (f64, f64, Option<f64>),
    pub inside: bool,
    pub baby: bool,
    pub female: bool,
}

/// Where everything stands.
#[derive(Clone, Debug)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    pub gap: f64,
    /// Each station's middle (x, z).
    pub centres: Vec<[f64; 2]>,
    pub objects: Vec<ObjectPlacement>,
    pub actors: Vec<Actor>,
    /// Where each station's label stands: just in front of its object, else of where its residents stand.
    pub label_at: Vec<[f64; 3]>,
}

impl Layout {
    /// The stations' labels (`n: label`), unless the page has none.
    pub fn labels(&self, spec: &Spec) -> Vec<super::labels::Label> {
        if !spec.labels {
            return Vec::new();
        }
        (spec.stations.iter().zip(&self.label_at).enumerate())
            .map(|(n, (s, at))| super::labels::Label::tag(format!("{n}: {}", s.label), *at))
            .collect()
    }

    /// The lawn's size (m).
    pub fn lawn(&self) -> (f64, f64) {
        (
            self.cols as f64 * self.gap + 6.0,
            self.rows as f64 * self.gap + 6.0,
        )
    }

    /// The camera: the whole grid, or a station close up (`aimAt`: a little right of, above and in front of its middle).
    pub fn orbit(&self, spec: &Spec) -> Orbit {
        let whole = self.cols.max(self.rows) as f64 * self.gap * 1.05;
        let (radius, target) = match spec.focus {
            Some(n) => (
                4.0,
                [self.centres[n][0] + 0.3, 0.7, self.centres[n][1] + 0.75],
            ),
            None => (whole, [0.0; 3]),
        };
        (spec.alpha, spec.beta, spec.radius.unwrap_or(radius), target)
    }

    /// The sun map's reach (`shadows.setSquare`: half the lawn's diagonal).
    pub fn reach(&self) -> f64 {
        let (w, d) = self.lawn();
        w.hypot(d) / 2.0
    }
}

/// JavaScript's `Math.round` (halves up).
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// The stations laid out in a grid, each object at its cell's middle facing +z (`content` for footprints, slots and
/// places).
pub fn layout(spec: &Spec, content: &Content) -> Layout {
    let stations = &spec.stations;
    let n = stations.len();
    let cols = spec.cols.unwrap_or(if spec.strip > 0 {
        spec.strip
    } else {
        ((n as f64 * 1.4).sqrt().ceil() as usize).max(1)
    });
    let gap = spec.gap.unwrap_or(if spec.strip > 0 { 1.1 } else { 3.4 });
    let rows = n.div_ceil(cols).max(1);
    let mut out = Layout {
        cols,
        rows,
        gap,
        centres: Vec::new(),
        objects: Vec::new(),
        actors: Vec::new(),
        label_at: Vec::new(),
    };
    let actor = |station, x, z, yaw| Actor {
        station,
        x,
        z,
        yaw,
        object: -1.0,
        partner: -1.0,
        role: 0.0,
        front: (x, z, None),
        inside: false,
        baby: false,
        female: false,
    };
    for (i, s) in stations.iter().enumerate() {
        let cx = ((i % cols) as f64 - (cols as f64 - 1.0) / 2.0) * gap;
        let cz = -((i / cols) as f64 - (rows as f64 - 1.0) / 2.0) * gap;
        out.centres.push([cx, cz]);
        out.label_at.push([cx, 0.0, cz + 1.0]);
        if s.strip.is_some() {
            out.actors.push(actor(i, cx, cz, 0.0));
        } else if s.social.is_some() {
            out.actors.push(Actor {
                partner: 0.0,
                role: 1.0,
                ..actor(i, cx, cz - 0.5, 0.0)
            });
            out.actors.push(Actor {
                partner: 0.0,
                role: 2.0,
                ..actor(i, cx, cz + 0.5, PI)
            });
        } else if let Some(id) = &s.def {
            let def = content.object(id);
            let (w, d) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
            let (ox, oz) = (js_round(cx - w / 2.0), js_round(cz - d / 2.0));
            let k = out.objects.len();
            let placed: ObjectPlacement = serde_json::from_value(serde_json::json!({
                "id": k, "def": id, "x": ox, "z": oz, "rot": 0, "w": w, "d": d, "quality": 0, "sellValue": null,
            }))
            .expect("a placement");
            let slot = |j: usize| slot_place(&placed, def, j);
            let inside =
                def.is_some_and(|d| d.interactions.iter().any(|it| it.inside == Some(true)));
            let front = |j: usize| match def.and_then(|d| d.places.as_ref()) {
                None => (ox + ((w - 1.0) / 2.0).floor() + 0.5, oz + d + 0.5, None),
                Some(_) => {
                    let p = slot(j);
                    (p.0, p.1, Some(p.2))
                }
            };
            let at = |j: usize, female: bool| {
                let (x, z, yaw) = slot(j);
                Actor {
                    object: k as f64,
                    front: front(j),
                    inside,
                    female,
                    ..actor(i, x, z, yaw)
                }
            };
            if !s.alone {
                out.actors.push(at(0, false));
            }
            if s.baby.is_some() {
                out.actors.push(Actor {
                    baby: true,
                    inside: false,
                    ..at(0, false)
                });
            }
            if s.pair {
                out.actors.push(Actor {
                    inside: false,
                    ..at(1, true)
                });
            }
            out.objects.push(placed);
            out.label_at[i] = [ox + w / 2.0, 0.0, oz + d + 0.1];
        } else {
            out.actors.push(actor(i, cx, cz, 0.0));
        }
    }
    // A social pair's partners: each other's rows.
    for i in 0..out.actors.len() {
        if out.actors[i].partner >= 0.0 {
            out.actors[i].partner = if out.actors[i].role == 1.0 {
                i as f64 + 1.0
            } else {
                i as f64 - 1.0
            };
        }
    }
    out
}

/// Whether sim-core lets a resident at life stage `stage` take actor `a`'s place at station `s`.
fn allows(s: &Station, a: &Actor, stage: &str) -> bool {
    if a.baby || stage == "baby" {
        return a.baby && stage == "baby";
    }
    let grown_up = stage != "child" && stage != "teen";
    grown_up || (s.baby.is_none() && s.social != Some("flirt") && s.social != Some("kiss"))
}

/// The residents' looks, a row an actor (`poses.ts` `look` and `actorSims`).
pub fn sims(
    spec: &Spec,
    layout: &Layout,
    content: &Content,
    hair_palette: &[String],
) -> Vec<SimInfo> {
    layout
        .actors
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let s = &spec.stations[a.station];
            let (female, stage, height, build) = if a.baby {
                (i % 2 == 0, Some("baby".to_string()), 1.0, 1.0)
            } else {
                let female = if s.social.is_some() {
                    a.role == 2.0
                } else {
                    s.female || a.female
                };
                (female, s.stage.clone(), s.height, s.build)
            };
            let skin = ["#C08A64", "#8D5A3B", "#E8C0A0", "#6B4430"][i % 4];
            let hair = ["#2B2320", "#7A4A2A", "#C9A15A", "#1A1A1A"][i % 4];
            let mut look = serde_json::json!({
                "body": if female { "#C9725F" } else { "#5F86C9" },
                "skin": skin,
                "hair": hair,
                "hairStyle": spec.hair.as_deref().unwrap_or(if female { "long" } else { "short" }),
                "height": height,
                "build": build,
            });
            for (key, v) in [
                ("stage", &stage),
                ("bottom", &spec.bottom),
                ("top", &spec.top),
            ] {
                if let Some(v) = v {
                    look[key] = v.as_str().into();
                }
            }
            let mut appearance: Appearance = serde_json::from_value(look).expect("a look");
            // `?stage` and the strip's rows take the game's look for the stage (the stations' own stages keep theirs).
            let at = match &spec.stage {
                Some(st) if allows(s, a, st) => Some(st.clone()),
                _ => s.strip.and(s.stage.clone()),
            };
            if let Some(st) = at {
                let def = content.life_stages.iter().find(|x| x.id == st);
                appearance =
                    client_worldgen::household::look_at_stage(&appearance, def, hair_palette);
            }
            SimInfo {
                id: i as f64,
                name: String::new(),
                household: 0.0,
                gender: if female { "female" } else { "male" }.into(),
                attracted_to: Vec::new(),
                appearance: SimLook::Look(Box::new(appearance)),
                traits: Vec::new(),
                perks: Vec::new(),
                gone: None,
                generation: None,
                stage: None,
                outfit: None,
            }
        })
        .collect()
}

const FIELDS: [SimField; 18] = [
    SimField::Id,
    SimField::X,
    SimField::Z,
    SimField::Yaw,
    SimField::Pose,
    SimField::Moving,
    SimField::Social,
    SimField::Outcome,
    SimField::Partner,
    SimField::Anim,
    SimField::Emotion,
    SimField::Role,
    SimField::Away,
    SimField::Object,
    SimField::Action,
    SimField::Mood,
    SimField::Held,
    SimField::Plate,
];
const HEADER_LEN: usize = 6;

/// The snapshot's layout: the content's animation tags (and those the stations use that it does not list), its items.
fn snapshot_layout(spec: &Spec, content: &Content) -> SnapshotLayout {
    let mut actions = content.animations.clone();
    for s in &spec.stations {
        for t in s
            .tag
            .iter()
            .map(String::as_str)
            .chain(s.script.iter().map(|x| x.tag))
        {
            if !t.is_empty() && !actions.iter().any(|a| a == t) {
                actions.push(t.into());
            }
        }
    }
    SnapshotLayout {
        capacity: (HEADER_LEN + FIELDS.len() * MAX_CHARACTERS) as f64,
        header_len: HEADER_LEN as f64,
        sim_stride: FIELDS.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second: 60.0,
        ticks_per_minute: 75.0,
        drive_scale: 4.0,
        header: HeaderLayout {
            tick: 0.0,
            day: 1.0,
            minute: 2.0,
            speed: 3.0,
            sim_count: 4.0,
            structure_version: 5.0,
            ..HeaderLayout::default()
        },
        sim: sim_fields(&FIELDS),
        actions,
        items: Some(content.items.iter().map(|i| i.id.clone()).collect()),
        ..SnapshotLayout::default()
    }
}

/// One actor's row at `clock` (`poses.ts` `writeSnapshot`): x, z, yaw, pose, moving, social and anim, object, action,
/// held, plate (the rest are fixed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub pose: u8,
    pub moving: bool,
    pub social: f64,
    pub object: f64,
    /// The activity tag's index in the layout's actions (-1: none).
    pub action: f64,
    pub held: f64,
    pub plate: f64,
}

fn index_of(list: &[String], s: &str) -> f64 {
    list.iter().position(|x| x == s).map_or(-1.0, |i| i as f64)
}

/// `a`'s row at `clock` s.
pub fn row(
    s: &Station,
    a: &Actor,
    clock: f64,
    actions: &[String],
    items: &[String],
    plate_all: Option<&str>,
) -> Row {
    let (mut pose, mut tag) = (s.pose, s.tag.as_deref().unwrap_or(""));
    if !s.script.is_empty() {
        let total: f64 = s.script.iter().map(|x| x.seconds).sum();
        let mut t = clock % total;
        let now = s.script.iter().find(|x| {
            t -= x.seconds;
            t < 0.0
        });
        let now = now.unwrap_or(&s.script[s.script.len() - 1]);
        (pose, tag) = (now.pose, now.tag);
    }
    if a.baby {
        // Lying in the crib: asleep, or awake (sim-core shows no action for a baby awake in it).
        pose = LIE;
        tag = if s.baby == Some(true) { "sleep" } else { "" };
    }
    let standing = pose == STAND && a.object >= 0.0 && !a.inside;
    let (mut x, mut z) = if standing {
        (a.front.0, a.front.1)
    } else {
        (a.x, a.z)
    };
    // Scripted stations stand up facing away, as sim-core leaves them, unless the step uses the object.
    let mut yaw = if standing && (s.script.is_empty() || !tag.is_empty()) {
        a.front.2.unwrap_or(PI)
    } else {
        a.yaw
    };
    let mut moving = false;
    if s.walk {
        // To and fro along the cell, turning at the ends.
        let t = (clock * 0.45) % 2.0;
        let back = t > 1.0;
        x = a.x;
        z = a.z - 0.9 + 1.8 * if back { 2.0 - t } else { t };
        yaw = if back { PI } else { 0.0 };
        moving = true;
    }
    let item = |i: Option<&str>| match i {
        Some(i) if !a.baby => index_of(items, i) + 1.0,
        _ => 0.0,
    };
    let social = s
        .social
        .and_then(|k| SOCIAL.iter().find(|(n, _)| *n == k))
        .map_or(0.0, |(_, c)| *c);
    Row {
        x,
        z,
        yaw,
        pose,
        moving,
        social,
        object: if !s.script.is_empty() && pose == STAND && tag.is_empty() {
            -1.0
        } else {
            a.object
        },
        action: if social > 0.0 {
            index_of(actions, "talk")
        } else if tag.is_empty() {
            -1.0
        } else {
            index_of(actions, tag)
        },
        held: item(s.held.as_deref()),
        plate: item(s.plate.as_deref().or(plate_all)),
    }
}

/// The residents running on a `Spec`.
pub struct Bench {
    chars: Characters<View>,
    layout: SnapshotLayout,
    snap: Vec<f32>,
    shadows: Vec<f32>,
    stations: Vec<Station>,
    actors: Vec<Actor>,
    plate: Option<String>,
    manual: bool,
    clock: f64,
    warmed: bool,
}

impl Bench {
    /// The residents of `layout` built (their set loaded through `files`).
    pub async fn make(
        spec: &Spec,
        layout: &Layout,
        content: &Content,
        hair_palette: &[String],
        chars: Characters<View>,
        files: &mut impl CharacterFiles,
    ) -> Result<Bench, String> {
        let mut chars = chars;
        if !chars.init(files).await {
            return Err("the residents' set did not load".into());
        }
        let sims = sims(spec, layout, content, hair_palette);
        let world = World {
            sims: &sims,
            objects: &layout.objects,
            ..World::default()
        };
        chars.build(files, world, Keep::None).await;
        chars.build_props().await;
        if spec.strip > 0 {
            // Each frame of the strip holds the clip at its share of the clip's length.
            let clip = spec.clip.clone().unwrap_or_else(|| "idle".into());
            let length = chars.clip_duration(&clip);
            chars.directions = (layout.actors.iter())
                .map(|a| {
                    Some(Rc::new(StageDirection {
                        clip: Some(clip.clone()),
                        still: true,
                        time: Some(spec.stations[a.station].strip.unwrap_or(0.0) * length),
                        ..StageDirection::default()
                    }))
                })
                .collect();
        } else {
            chars.force.clone_from(&spec.clip);
        }
        let snapshot = snapshot_layout(spec, content);
        Ok(Bench {
            chars,
            snap: vec![0.0; snapshot.capacity as usize],
            layout: snapshot,
            shadows: vec![0.0; MAX_CHARACTERS * 16],
            stations: spec.stations.clone(),
            actors: layout.actors.clone(),
            plate: spec.plate.clone(),
            manual: spec.manual,
            clock: 0.0,
            warmed: false,
        })
    }

    fn fill(&mut self) {
        let (h, k) = (&self.layout.header, &self.layout.sim);
        let s = &mut self.snap;
        s[h.speed as usize] = 1.0;
        s[h.sim_count as usize] = self.actors.len() as f32;
        for (i, a) in self.actors.iter().enumerate() {
            let r = row(
                &self.stations[a.station],
                a,
                self.clock,
                &self.layout.actions,
                self.layout.items.as_deref().unwrap_or_default(),
                self.plate.as_deref(),
            );
            let o = HEADER_LEN + i * FIELDS.len();
            let mut put = |f: f64, v: f64| s[o + f as usize] = v as f32;
            put(k.id, i as f64);
            put(k.x, r.x);
            put(k.z, r.z);
            put(k.yaw, r.yaw);
            put(k.pose, f64::from(r.pose));
            put(k.moving, if r.moving { 1.0 } else { 0.0 });
            put(k.social, if r.social > 0.0 { 1.0 } else { 0.0 });
            put(k.anim, r.social);
            put(k.outcome, 0.0);
            put(k.partner, a.partner);
            put(k.role, a.role);
            put(k.emotion, 0.0);
            put(k.away, 0.0);
            put(k.object, r.object);
            put(k.action, r.action);
            put(k.mood.expect("a field"), 0.8);
            put(k.held.expect("a field"), r.held);
            put(k.plate.expect("a field"), r.plate);
        }
    }

    fn step(&mut self, dt: f64) {
        self.clock += dt;
        self.fill();
        self.chars.set_clock_ms(self.clock * 1000.0);
        let frame = ResidentFrame {
            prev: &self.snap,
            curr: &self.snap,
            alpha: 0.0,
            steps: 1.0,
            layout: &self.layout,
            now: self.clock * 1000.0,
        };
        self.chars.update(
            &frame,
            &|_, _, _| true,
            &mut self.shadows,
            f64::INFINITY,
            None,
        );
    }

    /// That much time in steps of 1/30 s (`__poses.advance`).
    pub fn advance(&mut self, seconds: f64) {
        let mut t = 0.0;
        while t < seconds - 1e-6 {
            self.step(1.0 / 30.0);
            t += 1.0 / 30.0;
        }
    }

    /// A frame: a `manual` page runs its first 2 s in steps of 1/30 s and then stands (as `render.mjs` advances the TS
    /// page); else it goes on in real time. Whether anything drawn changed.
    pub fn tick(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        camera: &Camera,
        height: u32,
        dt_ms: f64,
    ) -> bool {
        self.chars.view_mut().camera = Some([
            camera.eye[0],
            camera.eye[1],
            camera.eye[2],
            height as f32,
            camera.fov,
        ]);
        if !self.warmed {
            self.warmed = true;
            if self.manual {
                self.advance(2.0);
            } else {
                self.step(dt_ms / 1000.0);
            }
        } else if !self.manual {
            self.step(dt_ms / 1000.0);
        } else {
            return false;
        }
        // (No contact shadows: the pages' stage draws none, `pcStage.ts`; the game's renderer does.)
        residents::sync(lot, gpu, &mut self.chars, &[], self.actors.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(q: &str) -> Spec {
        let url = format!("http://x/rs/?dev=poses&{q}");
        Spec::of(&url, &Query::of(&url)).expect("a spec")
    }

    fn content() -> Content {
        Content::new(client_base::testing::merged_content()).expect("content")
    }

    #[test]
    fn the_stations_are_the_ts_pages() {
        let all = stations();
        assert_eq!(all.len(), 135);
        assert_eq!(all.iter().filter(|s| s.social.is_some()).count(), 7);
        assert_eq!(all[0].label, "water flowers");
        assert_eq!(all.last().map(|s| s.label.as_str()), Some("fight"));
        // `poses-close`: sofa, sleep, cook, bath, piano, hug by label, id or tag.
        let close = spec("manual&only=sofa,sleep,cook,bath,piano,hug&cols=3&labels=0");
        let labels: Vec<_> = close.stations.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "sleep",
                "sleep two",
                "car bed",
                "kids bed",
                "sofa",
                "texting on the sofa",
                "a call on the sofa",
                "bath",
                "piano",
                "cook",
                "hug"
            ]
        );
        assert!(close.problems.is_empty());
        assert_eq!(spec("only=nothing").problems.len(), 1);
    }

    #[test]
    fn stations_stand_in_a_grid_with_the_ts_rounding() {
        let c = content();
        let s = spec("only=sleep two,tv sofa,hug&cols=2");
        let l = layout(&s, &c);
        assert_eq!((l.cols, l.rows, l.gap), (2, 2, 3.4));
        assert_eq!(l.centres, vec![[-1.7, 1.7], [1.7, 1.7], [-1.7, -1.7]]);
        // Each object at round(middle - half its footprint), JavaScript's rounding.
        for (o, [cx, cz]) in l.objects.iter().zip(&l.centres) {
            let (w, d) = c
                .object(&o.def)
                .and_then(|d| d.footprint)
                .expect("a footprint");
            assert_eq!(
                (o.x, o.z, o.w, o.d),
                (js_round(cx - w / 2.0), js_round(cz - d / 2.0), w, d)
            );
        }
        assert_eq!(js_round(-2.5), -2.0);
        // Two in the double bed, the second a woman, on its two slots.
        let bed: Vec<_> = l.actors.iter().filter(|a| a.station == 0).collect();
        assert_eq!(bed.len(), 2);
        assert!(bed[1].female && !bed[0].female);
        assert_ne!((bed[0].x, bed[0].z), (bed[1].x, bed[1].z));
        // The hug: two facing each other, each the other's partner.
        let hug: Vec<_> = l
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.station == 2)
            .collect();
        assert_eq!(hug[0].1.partner, hug[1].0 as f64);
        assert_eq!(hug[1].1.partner, hug[0].0 as f64);
        assert_eq!((hug[0].1.yaw, hug[1].1.yaw), (0.0, PI));
        assert_eq!(l.lawn(), (12.8, 12.8));
        // The whole page: every station has its residents (a baby alone has only the baby).
        let all = layout(&spec("manual"), &c);
        assert!((0..135).all(|n| all.actors.iter().any(|a| a.station == n)));
        assert_eq!((all.cols, all.rows), (14, 10));
    }

    #[test]
    fn a_script_steps_through_its_poses() {
        let all = stations();
        let s = all
            .iter()
            .find(|s| s.label == "sit down / stand up")
            .expect("there");
        let a = Actor {
            station: 0,
            x: 0.0,
            z: 0.0,
            yaw: 0.5,
            object: 3.0,
            partner: -1.0,
            role: 0.0,
            front: (1.0, 2.0, None),
            inside: false,
            baby: false,
            female: false,
        };
        let actions = vec!["sit".to_string()];
        // Standing before: in front, facing away (no tag: no object).
        let r = row(s, &a, 1.0, &actions, &[], None);
        assert_eq!(
            (r.pose, r.x, r.z, r.yaw, r.object, r.action),
            (STAND, 1.0, 2.0, 0.5, -1.0, -1.0)
        );
        let r = row(s, &a, 3.0, &actions, &[], None);
        assert_eq!((r.pose, r.x, r.object, r.action), (SIT, 0.0, 3.0, 0.0));
        // Round again after 11.5 s.
        assert_eq!(row(s, &a, 12.0, &actions, &[], None).pose, STAND);
    }
}
