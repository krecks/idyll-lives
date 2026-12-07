//! What residents sit and lie on (`residents`): seats and beds (`furniture.json`), footstools and footrests, bunk
//! beds, hammocks and quilts, chairs pulled up to tables, and the objects placed in the world as the residents' code
//! sees them (`PlacedObject`): a port of characters/seats.ts (S-03). `furniture.json` is a copy of the TS's (the two
//! agree until the TS client goes: `tests::furniture_is_the_ts_file`).

use super::clips::rides::{RIDE_BIKE, RIDE_BIKE_CHILD};
use super::clips::seated::FLOOR_SITS;
use super::outfit::Wear;
use super::seat_fit::LegSide;
use crate::char_vehicles::Mount;
use client_base::content_types_a::{Grip, Legs, ObjectDef, SeatFront};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// A seat (see `seat_of`): its height and the hips' forward offset (m, the object's frame), and how they sit.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Seat {
    pub h: f64,
    #[serde(default)]
    pub fwd: f64,
    /// Facing the object's back (a dressing table's mirror against the wall, a pianist at an upright); `fwd` is still
    /// towards its front.
    #[serde(default)]
    pub back: bool,
    /// Legs stretched out along the seat (a chaise).
    #[serde(default, rename = "legsOut")]
    pub legs_out: bool,
    /// With `legs_out`: the room (m) ahead of the hips for the legs (a short tub).
    pub room: Option<f64>,
    /// Facing along the object, a quarter turn from its front: towards its right (1) or its left (-1), `fwd` then
    /// being along that way (a bath, sat in lengthways).
    pub along: Option<i32>,
    /// How far back (rad, from sitting up) the back leans just sitting, relaxing, napping or watching.
    pub recline: Option<f64>,
    /// Pedals the feet turn (an exercise bike): the crank's axle (height, forward of the middle) and its length (m).
    pub pedals: Option<SeatPedals>,
    /// Where its top ends in front (m forward of the footprint's middle, as `fwd`): on a deep seat the hips move
    /// forward until the knees clear it (`perch`).
    pub front: Option<f64>,
    /// Sat against a tree's trunk on the ground, in its shade.
    #[serde(default)]
    pub shade: bool,
    /// A footrest the feet go on where the floor is out of their reach: `[h, fwd]`.
    pub rest: Option<Vec<f64>>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SeatPedals {
    pub h: f64,
    pub fwd: f64,
    pub crank: f64,
}

/// What residents lie on (`BEDS`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Bed {
    pub h: f64,
    pub fwd: Option<f64>,
    /// How far short of the footprint's foot end the quilt ends (m, default 0.05).
    pub foot: Option<f64>,
    /// A bed with sides round the mattress: the quilt is tucked in at the mattress's edges, `[width, right]`.
    pub tuck: Option<Vec<f64>>,
    #[serde(default)]
    pub across: bool,
    /// A bench lifted on (the weight bench): the feet down on the floor either side of it, this far (m) out.
    pub feet: Option<f64>,
    /// A hammock's sling, along the sleeper from its middle (m).
    pub sling: Option<Sling>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
pub struct Sling {
    pub low: f64,
    pub end: f64,
    pub half: f64,
    pub head: f64,
}

#[derive(Deserialize)]
struct Furniture {
    seats: BTreeMap<String, Seat>,
    #[serde(rename = "defaultSeat")]
    default_seat: Seat,
    beds: BTreeMap<String, Bed>,
    #[serde(rename = "defaultBed")]
    default_bed: Bed,
    bunks: BTreeMap<String, Vec<f64>>,
    footstools: BTreeMap<String, Vec<f64>>,
}

static FURNITURE: LazyLock<Furniture> =
    LazyLock::new(|| serde_json::from_str(include_str!("furniture.json")).expect("furniture.json"));

/// Seat surface height (m) and forward offset of the hips from the object's centre, per object def.
pub fn seats() -> &'static BTreeMap<String, Seat> {
    &FURNITURE.seats
}
pub fn default_seat() -> &'static Seat {
    &FURNITURE.default_seat
}
/// Mattress / bench top height (m) for lying, and how far forward of the footprint's middle the sleepers lie.
pub fn beds() -> &'static BTreeMap<String, Bed> {
    &FURNITURE.beds
}
pub fn default_bed() -> &'static Bed {
    &FURNITURE.default_bed
}
/// Bunk beds (content `bunk`): mattress tops of the lower and the upper bunk, `[lower, upper]`.
pub fn bunks() -> &'static BTreeMap<String, Vec<f64>> {
    &FURNITURE.bunks
}
/// Footstools: the feet go up on them from a seat in front. Each its top's width and depth (m, its own frame, as made).
pub fn footstools() -> &'static BTreeMap<String, Vec<f64>> {
    &FURNITURE.footstools
}

/// A chair pulled up to a table (`tableTuck.ts`): once seated, the sitter shuffles it in (and pushes it back rising)
/// until the top's near edge is `edge` m ahead of the hips (for a body of the reference height), as far as the room
/// under the top lets the knees (`knees` m ahead of the hips, up to `kneeUp` m over the seat, and not past the top's
/// middle) and the toes (`toes` m, up to `toeUp` m off the floor) go, `clear` m short of what is there, and `max` m at
/// most. Not for a top more than `rise` m over the seat. `rate`, `back`: the shuffle's pace in and out (1/s, game
/// time). The top still more than `far` m ahead of the hips then, the hands reach further (`sitHandsFar`).
pub struct Tuck {
    pub edge: f64,
    pub far: f64,
    pub knees: f64,
    pub knee_up: f64,
    pub toes: f64,
    pub toe_up: f64,
    pub clear: f64,
    pub max: f64,
    pub rise: f64,
    pub rate: f64,
    pub back: f64,
}
pub const TUCK: Tuck = Tuck {
    edge: 0.24,
    far: 0.3,
    knees: 0.56,
    knee_up: 0.11,
    toes: 0.62,
    toe_up: 0.12,
    clear: 0.02,
    max: 0.45,
    rise: 0.45,
    rate: 3.0,
    back: 4.0,
};
/// The height (m) the seated clips are made for (their reaches scale with the body).
pub const CLIP_HEIGHT: f64 = 1.77;

/// Where a Sim sits on an object (`PlacedObject.seat`): the table above, else the content's `seat` (with how they sit:
/// facing the object's back, legs out along it, pedalling), else the default.
pub fn seat_of(def: Option<&ObjectDef>, id: &str) -> Seat {
    let own = def.and_then(|d| d.seat.as_ref());
    if let Some(s) = seats().get(id) {
        return s.clone();
    }
    let Some(own) = own else {
        return default_seat().clone();
    };
    Seat {
        h: own.height,
        fwd: own.forward.unwrap_or(0.0),
        back: own.facing == Some(SeatFront::Back),
        legs_out: own.legs == Some(Legs::Out),
        pedals: own.pedals.as_ref().map(|p| SeatPedals {
            h: p.height,
            fwd: p.forward.unwrap_or(0.0),
            crank: p.crank,
        }),
        recline: own.recline.map(|r| (r * std::f64::consts::PI) / 180.0),
        ..Seat::default()
    }
}

/// Feet up on a footstool: the heels `heel` m in from its near edge (at most to its middle), else as far in as the legs
/// reach, at least `edge` m; the ankles `ankle` over its top (body scale 1), at most `side` m to one side of the hips.
/// The legs reach `reach` of their length, no nearer than `near` of it, slid forward in the seat up to `slide` m for
/// it, slouching back `slouch` rad a metre slid. Not for what is done with the hands or the legs on a seat.
pub struct FeetUp {
    pub heel: f64,
    pub edge: f64,
    pub ankle: f64,
    pub side: f64,
    pub reach: f64,
    pub near: f64,
    pub slide: f64,
    pub slouch: f64,
}
pub const FEET_UP: FeetUp = FeetUp {
    heel: 0.14,
    edge: 0.03,
    ankle: 0.075,
    side: 0.3,
    reach: 0.995,
    near: 0.6,
    slide: 0.18,
    slouch: 1.4,
};
pub const NO_FEET_UP: [&str; 5] = ["music", "meditate", "toilet", "bath", "wash"];
/// On a footrest (`Seat.rest`): the ankle this far (m, for the reference height) behind its front, the ball of the foot on it.
pub const REST_BACK: f64 = 0.09;
/// The sofas slept on for the night by whoever has no bed: lain along the seat, the head at one arm, under a blanket.
pub const SOFA_NIGHTS: [&str; 5] = [
    "sofa",
    "loveseat",
    "sofaDesign",
    "sofaThree",
    "sofaThreeSeat",
];
/// Beds whose sleepers get a blanket (pack hammocks and nap pods don't), and the sofas slept on for the night.
pub fn blanket_beds() -> Vec<&'static str> {
    let mut v = vec![
        "bed",
        "lazy.snoozecloudBed",
        "bedSingle",
        "bedBunk",
        "bedFuton",
        "bedKing",
        "bedDouble",
        "bedQueenUpholstered",
        "bedCanopy",
        "kidsBed",
        "kidsBedCar",
        "wallBed",
        "bedDaybed",
    ];
    v.extend(SOFA_NIGHTS);
    v
}
/// The part of a bed whose colour its sleepers' quilts take: the one the player paints as its "Bedding", else this.
pub fn quilt_part(def: &str) -> Option<&'static str> {
    match def {
        "bedFuton" => Some("quilt_oat"),
        "wallBed" | "lazy.snoozecloudBed" => Some("throw"),
        _ => None,
    }
}
/// The thighs' turn forward from the hips (rad) in `sit`, that the shells' seated corrective is made for (76 deg).
pub const SIT_FLEX: f64 = 76.0 * std::f64::consts::PI / 180.0;
/// The thighs' turn (rad, their mean) below which the shells keep their standing shape.
pub const SIT_FROM: f64 = 15.0 * std::f64::consts::PI / 180.0;
/// A quilt's colour until its bed's file says (sRGB).
pub const QUILT_COLOUR: &str = "#E7E0D4";
/// What is worn in the water where it isn't a towel (every shower, bath and tub is): swimwear in the hot tubs and the
/// cold plunge; and a towel where the use isn't a bath or a shower (the sauna).
pub fn bath_wear(def: &str) -> Option<Wear> {
    match def {
        "hotTubCedar" | "whirlpoolTub" | "hotHeaded.coldPlunge" => Some(Wear::Swim),
        "loner.soloSauna" | "sauna" => Some(Wear::Towel),
        _ => None,
    }
}
/// Two sleepers' quilts in a wide bed: each this much (m) wider on each side than half the bed and moved this much
/// towards its middle, so they overlap by four times it over the middle.
pub const BLANKET_MEET: f64 = 0.06;
/// Lying: height of the back above the feet line (body scale 1, for a grown-up's body), and how far the feet reach
/// past the slot centre.
pub const LIE_BACK: f64 = 0.1;
pub const LIE_CENTRE: f64 = 0.86;
/// In a hammock (`Bed.sling`): the pillow's thickness (m), the ankles' height over the sling (m, body scale 1), how far
/// inside the spreader bar they stay (m), the most the upper body rises (rad), how far the back lies above the sling's
/// top (m, its thickness), and how far the head's joint lies short of the pillow's middle (m).
pub struct SlingK {
    pub pillow: f64,
    pub ankle: f64,
    pub feet: f64,
    pub lift: f64,
    pub back: f64,
    pub crown: f64,
}
pub const SLING: SlingK = SlingK {
    pillow: 0.07,
    ankle: 0.07,
    feet: 0.12,
    lift: 0.7,
    back: 0.02,
    crown: 0.08,
};
/// A sling's top `d` m from its middle along the sleeper (a parabola from `low` to `end` at the bars).
pub fn sling_top(sling: &Sling, d: f64) -> f64 {
    sling.low + (sling.end - sling.low) * 1.0f64.min((d / sling.half).powi(2))
}
/// Getting into bed over its foot (its sides blocked): where the hips sit down, forward of the slot centre (body scale 1).
pub const LIE_ENTRY: f64 = 0.55;
/// Getting into bed from its side: how far in from its edge the hips sit down (body scale 1).
pub const SIDE_IN: f64 = 0.2;
/// Beds too short to lie on flat: dozed or slept on curled up on the side (`lieCurl`).
pub const CURLED_BEDS: [&str; 4] = ["gloomy.windowSeat", "sofa", "loveseat", "sofaDesign"];
/// Beds lain on at full length on the side rather than the back (a daybed, a sofa by day: `lieSide`).
pub const SIDE_BEDS: [&str; 1] = ["bedDaybed"];
/// Pedalling: a turn's length (s) when the object's loop isn't playing, and the ankle's place over the pedal's axle
/// (m up and forward, body scale 1).
pub struct Pedal {
    pub turn: f64,
    pub ankle: [f64; 2],
}
pub const PEDAL: Pedal = Pedal {
    turn: 1.2,
    ankle: [0.08, -0.09],
};
/// On the weight bench: the knee this share of the thigh's length on from the hip, towards the feet.
pub const BENCH_KNEE: f64 = 0.92;
/// The hips' joints this far (m, the reference body) out from the middle.
pub const BENCH_HIP: f64 = 0.09;
/// Legs out along a seat: the ankles this far below the hips' joints (m, body scale 1).
pub const LEGS_OUT_DROP: f64 = 0.04;
/// How a held part is held (content `held.grip`).
pub type HeldGrip = Grip;

/// Where the legs are in a clip (`measureLegs`; body space, scale 1).
#[derive(Clone, Copy, Debug, Default)]
pub struct LegFit {
    pub l: LegSide,
    pub r: LegSide,
    /// The ankle joints' height standing (the `idle` clip's), for feet put on the floor (`seatLegs`).
    pub ankle: f64,
    /// The spine's base (spine_01) and the head's joint: height and depth.
    pub spine: [f64; 2],
    pub head: [f64; 2],
}

/// Sitting down and getting up (from a chair or the floor): no held prop drawn meanwhile.
pub fn rising() -> Vec<String> {
    let mut v = vec!["sitDown".to_string(), "standUp".to_string()];
    for f in FLOOR_SITS {
        v.push(format!("sitDown{}", f.name));
        v.push(format!("standUp{}", f.name));
    }
    v
}
/// Sitting on the floor, and sitting down there.
pub fn on_floor() -> Vec<String> {
    FLOOR_SITS
        .iter()
        .flat_map(|f| [format!("sit{}", f.name), format!("sitDown{}", f.name)])
        .collect()
}
/// How a seat `h` m over the floor under it is sat on: on a chair's clips (''), or on the floor by the floor clips:
/// under 0.2 m cross-legged on a floor cushion or a hearth's (`Floor`), under 0.07 m on the ground against a tree's
/// trunk (`Ground`).
pub fn floor_sit(h: f64) -> &'static str {
    if h < 0.07 {
        "Ground"
    } else if h < 0.2 {
        "Floor"
    } else {
        ""
    }
}
/// The clips of each way of sitting (`floor_sit`): sitting, sitting down and getting up.
pub struct SitClips {
    pub sit: String,
    pub down: String,
    pub up: String,
}
pub fn sit_clips(name: &str) -> SitClips {
    SitClips {
        sit: format!("sit{name}"),
        down: format!("sitDown{name}"),
        up: format!("standUp{name}"),
    }
}
/// Clips whose legs are placed by `legTo`: sitting (pedalling, legs out along a chaise), lying (in a hammock) and riding a bike.
pub fn leg_clips() -> Vec<String> {
    let mut v: Vec<String> = ["sit", "sitHands", "lie"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(
        RIDE_BIKE
            .iter()
            .chain(RIDE_BIKE_CHILD.iter())
            .map(|r| r.clip.clone()),
    );
    v
}
/// Pelvis offset of the seated clip for one body (scale 1).
#[derive(Clone, Copy, Debug, Default)]
pub struct SeatFit {
    pub y: f64,
    pub z: f64,
}

/// A thing a Sim stands up on to use it (content `stand`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandOn {
    pub h: f64,
    pub motion: Option<client_base::content_types_a::StandMotion>,
}
/// What Sims hold while they use it (content `held`): its parts' prop keys and how.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldProp {
    pub keys: Vec<String>,
    pub grip: Grip,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Quilt {
    pub key: String,
    pub colour: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footstool {
    pub hw: f64,
    pub hd: f64,
    pub yaw: f64,
}
/// Something to ride: how it's drawn ridden, its nodes' prop keys, how many times as fast as walking it goes, and which
/// way its model's +x points where it stands (rad, as an object's yaw).
#[derive(Clone, Debug, PartialEq)]
pub struct Ride {
    pub mount: Mount,
    pub keys: Vec<String>,
    pub speed: f64,
    pub yaw: f64,
}

#[derive(Clone, Debug)]
pub struct PlacedObject {
    pub def: String,
    /// How its uses are done, by action tag (content `how`: `actions::action`'s manner).
    pub how: Option<std::rc::Rc<std::collections::BTreeMap<String, String>>>,
    /// Facing (0..3, as the simulation's `rot`).
    pub rot: i32,
    /// Its turn (rad): `rot`'s quarter turns and a freely turned thing's own (`turn`), as it's drawn.
    pub yaw: f64,
    /// Where Sims sit on it (see `seat_of`; resized taller or shorter, the seat moves with it).
    pub seat: Seat,
    /// What Sims stand up on to use it (content `stand`; resized, it moves too), or None.
    pub stand: Option<StandOn>,
    pub held: Option<HeldProp>,
    /// Metres taller than its kind (the player's resizing): mattresses rise with it too.
    pub lift: f64,
    /// Something to sit or lie on (a seat or a bed, by its interactions or the tables above).
    pub restful: bool,
    /// A top sat at by a use of its own: its chairs don't move (`cornerOf`).
    pub built_in: bool,
    /// A bed's bedding, whose colour its sleepers' quilts take.
    pub quilt: Option<Quilt>,
    pub footstool: Option<Footstool>,
    pub ride: Option<Ride>,
    pub cx: f64,
    pub cz: f64,
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
}

impl PlacedObject {
    /// The manner its use done as action `tag` is done in (content `how[tag]`; '' for the tag's own).
    pub fn how(&self, tag: &str) -> &str {
        self.how
            .as_ref()
            .and_then(|h| h.get(tag))
            .map_or("", String::as_str)
    }
}

/// Every seat's key, for tests.
pub fn seat_keys() -> Vec<&'static String> {
    seats().keys().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furniture_counts() {
        assert_eq!(seats().len(), 77);
        assert_eq!(beds().len(), 27);
        assert_eq!(bunks()["bedBunk"], vec![0.44, 1.38]);
    }

    #[test]
    fn floors_and_seats() {
        assert_eq!(floor_sit(0.05), "Ground");
        assert_eq!(floor_sit(0.14), "Floor");
        assert_eq!(floor_sit(0.45), "");
        assert_eq!(seat_of(None, "sofa").h, 0.44);
        assert_eq!(seat_of(None, "unknownThing").h, 0.45);
        assert_eq!(
            sling_top(
                &Sling {
                    low: 0.4,
                    end: 0.8,
                    half: 1.0,
                    head: 0.0
                },
                2.0
            ),
            0.8
        );
    }
}
