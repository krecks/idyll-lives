//! Households' cars as the street draws them: their bodies (made of the street's plain-finish
//! primitives, `paint_car`), their paints, and where a house's car parks on its driveway (`park_car`), the same for the
//! town as it is made, the menus' town and the game, so a car stands where the town showed it. The work taxi's look too
//! (`paint_taxi`), and which of the snapshot's car rows is which (`car_row_at`, `car_row_is_taxi`). Where a car is drawn
//! between two snapshots is `way`.
//!
//! Engine-neutral: the street and the moving cars draw them.

pub mod way;

pub use crate::street::painter::Painter;
pub use client_worldgen::garage::{GARAGE_DEPTH, GARAGE_WIDTH};

use crate::characters::rig::wrap_angle;
use crate::geometry::{EASE, V3, facing};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::{js, noise, pmath};
use client_worldgen::garage::Rect;

/// Car paints.
pub const CAR_PAINT: [&str; 10] = [
    "#C9CDD2", "#F0F0EC", "#1E2328", "#2B4A7A", "#9E2A2B", "#56684C", "#7C8288", "#C8B48E",
    "#6E8FB0", "#5B2333",
];

/// A number 0..1 from a spot and a salt: the same each time (what the street and the cars look like).
pub fn hash(x: f64, z: f64, salt: f64) -> f64 {
    // (The spot to 0.1 m: noise's lattice hash.)
    noise::hash(js::round(x * 10.0), js::round(z * 10.0), salt)
}

/// One of `list`, by `hash`.
pub fn pick<T>(list: &[T], x: f64, z: f64, salt: f64) -> &T {
    &list[(hash(x, z, salt) * list.len() as f64).floor() as usize % list.len()]
}

// ---- cars ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct CarBody {
    /// As content's `carBodies` (`careers.json`), in the same order: a car's body is its index.
    pub id: &'static str,
    pub len: f64,
    pub wid: f64,
    pub wheel_r: f64,
    pub wheel_base: f64,
    /// Side profile of the lower body (z forward, y up), convex, counter-clockwise; its first two points the sills, at
    /// the ground clearance (a saloon's 0.13-0.16 m, a compact SUV's 0.2 m, and a little for the sills).
    pub low: &'static [[f64; 2]],
    /// Greenhouse: base rear z, base front z, roof rear z, roof front z, belt y, roof y.
    pub cabin: [f64; 6],
    /// How far in from the sides the roof is (m; absent 0.25): a boxy van's or off-roader's less.
    pub roof_in: Option<f64>,
    /// Along the side window (0 its front, 1 its back): where the front door ends, the back door begins and ends
    /// (absent: about halves, `DOOR_SPLIT`).
    pub doors: Option<[f64; 3]>,
    /// The side windows glazed only so far back (0..1 of the side window): a van's back is panelled.
    pub side_glass: Option<f64>,
    /// No back window (a van's back doors are panelled).
    pub blind_rear: bool,
    /// An open load bed from z0 to z1 behind the cab (a pickup's).
    pub bed: Option<[f64; 2]>,
    /// A spare wheel on its back (an off-roader's) and a roof rack.
    pub spare: bool,
    pub rack: bool,
    /// Bright trim (an executive saloon's): a chrome line under its windows and a chrome grille, whatever its age.
    pub chrome: bool,
    /// The headlights' foot (m; absent: a little over the wheels' tops), set into its nose and tail wherever they are
    /// at that height.
    pub lights: Option<f64>,
    /// A dark rubbing strip along its sides from this height (m), between the wheels' arches (a van's, an off-roader's).
    pub strip: Option<f64>,
}

/// `CarBody.doors` when a body says none.
const DOOR_SPLIT: [f64; 3] = [0.505, 0.535, 0.97];

/// How old a car is (sim-core `content::CarAge`, by the grade of its owner's job): 0 old (its paint faded and dull, its
/// bumpers grey), 1 used (as every car was before), 2 new (glossy, bumpers in its paint, a chrome line under its windows).
pub type CarAge = u8;
/// A car's age as the structure gives it (`CarInfo.age`; absent or out of range: used).
pub fn car_age(age: Option<f64>) -> CarAge {
    match age {
        Some(0.0) => 0,
        Some(2.0) => 2,
        _ => 1,
    }
}

/// The paint's roughness by age, and how far an old car's has faded (towards `FADED`).
const AGE_GLOSS: [f64; 3] = [0.46, 0.2, 0.09];
const FADE: f64 = 0.2;
const FADED: &str = "#B9B6AC";
const CHROME: &str = "#C9CED3";

const NONE: CarBody = CarBody {
    id: "",
    len: 0.0,
    wid: 0.0,
    wheel_r: 0.0,
    wheel_base: 0.0,
    low: &[],
    cabin: [0.0; 6],
    roof_in: None,
    doors: None,
    side_glass: None,
    blind_rear: false,
    bed: None,
    spare: false,
    rack: false,
    chrome: false,
    lights: None,
    strip: None,
};

pub static CARS: [CarBody; 8] = [
    // Saloon.
    CarBody {
        id: "saloon",
        len: 4.4,
        wid: 1.78,
        wheel_r: 0.32,
        wheel_base: 2.65,
        low: &[
            [-2.2, 0.17],
            [2.2, 0.17],
            [2.24, 0.52],
            [2.14, 0.74],
            [0.95, 0.88],
            [-1.35, 0.93],
            [-2.12, 0.88],
            [-2.24, 0.58],
        ],
        cabin: [-1.4, 0.95, -0.8, 0.16, 0.9, 1.42],
        ..NONE
    },
    // Hatchback.
    CarBody {
        id: "hatchback",
        len: 4.0,
        wid: 1.74,
        wheel_r: 0.31,
        wheel_base: 2.5,
        low: &[
            [-1.98, 0.17],
            [2.0, 0.17],
            [2.04, 0.52],
            [1.96, 0.72],
            [0.85, 0.87],
            [-1.9, 0.93],
            [-2.02, 0.6],
        ],
        cabin: [-1.9, 0.88, -1.72, 0.08, 0.9, 1.46],
        ..NONE
    },
    // SUV.
    CarBody {
        id: "suv",
        len: 4.6,
        wid: 1.88,
        wheel_r: 0.37,
        wheel_base: 2.75,
        low: &[
            [-2.3, 0.23],
            [2.3, 0.23],
            [2.34, 0.66],
            [2.24, 0.92],
            [1.25, 1.02],
            [-2.25, 1.06],
            [-2.34, 0.7],
        ],
        cabin: [-2.24, 1.28, -2.14, 0.48, 1.02, 1.76],
        ..NONE
    },
    // Estate.
    CarBody {
        id: "estate",
        len: 4.6,
        wid: 1.8,
        wheel_r: 0.32,
        wheel_base: 2.7,
        low: &[
            [-2.3, 0.17],
            [2.3, 0.17],
            [2.34, 0.52],
            [2.24, 0.74],
            [1.05, 0.88],
            [-2.25, 0.93],
            [-2.33, 0.6],
        ],
        cabin: [-2.24, 1.05, -2.1, 0.25, 0.9, 1.45],
        ..NONE
    },
    // Van: a short bonnet, a tall box, glass only in the cab and at the front, panelled behind (a trade's).
    CarBody {
        id: "van",
        len: 5.0,
        wid: 1.98,
        wheel_r: 0.34,
        wheel_base: 2.95,
        low: &[
            [-2.44, 0.2],
            [2.4, 0.2],
            [2.5, 0.5],
            [2.46, 0.86],
            [1.5, 1.08],
            [-2.46, 1.12],
            [-2.5, 0.55],
        ],
        cabin: [-2.46, 1.5, -2.42, 0.75, 1.08, 1.98],
        roof_in: Some(0.12),
        doors: Some([0.39, 0.41, 0.7]),
        side_glass: Some(0.39),
        blind_rear: true,
        lights: Some(0.66),
        strip: Some(0.42),
        ..NONE
    },
    // Pickup: a double cab and an open load bed behind it, high on its wheels.
    CarBody {
        id: "pickup",
        len: 5.2,
        wid: 1.86,
        wheel_r: 0.38,
        wheel_base: 3.08,
        low: &[
            [-2.55, 0.3],
            [2.5, 0.3],
            [2.6, 0.6],
            [2.55, 0.95],
            [1.35, 1.1],
            [-2.58, 1.1],
            [-2.6, 0.62],
        ],
        cabin: [-0.95, 1.3, -0.9, 0.55, 1.1, 1.82],
        roof_in: Some(0.2),
        bed: Some([-2.5, -1.0]),
        lights: Some(0.7),
        ..NONE
    },
    // Off-roader: boxy and upright, high off the ground, a spare wheel on its back and a rack on its roof.
    CarBody {
        id: "offRoader",
        len: 4.6,
        wid: 1.9,
        wheel_r: 0.39,
        wheel_base: 2.75,
        low: &[
            [-2.05, 0.34],
            [2.18, 0.34],
            [2.3, 0.58],
            [2.28, 0.96],
            [1.3, 1.1],
            [-2.08, 1.12],
            [-2.1, 0.6],
        ],
        cabin: [-2.08, 1.3, -2.06, 1.0, 1.12, 1.95],
        roof_in: Some(0.1),
        doors: Some([0.42, 0.45, 0.78]),
        spare: true,
        rack: true,
        lights: Some(0.72),
        strip: Some(0.44),
        ..NONE
    },
    // Executive saloon: long and low, a long bonnet, a sloping back, bright trim.
    CarBody {
        id: "executive",
        len: 4.9,
        wid: 1.86,
        wheel_r: 0.34,
        wheel_base: 2.97,
        low: &[
            [-2.4, 0.16],
            [2.38, 0.16],
            [2.45, 0.5],
            [2.36, 0.7],
            [1.2, 0.85],
            [-1.6, 0.9],
            [-2.36, 0.86],
            [-2.45, 0.56],
        ],
        cabin: [-1.75, 1.15, -0.95, 0.12, 0.88, 1.43],
        roof_in: Some(0.26),
        chrome: true,
        lights: Some(0.54),
        ..NONE
    },
];

/// The bodies a town gives a household's car before anyone's job says otherwise (`park_car`): the first four, the family cars.
pub const FAMILY_CARS: usize = 4;

/// `hex` mixed with `with` by `t` (0: `hex`).
fn mix(hex: &str, with: &str, t: f64) -> String {
    let a = js::parse_int(&hex[1..], 16) as i64;
    let b = js::parse_int(&with[1..], 16) as i64;
    let c = [16, 8, 0].map(|sh| {
        js::round((((a >> sh) & 255) as f64) * (1.0 - t) + (((b >> sh) & 255) as f64) * t) as i64
    });
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The paint a body is painted in to be tinted copy by copy (the parked cars of a body and age are one draw, each car's
/// paint its copy's colour, `car_paint_colour`): white, never faded (an old car's fade is in its colour). No other part
/// of a car is pure white, so the tint goes on the paint alone.
pub const TINT_PAINT: &str = "#FFFFFF";

/// A car's paint as its age shows it: its colour and roughness.
fn aged(paint: &str, age: CarAge) -> (String, f64) {
    let colour = if age == 0 && paint != TINT_PAINT {
        mix(paint, FADED, FADE)
    } else {
        paint.to_string()
    };
    (
        colour,
        AGE_GLOSS.get(age as usize).copied().unwrap_or(AGE_GLOSS[1]),
    )
}

/// A car's paint (`CAR_PAINT`, sRGB) as its age shows it: the colour `paint_car` paints its body in, a parked one's tint.
pub fn car_paint_colour(paint: &str, age: CarAge) -> String {
    aged(paint, age).0
}

/// Doors (as sim-core `cars::DOORS`): 0 front left (the driver's, on the car's -x side: its left as the game shows it,
/// for traffic on the right, sim-core `cars::right_of`), 1 front right, 2 back left, 3 back right.
pub const DOORS: usize = 4;
/// How wide a door opens (degrees), wide open; the room (m) beside a car's side it needs for that (sim-core
/// `cars::SWING`); and how far out from the side (m) a door opened only part way reaches, where a driver squeezes in or
/// out by it (`cars::DOOR_OUT`: `Car::door_in_bay`, a car in a full row of bays).
pub const DOOR_OPEN: f64 = 62.0;
pub const DOOR_SWING_ROOM: f64 = 1.2;
pub const DOOR_OUT: f64 = 0.45;
/// The simulation asks its tiles (a metre each) clear as far out as `DOOR_SWING_ROOM`: a car this much further off is
/// still in the way (m).
const SWING_TILE: f64 = 0.3;

/// A car standing somewhere: its middle, its yaw (rad, as the sim's: its front along (sin, cos)), its body's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarAt {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub len: f64,
    pub wid: f64,
}

/// How wide (degrees) door `d` of `car` (its body `body`) opens with `others` standing round it: wide open
/// (`DOOR_OPEN`), unless another car beside it on that door's side leaves too little room there for that
/// (`DOOR_SWING_ROOM` as the simulation's tiles have it: a full row of bays, 3 m apart); then only part way, its rear
/// edge `DOOR_OUT` out from the side as the sim has it, and never as far as the other car. `others` may hold `car`
/// itself (the same reference): it is left out.
pub fn door_swing(body: &CarBody, d: usize, car: &CarAt, others: &[CarAt]) -> f64 {
    let Door {
        side,
        hinge,
        rear_belt,
        rear_low,
        ..
    } = car_door(body, d);
    let long = hinge - rear_belt.min(rear_low);
    let (s, c) = (pmath::sin(car.yaw), pmath::cos(car.yaw));
    let mut gap = f64::INFINITY;
    for o in others {
        if std::ptr::eq(o, car) {
            continue;
        }
        let (dx, dz) = (o.x - car.x, o.z - car.z);
        if dx.abs() > 8.0 || dz.abs() > 8.0 {
            continue;
        }
        // (Its corners in this car's frame: across it, +x on the door's side, and along it.)
        let (os, oc) = (pmath::sin(o.yaw), pmath::cos(o.yaw));
        let (mut near, mut v0, mut v1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (cx, cz) = (
                dx + (u * o.wid * oc) / 2.0 + (v * o.len * os) / 2.0,
                dz - (u * o.wid * os) / 2.0 + (v * o.len * oc) / 2.0,
            );
            let across = side * (cx * c - cz * s);
            let along = cx * s + cz * c;
            near = near.min(across);
            v0 = v0.min(along);
            v1 = v1.max(along);
        }
        // (Beside the door: on its side, and reaching along the car past it.)
        if near > body.wid / 2.0 - 0.2 && v0 < hinge && v1 > hinge - long {
            gap = gap.min(near - body.wid / 2.0);
        }
    }
    if gap >= DOOR_SWING_ROOM + SWING_TILE {
        return DOOR_OPEN;
    }
    let out = 0f64.max(DOOR_OUT.min(gap - 0.1));
    DOOR_OPEN.min((pmath::asin(1f64.min(out / long)) * 180.0) / std::f64::consts::PI)
}

/// Paint of the inside of a car, where an open door shows it.
const INSIDE: &str = "#26282B";

/// Where door `d` of a body is: its side (+1: +x), its hinge (front edge, z), its rear edge at the belt line and at the
/// sill, its sill's height, and the part of the side window it carries (`u0`..`u1`, front to back).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Door {
    pub side: f64,
    pub hinge: f64,
    pub rear_belt: f64,
    pub rear_low: f64,
    pub sill: f64,
    pub u0: f64,
    pub u1: f64,
}

pub fn car_door(body: &CarBody, d: usize) -> Door {
    let [br, bf, ..] = body.cabin;
    let [f1, r0, r1] = body.doors.unwrap_or(DOOR_SPLIT);
    // (The left doors on -x: facing +z, the car's right is +x.)
    let side = if d.is_multiple_of(2) { -1.0 } else { 1.0 };
    let at = |u: f64| bf + (br - bf) * u;
    let arch = body.wheel_r + 0.1;
    let sill = body.low[..2]
        .iter()
        .map(|q| q[1])
        .fold(f64::NEG_INFINITY, f64::max)
        + 0.1;
    if d < 2 {
        return Door {
            side,
            hinge: bf.min(body.wheel_base / 2.0 - arch),
            rear_belt: at(f1),
            rear_low: at(f1),
            sill,
            u0: 0.0,
            u1: f1,
        };
    }
    Door {
        side,
        hinge: at(r0),
        rear_belt: at(r1),
        rear_low: at(r1).max(-body.wheel_base / 2.0 + arch),
        sill,
        u0: r0,
        u1: r1,
    }
}

/// A parked car in `p`'s frame (front towards +z), sitting on the ground at `y`. `apart`: without its doors, the inside
/// showing where they go (each drawn on its own, `paint_door`, to open). `wheels`: with its wheels (the street's);
/// without, their arches only, the wheels drawn on their own to turn and steer (`paint_wheel`, `wheel_at`: the game's
/// cars). `age`: how old it looks (`CarAge`).
pub fn paint_car(
    p: &mut Painter,
    body: &CarBody,
    paint: &str,
    apart: bool,
    wheels: bool,
    age: CarAge,
) {
    // (Its boxes, the bumpers, lights, plates and mirrors, chamfered as the street's are: `Geo::easing`.)
    let was = p.geo.ease;
    p.geo.easing(EASE);
    body_of(p, body, paint, apart, wheels, age);
    p.geo.easing(was);
}

/// Corners of a body's side profile that turn more than this (its cosine: 55°) are cut in two, each half turning under
/// the 60° an edge shows hard at.
const PROFILE_TURN: f64 = 0.5736;
/// How far back along each side a cut corner starts (m), at most a third of the shorter side.
const PROFILE_CUT: f64 = 0.06;
/// How far in the body's sides are drawn from its profile, all round (m): the chamfer between them and its top, nose and
/// tail is that wide in the profile's plane...
const SIDE_IN: f64 = 0.035;
/// ...and this wide across the car (m).
const TOP_IN: f64 = 0.045;

/// `low` with its sharp corners cut (`PROFILE_TURN`), but the sills' (its first two points, on the underside).
fn cut_profile(low: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let unit = |z: f64, y: f64| {
        let l = (z * z + y * y).sqrt();
        let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
        (z / l, y / l, l)
    };
    let n = low.len();
    for i in 0..n {
        let (prev, at, next) = (low[(i + n - 1) % n], low[i], low[(i + 1) % n]);
        let (az, ay, al) = unit(at[0] - prev[0], at[1] - prev[1]);
        let (bz, by, bl) = unit(next[0] - at[0], next[1] - at[1]);
        if i < 2 || az * bz + ay * by > PROFILE_TURN {
            out.push([at[0], at[1]]);
            continue;
        }
        let k = PROFILE_CUT.min(al / 3.0).min(bl / 3.0);
        out.push([at[0] - az * k, at[1] - ay * k]);
        out.push([at[0] + bz * k, at[1] + by * k]);
    }
    out
}

/// A convex, counter-clockwise profile drawn in `d` m all round, each side parallel to its own.
fn inset_profile(low: &[[f64; 2]], d: f64) -> Vec<[f64; 2]> {
    // (Each side's inward normal; a point moves along the two at its corner, as far as keeps both sides `d` in.)
    let normal = |a: [f64; 2], b: [f64; 2]| {
        let (dz, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dz * dz + dy * dy).sqrt();
        let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
        [-dy / l, dz / l]
    };
    let n = low.len();
    (0..n)
        .map(|i| {
            let at = low[i];
            let n1 = normal(low[(i + n - 1) % n], at);
            let n2 = normal(at, low[(i + 1) % n]);
            let k = d / 0.2f64.max(1.0 + n1[0] * n2[0] + n1[1] * n2[1]);
            [at[0] + (n1[0] + n2[0]) * k, at[1] + (n1[1] + n2[1]) * k]
        })
        .collect()
}

/// How far the greenhouse's corner pillars are cut back each way (m)...
const PILLAR_CUT: f64 = 0.04;
/// ...and how far its roof's edge is eased: the sides end this far under the roof, the roof this far in from them (m).
/// No edge of it turns 60°.
const ROOF_EASE: f64 = 0.035;

/// A body's greenhouse (`CarBody.cabin`) as `paint_car` and `paint_door` draw it: at `v` of the way from the belt (0) to
/// the roof (1), its half-width `x`, its front's and back's z and its height; and the side window on side `s`, `u` from
/// its front (0, where the front pillar's cut ends) to its back (1), `v` from the belt to the sides' top (`top`).
struct Greenhouse {
    top: f64,
    hb: f64,
    hr: f64,
    br: f64,
    bf: f64,
    rr: f64,
    rf: f64,
    yb: f64,
    yr: f64,
}

impl Greenhouse {
    fn of(body: &CarBody) -> Greenhouse {
        let hw = body.wid / 2.0;
        let [br, bf, rr, rf, yb, yr] = body.cabin;
        Greenhouse {
            top: 1.0 - ROOF_EASE / (yr - yb),
            hb: hw - 0.07,
            hr: hw - body.roof_in.unwrap_or(0.25),
            br,
            bf,
            rr,
            rf,
            yb,
            yr,
        }
    }
    fn x(&self, v: f64) -> f64 {
        self.hb + (self.hr - self.hb) * v
    }
    fn front(&self, v: f64) -> f64 {
        self.bf + (self.rf - self.bf) * v
    }
    fn back(&self, v: f64) -> f64 {
        self.br + (self.rr - self.br) * v
    }
    fn y(&self, v: f64) -> f64 {
        self.yb + (self.yr - self.yb) * v
    }
    fn side(&self, s: f64, u: f64, v: f64) -> V3 {
        let w = v * self.top;
        let (z0, z1) = (self.front(w) - PILLAR_CUT, self.back(w) + PILLAR_CUT);
        [s * self.x(w), self.y(w), z0 + (z1 - z0) * u]
    }
    // The pillars at its corners cut back (`PILLAR_CUT`): at a level `v` of the way up, the corners round it from the
    // windscreen's right one (`s` its side: +1 right, -1 left).
    fn screen(&self, s: f64, v: f64) -> V3 {
        [s * (self.x(v) - PILLAR_CUT), self.y(v), self.front(v)]
    }
    fn side_front(&self, s: f64, v: f64) -> V3 {
        [s * self.x(v), self.y(v), self.front(v) - PILLAR_CUT]
    }
    fn side_back(&self, s: f64, v: f64) -> V3 {
        [s * self.x(v), self.y(v), self.back(v) + PILLAR_CUT]
    }
    fn rear(&self, s: f64, v: f64) -> V3 {
        [s * (self.x(v) - PILLAR_CUT), self.y(v), self.back(v)]
    }
}

/// `x`, or 1 where it is 0 or NaN (`Math.hypot(...) || 1`).
fn or1(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() { 1.0 } else { x }
}

/// A quad `q` facing `out` in the paint, a glass sub-rectangle (`u0, u1, v0, v1`) inset into it, and a pillar's strip.
fn quad(
    p: &mut Painter,
    (colour, gloss): (&str, f64),
    q: &[V3; 4],
    out: V3,
    glass: Option<[f64; 4]>,
    pillar: Option<f64>,
) {
    p.paint(colour, gloss, 0.0).poly(q, out);
    let Some([u0, u1, v0, v1]) = glass else {
        return;
    };
    // Bilinear sub-rectangle of the quad (q0..q1 along the bottom, q3..q2 along the top).
    let len = or1(pmath::hypot3(out[0], out[1], out[2]));
    let at = |u: f64, v: f64| -> V3 {
        let mut n = [0.0; 3];
        for k in 0..3 {
            let b = q[0][k] + (q[1][k] - q[0][k]) * u;
            let t = q[3][k] + (q[2][k] - q[3][k]) * u;
            n[k] = b + (t - b) * v + (out[k] / len) * 0.006;
        }
        n
    };
    p.paint("#1C252D", 0.06, 0.0)
        .poly(&[at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)], out);
    if let Some(mid) = pillar {
        let lift = |v: V3| -> V3 {
            [
                v[0] + (out[0] / len) * 0.004,
                v[1] + (out[1] / len) * 0.004,
                v[2] + (out[2] / len) * 0.004,
            ]
        };
        p.paint(colour, gloss, 0.0).poly(
            &[
                lift(at(mid - 0.025, 0.0)),
                lift(at(mid + 0.025, 0.0)),
                lift(at(mid + 0.025, 1.0)),
                lift(at(mid - 0.025, 1.0)),
            ],
            out,
        );
    }
}

fn body_of(p: &mut Painter, body: &CarBody, paint: &str, apart: bool, wheels: bool, age: CarAge) {
    let wid = body.wid;
    let low = cut_profile(body.low);
    let (colour, gloss) = aged(paint, age);
    let paint_in = (colour.as_str(), gloss);
    let hw = wid / 2.0;
    let inner = hw - TOP_IN;
    // (Drawn in all round, so the chamfer between a side and the top, the nose or the tail is the same everywhere.)
    let shrunk = inset_profile(&low, SIDE_IN);
    p.paint(paint_in.0, paint_in.1, 0.0);
    // Sides, chamfers and the perimeter.
    for side in [-1.0, 1.0] {
        let pts: Vec<V3> = shrunk.iter().map(|&[z, y]| [side * hw, y, z]).collect();
        p.poly(&pts, [side, 0.0, 0.0]);
    }
    for i in 0..low.len() {
        let [z0, y0] = low[i];
        let [z1, y1] = low[(i + 1) % low.len()];
        let l = or1(pmath::hypot(z1 - z0, y1 - y0));
        let (ny, nz) = (-(z1 - z0) / l, (y1 - y0) / l);
        if ny < -0.9 {
            p.paint("#202224", 0.8, 0.0);
        }
        p.poly(
            &[
                [-inner, y0, z0],
                [inner, y0, z0],
                [inner, y1, z1],
                [-inner, y1, z1],
            ],
            [0.0, ny, nz],
        );
        for side in [-1.0, 1.0] {
            let (s0, s1) = (shrunk[i], shrunk[(i + 1) % low.len()]);
            let n = [side * 0.7, ny * 0.7, nz * 0.7];
            p.poly(
                &[
                    [side * hw, s0[1], s0[0]],
                    [side * hw, s1[1], s1[0]],
                    [side * inner, y1, z1],
                    [side * inner, y0, z0],
                ],
                n,
            );
        }
        if ny < -0.9 {
            p.paint(paint_in.0, paint_in.1, 0.0);
        }
    }
    // Greenhouse: painted frame and roof, glass inset into it.
    let [br, bf, _, _, yb, yr] = body.cabin;
    let hr = hw - body.roof_in.unwrap_or(0.25);
    let [f1, r0, _] = body.doors.unwrap_or(DOOR_SPLIT);
    let side_glass = body.side_glass.unwrap_or(1.0);
    let gh = Greenhouse::of(body);
    let c = PILLAR_CUT;
    let t = gh.top;
    let ws = facing_out(
        &[gh.screen(-1.0, 0.0), gh.screen(1.0, 0.0), gh.screen(1.0, t)],
        [0.0, 0.6, 1.0],
    );
    quad(
        p,
        paint_in,
        &[
            gh.screen(-1.0, 0.0),
            gh.screen(1.0, 0.0),
            gh.screen(1.0, t),
            gh.screen(-1.0, t),
        ],
        ws,
        Some([0.05, 0.95, 0.06, 0.9]),
        None,
    );
    let rw = facing_out(
        &[gh.rear(1.0, 0.0), gh.rear(-1.0, 0.0), gh.rear(-1.0, t)],
        [0.0, 0.6, -1.0],
    );
    quad(
        p,
        paint_in,
        &[
            gh.rear(1.0, 0.0),
            gh.rear(-1.0, 0.0),
            gh.rear(-1.0, t),
            gh.rear(1.0, t),
        ],
        rw,
        if body.blind_rear {
            None
        } else {
            Some([0.06, 0.94, 0.1, 0.88])
        },
        None,
    );
    for s in [-1.0, 1.0] {
        // The corner pillars, painted.
        let a = [
            gh.screen(s, 0.0),
            gh.side_front(s, 0.0),
            gh.side_front(s, t),
            gh.screen(s, t),
        ];
        p.paint(paint_in.0, paint_in.1, 0.0)
            .poly(&a, facing_out(&a, [s, 0.3, 1.0]));
        let b = [
            gh.side_back(s, 0.0),
            gh.rear(s, 0.0),
            gh.rear(s, t),
            gh.side_back(s, t),
        ];
        p.paint(paint_in.0, paint_in.1, 0.0)
            .poly(&b, facing_out(&b, [s, 0.3, -1.0]));
    }
    for side in [-1.0, 1.0] {
        let q: [V3; 4] = if side > 0.0 {
            [
                gh.side(1.0, 0.0, 0.0),
                gh.side(1.0, 1.0, 0.0),
                gh.side(1.0, 1.0, 1.0),
                gh.side(1.0, 0.0, 1.0),
            ]
        } else {
            [
                gh.side(-1.0, 1.0, 0.0),
                gh.side(-1.0, 0.0, 0.0),
                gh.side(-1.0, 0.0, 1.0),
                gh.side(-1.0, 1.0, 1.0),
            ]
        };
        if !apart {
            // (Glazed from the front as far as `sideGlass`: on the left side the quad runs back to front.) (Its
            // B-pillar between the doors, where the glass runs past it: mirrored on the left so both sides match.)
            let (g0, g1) = if side > 0.0 {
                (0.05, 0.95f64.min(side_glass))
            } else {
                (0.05f64.max(1.0 - side_glass), 0.95)
            };
            let split = (f1 + r0) / 2.0;
            let pillar = if side_glass > split {
                Some(if side < 0.0 { 1.0 - split } else { split })
            } else {
                None
            };
            quad(
                p,
                paint_in,
                &q,
                facing_out(&q, [side, 0.3, 0.0]),
                Some([g0, g1, 0.1, 0.86]),
                pillar,
            );
            continue;
        }
        // The doors carry the side windows: the inside behind them.
        let n = facing_out(&q, [side, 0.3, 0.0]);
        p.paint(paint_in.0, paint_in.1, 0.0).poly(&q, n);
        let lifted = q.map(|[x, y, z]| [x + n[0] * 0.003, y + n[1] * 0.003, z + n[2] * 0.003]);
        p.paint(INSIDE, 0.9, 0.0).poly(&lifted, n);
        // (Panelled behind the doors' glass: a van's back, which no door carries.)
        let back = body.doors.map_or(DOOR_SPLIT[2], |d| d[2]);
        if side_glass < 1.0 && back < 1.0 {
            let at = |u: f64, v: f64| -> V3 {
                let [x, y, z] = gh.side(side, u, v);
                [x + side * 0.004, y, z]
            };
            let pts = if side > 0.0 {
                [at(back, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(back, 1.0)]
            } else {
                [at(1.0, 0.0), at(back, 0.0), at(back, 1.0), at(1.0, 1.0)]
            };
            p.paint(paint_in.0, paint_in.1, 0.0).poly(&pts, n);
        }
    }
    if apart {
        p.paint(INSIDE, 0.9, 0.0);
        for d in 0..DOORS {
            let Door {
                side,
                hinge,
                rear_belt,
                rear_low,
                sill,
                ..
            } = car_door(body, d);
            let x = side * (hw + 0.002);
            p.poly(
                &[
                    [x, sill, hinge],
                    [x, yb, hinge],
                    [x, yb, rear_belt],
                    [x, sill, rear_low],
                ],
                [side, 0.0, 0.0],
            );
        }
    }
    // The roof's eased edge, from the sides' top in to the roof, all round; the roof inside it.
    let edge = [
        gh.screen(1.0, t),
        gh.side_front(1.0, t),
        gh.side_back(1.0, t),
        gh.rear(1.0, t),
        gh.rear(-1.0, t),
        gh.side_back(-1.0, t),
        gh.side_front(-1.0, t),
        gh.screen(-1.0, t),
    ];
    let e = ROOF_EASE;
    let roof: [V3; 8] = [
        [gh.x(1.0) - e - c, yr, gh.front(1.0) - e],
        [gh.x(1.0) - e, yr, gh.front(1.0) - e - c],
        [gh.x(1.0) - e, yr, gh.back(1.0) + e + c],
        [gh.x(1.0) - e - c, yr, gh.back(1.0) + e],
        [-(gh.x(1.0) - e - c), yr, gh.back(1.0) + e],
        [-(gh.x(1.0) - e), yr, gh.back(1.0) + e + c],
        [-(gh.x(1.0) - e), yr, gh.front(1.0) - e - c],
        [-(gh.x(1.0) - e - c), yr, gh.front(1.0) - e],
    ];
    p.paint(paint_in.0, paint_in.1, 0.0);
    for i in 0..edge.len() {
        let j = (i + 1) % edge.len();
        let q = [edge[i], edge[j], roof[j], roof[i]];
        let mid = [
            (edge[i][0] + edge[j][0]) / 2.0,
            0.0,
            (edge[i][2] + edge[j][2]) / 2.0 - (gh.front(1.0) + gh.back(1.0)) / 2.0,
        ];
        let l = or1((mid[0] * mid[0] + mid[2] * mid[2]).sqrt());
        p.poly(&q, facing_out(&q, [mid[0] / l, 1.0, mid[2] / l]));
    }
    p.poly(&roof, [0.0, 1.0, 0.0]);
    // Wheels in dark arches, hubcaps with recessed centre caps.
    let r = body.wheel_r;
    for wz in [body.wheel_base / 2.0, -body.wheel_base / 2.0] {
        for side in [-1.0, 1.0] {
            p.paint("#141517", 0.9, 0.0).tube_part(
                'x',
                side * (hw + 0.002),
                side * (hw + 0.003),
                r,
                wz,
                r + 0.07,
                r + 0.07,
                12,
                true,
                0.0,
                std::f64::consts::PI,
            );
            if !wheels {
                continue;
            }
            p.paint("#1A1A1C", 0.85, 0.0);
            tyre(
                p,
                side * (hw - 0.22),
                side * (hw + 0.012),
                r,
                wz,
                r,
                TYRE_SHOULDER,
                TYRE_SHOULDER,
                16,
                'x',
            );
            p.paint("#B4B8BC", 0.3, 1.0).tube(
                'x',
                side * (hw + 0.012),
                side * (hw + 0.02),
                r,
                wz,
                r * 0.6,
                r * 0.5,
                14,
                true,
            );
            p.paint("#52565C", 0.35, 0.8).tube(
                'x',
                side * (hw + 0.02),
                side * (hw + 0.023),
                r,
                wz,
                r * 0.22,
                r * 0.16,
                10,
                true,
            );
        }
    }
    // Bumpers, lights, grille, plates, mirrors.
    let zf = low.iter().map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max);
    let zb = low.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min);
    // Bumpers and lights by the wheels' height, not the sills'. A new car's in its paint, an old one's weathered grey.
    let yl = body.wheel_r - 0.02;
    // (Lights at a height of their own stand on the nose and the tail where they are at that height.)
    let ly = body.lights.unwrap_or(yl + 0.24);
    let (lf, lb) = match body.lights {
        None => (zf - 0.02, zb + 0.1),
        Some(_) => (
            face_z(&low, ly, 1).max(face_z(&low, ly + 0.18, 1)) + 0.02,
            face_z(&low, ly, -1).min(face_z(&low, ly + 0.18, -1)) + 0.06,
        ),
    };
    if age == 2 {
        p.paint(paint_in.0, paint_in.1, 0.0);
    } else {
        p.paint(
            if age == 0 { "#45474A" } else { "#2A2C2E" },
            if age == 0 { 0.85 } else { 0.6 },
            0.0,
        );
    }
    paint_bumper(
        p,
        hw - 0.04,
        yl - 0.02,
        yl + 0.16,
        zf - 0.12,
        zf + 0.04,
        true,
    );
    paint_bumper(
        p,
        hw - 0.04,
        yl - 0.02,
        yl + 0.16,
        zb - 0.04,
        zb + 0.12,
        false,
    );
    let bright = body.chrome || age == 2;
    if bright {
        p.paint(CHROME, 0.18, 1.0);
    } else {
        p.paint("#2A2C2E", 0.6, 0.0);
    }
    p.r#box(-0.42, ly + 0.02, lf - 0.06, 0.42, ly + 0.12, lf + 0.02, "");
    p.paint("#F5F3EA", 0.1, 0.0);
    for s in [-1.0, 1.0] {
        p.r#box(
            s * (hw - 0.34),
            ly,
            lf - 0.08,
            s * (hw - 0.08),
            ly + 0.12,
            lf,
            "",
        );
    }
    p.paint("#A3161E", 0.2, 0.0);
    for s in [-1.0, 1.0] {
        p.r#box(
            s * (hw - 0.36),
            ly + 0.04,
            lb - 0.08,
            s * (hw - 0.06),
            ly + 0.18,
            lb,
            "",
        );
    }
    p.paint("#E9E6D8", 0.4, 0.0);
    p.r#box(-0.26, yl + 0.02, zf + 0.04, 0.26, yl + 0.13, zf + 0.06, "");
    p.r#box(-0.26, yl + 0.2, zb - 0.02, 0.26, yl + 0.31, zb, "");
    for s in [-1.0f64, 1.0] {
        paint_mirror(p, s, hw, yb, bf, paint_in);
    }
    // A chrome line under the side windows (bright trim, a new car).
    if bright && !apart {
        p.paint(CHROME, 0.18, 1.0);
        for s in [-1.0f64, 1.0] {
            p.r#box(
                (s * hw).min(s * (hw + 0.008)),
                yb - 0.035,
                br + 0.05,
                (s * hw).max(s * (hw + 0.008)),
                yb - 0.005,
                bf - 0.05,
                if s > 0.0 { "nx" } else { "px" },
            );
        }
    }
    extras(p, body, zb, zf, yr, hr);
}

/// A bevelled 6-sided bumper bar with chamfered outer corners that wraps the nose (`front`) or tail.
fn paint_bumper(p: &mut Painter, half_w: f64, y0: f64, y1: f64, z0: f64, z1: f64, front: bool) {
    let x_out = half_w.max(0.2);
    let x_in = (x_out - 0.08).max(0.1);
    let (z_back, z_cham, z_tip) = if front {
        (z0, z1 - 0.045, z1)
    } else {
        (z1, z0 + 0.045, z0)
    };
    let ring: [[f64; 2]; 6] = [
        [-x_out, z_back],
        [-x_out, z_cham],
        [-x_in, z_tip],
        [x_in, z_tip],
        [x_out, z_cham],
        [x_out, z_back],
    ];
    let mid = [0.0, (z_back + z_tip) * 0.5];
    loft_ring(p, &ring, y0, y1, mid);
}

/// A prism over `ring` (x, z; any winding) from `y0` to `y1` with its edges eased like a box's: corners turning more than
/// `PROFILE_TURN` are cut in two, and the caps sit `ease` in with a 45 degree strip down to the sides. `centre` is inside
/// the ring, to face the sides away from it.
fn loft_ring(p: &mut Painter, ring: &[[f64; 2]], y0: f64, y1: f64, centre: [f64; 2]) {
    let e = p.geo.ease;
    let n = ring.len();
    let mut cut: Vec<[f64; 2]> = Vec::new();
    for i in 0..n {
        let (prev, at, next) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let dir = |a: [f64; 2], b: [f64; 2]| {
            let l = or1(((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt());
            [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
        };
        let (a, b) = (dir(prev, at), dir(at, next));
        if a[0] * b[0] + a[1] * b[1] > PROFILE_TURN {
            cut.push(at);
        } else {
            cut.push([at[0] - a[0] * e, at[1] - a[1] * e]);
            cut.push([at[0] + b[0] * e, at[1] + b[1] * e]);
        }
    }
    let m = cut.len();
    let area: f64 = (0..m)
        .map(|i| cut[i][0] * cut[(i + 1) % m][1] - cut[(i + 1) % m][0] * cut[i][1])
        .sum();
    let inner = inset_profile(&cut, e * area.signum());
    let at = |r: &[[f64; 2]], y: f64| -> Vec<V3> { r.iter().map(|&[x, z]| [x, y, z]).collect() };
    p.poly(&at(&inner, y1), [0.0, 1.0, 0.0]);
    let bot: Vec<V3> = at(&inner, y0).into_iter().rev().collect();
    p.poly(&bot, [0.0, -1.0, 0.0]);
    // (Each pair of rings joined edge by edge: bottom chamfer, side, top chamfer; `up` tilts the chamfers.)
    let rings = [
        (&inner, y0, -1.0),
        (&cut, y0 + e, 0.0),
        (&cut, y1 - e, 0.0),
        (&inner, y1, 1.0),
    ];
    for w in rings.windows(2) {
        let ((ra, ya, ua), (rb, yb, ub)) = (w[0], w[1]);
        let up = ua + ub;
        for i in 0..m {
            let j = (i + 1) % m;
            let q = [
                [ra[i][0], ya, ra[i][1]],
                [ra[j][0], ya, ra[j][1]],
                [rb[j][0], yb, rb[j][1]],
                [rb[i][0], yb, rb[i][1]],
            ];
            let mx = (cut[i][0] + cut[j][0]) * 0.5 - centre[0];
            let mz = (cut[i][1] + cut[j][1]) * 0.5 - centre[1];
            let l = or1((mx * mx + mz * mz).sqrt());
            p.poly(&q, facing_out(&q, [mx / l, up, mz / l]));
        }
    }
}

/// A swept aerodynamic side-view mirror mounted on a thin dark stalk at the front door shoulder.
fn paint_mirror(p: &mut Painter, side: f64, hw: f64, yb: f64, bf: f64, paint_in: (&str, f64)) {
    let x_in = side * (hw + 0.022);
    let x_out = side * (hw + 0.13);
    p.paint("#26282A", 0.55, 0.0).r#box(
        (side * hw).min(x_in),
        yb + 0.055,
        bf - 0.28,
        (side * hw).max(x_in),
        yb + 0.095,
        bf - 0.22,
        "",
    );
    p.paint(paint_in.0, paint_in.1, 0.0);
    let (y0, y1) = (yb + 0.04, yb + 0.135);
    let ring: [[f64; 2]; 4] = [
        [x_in, bf - 0.30],
        [x_out, bf - 0.34],
        [x_out, bf - 0.23],
        [x_in, bf - 0.19],
    ];
    loft_ring(p, &ring, y0, y1, [(x_in + x_out) * 0.5, bf - 0.265]);
}

/// How far out its side profile `low` reaches at height `y`, at its nose (`end` 1: the most z) or its tail (-1: the least).
fn face_z(low: &[[f64; 2]], y: f64, end: i32) -> f64 {
    let mut out = if end > 0 {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    for i in 0..low.len() {
        let ([z0, y0], [z1, y1]) = (low[i], low[(i + 1) % low.len()]);
        if y < y0.min(y1) || y > y0.max(y1) || y0 == y1 {
            continue;
        }
        let z = z0 + ((z1 - z0) * (y - y0)) / (y1 - y0);
        out = if end > 0 { out.max(z) } else { out.min(z) };
    }
    if out.is_finite() {
        out
    } else if end > 0 {
        low.iter().map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max)
    } else {
        low.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min)
    }
}

/// What some bodies have besides the rest (`CarBody`): a pickup's load bed, an off-roader's spare wheel and roof rack, a
/// van's back doors' seam.
fn extras(p: &mut Painter, body: &CarBody, zb: f64, zf: f64, yr: f64, hr: f64) {
    let hw = body.wid / 2.0;
    if let Some(strip) = body.strip {
        // Between the arches and beyond them, a hand's breadth high.
        let (y0, y1) = (strip, strip + 0.09);
        let (a, r) = (body.wheel_base / 2.0, body.wheel_r + 0.1);
        let runs = [[zb + 0.18, -a - r], [-a + r, a - r], [a + r, zf - 0.18]];
        p.paint("#232527", 0.85, 0.0);
        for s in [-1.0f64, 1.0] {
            for [z0, z1] in runs {
                if z1 - z0 > 0.1 {
                    p.r#box(
                        (s * hw).min(s * (hw + 0.012)),
                        y0,
                        z0,
                        (s * hw).max(s * (hw + 0.012)),
                        y1,
                        z1,
                        if s > 0.0 { "nx" } else { "px" },
                    );
                }
            }
        }
    }
    if let Some([z0, z1]) = body.bed {
        // The bed's floor and its inner sides, dark, sunk into the body's top; the tailgate's top edge painted.
        let top = body
            .low
            .iter()
            .filter(|q| q[0] <= z1 + 0.05)
            .map(|q| q[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let (x0, x1) = (-hw + 0.09, hw - 0.09);
        p.paint("#2B2D2F", 0.9, 0.0);
        p.poly(
            &[
                [x0, top + 0.004, z0],
                [x1, top + 0.004, z0],
                [x1, top + 0.004, z1],
                [x0, top + 0.004, z1],
            ],
            [0.0, 1.0, 0.0],
        );
        p.paint("#1E2022", 0.95, 0.0);
        p.poly(
            &[
                [x0 + 0.03, top + 0.006, z0 + 0.06],
                [x1 - 0.03, top + 0.006, z0 + 0.06],
                [x1 - 0.03, top + 0.006, z1 - 0.03],
                [x0 + 0.03, top + 0.006, z1 - 0.03],
            ],
            [0.0, 1.0, 0.0],
        );
        // (A ribbed floor, seen from above as lines along it.)
        p.paint("#34373A", 0.8, 0.0);
        let mut x = x0 + 0.2;
        while x < x1 - 0.12 {
            p.poly(
                &[
                    [x, top + 0.008, z0 + 0.1],
                    [x + 0.05, top + 0.008, z0 + 0.1],
                    [x + 0.05, top + 0.008, z1 - 0.06],
                    [x, top + 0.008, z1 - 0.06],
                ],
                [0.0, 1.0, 0.0],
            );
            x += 0.22;
        }
        // The seam between the cab and the bed down each side, and the tailgate's across the back.
        p.paint("#1E2022", 0.8, 0.0);
        let sill = body.low[0][1] + 0.12;
        for s in [-1.0f64, 1.0] {
            p.r#box(
                (s * hw).min(s * (hw + 0.006)),
                sill,
                z1 + 0.02,
                (s * hw).max(s * (hw + 0.006)),
                top - 0.02,
                z1 + 0.05,
                if s > 0.0 { "nx" } else { "px" },
            );
        }
        let tail = face_z(body.low, top - 0.15, -1);
        p.r#box(
            -hw + 0.1,
            top - 0.1,
            tail - 0.006,
            hw - 0.1,
            top - 0.08,
            tail + 0.01,
            "pz",
        );
    }
    if body.spare {
        // On the back door, at the belt's height: a tyre and its cover.
        let y = body.cabin[4] - 0.08;
        let r = body.wheel_r * 0.92;
        p.paint("#1A1A1C", 0.85, 0.0);
        tyre(
            p,
            zb + 0.02,
            zb - 0.2,
            0.0,
            y,
            r,
            TYRE_SHOULDER,
            TYRE_SHOULDER,
            14,
            'z',
        );
        p.paint("#2A2C2E", 0.6, 0.0);
        tyre(
            p,
            zb - 0.2,
            zb - 0.215,
            0.0,
            y,
            r * 0.62,
            0.006,
            0.006,
            12,
            'z',
        );
    }
    if body.rack {
        // Two rails along the roof on feet, and three bars across.
        let (rr, rf) = (body.cabin[2], body.cabin[3]);
        p.paint("#1E2022", 0.7, 0.0);
        for s in [-1.0, 1.0] {
            let x = s * (hr - 0.06);
            p.r#box(
                x - 0.025,
                yr + 0.06,
                rr + 0.12,
                x + 0.025,
                yr + 0.1,
                rf - 0.12,
                "ny",
            );
            for z in [rr + 0.18, rf - 0.18] {
                p.r#box(x - 0.02, yr, z - 0.03, x + 0.02, yr + 0.06, z + 0.03, "ny");
            }
        }
        for k in 0..3 {
            let z = rr + 0.3 + ((rf - rr - 0.6) * k as f64) / 2.0;
            p.r#box(
                -(hr - 0.06),
                yr + 0.07,
                z - 0.025,
                hr - 0.06,
                yr + 0.1,
                z + 0.025,
                "ny",
            );
        }
    }
    if body.blind_rear {
        // The back doors' seam down the middle, and their handles.
        let [br, _, rr, _, yb, _] = body.cabin;
        p.paint("#1E2022", 0.8, 0.0);
        p.r#box(
            -0.006,
            body.low[0][1] + 0.2,
            br.min(rr) - 0.008,
            0.006,
            body.cabin[5] - 0.08,
            br.min(rr) - 0.002,
            "pz",
        );
        p.paint("#2A2C2E", 0.5, 0.0);
        for s in [-1.0, 1.0] {
            p.r#box(
                s * 0.05 - 0.03,
                yb - 0.02,
                br.min(rr) - 0.02,
                s * 0.05 + 0.03,
                yb + 0.02,
                br.min(rr),
                "pz",
            );
        }
    }
}

// ---- the work taxi ----------------------------------------------------------------------

/// The work taxi (sim-core `taxi.rs`, a car row whose `kind` is a taxi): a saloon (`CARS`) in the taxi's yellow.
pub const TAXI_BODY: usize = 0;
pub const TAXI_PAINT: &str = "#F2B81C";
/// Its chequered band along its sides: its squares' size (m), two rows of them, their top this far under the belt line.
const CHECK: f64 = 0.07;
const CHECK_DROP: f64 = 0.07;
/// Its roof sign: width, height, depth (m), and its colours.
const SIGN_W: f64 = 0.62;
const SIGN_H: f64 = 0.17;
const SIGN_D: f64 = 0.15;
const SIGN_FACE: &str = "#FFF4C8";
const INK: &str = "#16181A";

/// The work taxi in `p`'s frame, as `paint_car` paints a household's (`apart`, `wheels` as there): a saloon in the
/// taxi's yellow with a black-and-white chequered band along each side (on the doors where they're apart:
/// `paint_taxi_door`) and a lit-looking TAXI sign across its roof, lettered front and back, so it's a taxi at a glance
/// from any side.
pub fn paint_taxi(p: &mut Painter, apart: bool, wheels: bool) {
    let was = p.geo.ease;
    p.geo.easing(EASE);
    taxi_of(p, apart, wheels);
    p.geo.easing(was);
}

fn taxi_of(p: &mut Painter, apart: bool, wheels: bool) {
    let body = &CARS[TAXI_BODY];
    paint_car(p, body, TAXI_PAINT, apart, wheels, 1);
    let hw = body.wid / 2.0;
    let [_, bf, rr, rf, yb, yr] = body.cabin;
    let zb = body.low.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min);
    // The band from the rear quarter to the front wing, past the doors (their own when apart).
    let (from, to) = (zb + 0.3, bf + 0.25);
    for side in [-1.0, 1.0] {
        let x = side * (hw + 0.004);
        let face = move |z: f64, y: f64| -> V3 { [x, y, z] };
        if !apart {
            checks(p, from, to, yb, &face, [side, 0.0, 0.0]);
            continue;
        }
        // (Apart, the doors' spans are theirs: the band behind and in front of them.)
        let spans: Vec<[f64; 2]> = (0..4)
            .filter(|&d| car_door(body, d).side == side)
            .map(|d| door_span(body, d))
            .collect();
        let lo = spans.iter().map(|s| s[0]).fold(f64::INFINITY, f64::min);
        let hi = spans.iter().map(|s| s[1]).fold(f64::NEG_INFINITY, f64::max);
        checks(p, from, lo, yb, &face, [side, 0.0, 0.0]);
        checks(p, hi, to, yb, &face, [side, 0.0, 0.0]);
    }
    // The roof sign: a light box on a dark foot across the roof, TAXI on its front and back.
    let zc = (rr + rf) / 2.0;
    let (w, h, d) = (SIGN_W, SIGN_H, SIGN_D);
    p.paint(INK, 0.6, 0.0).r#box(
        -w / 2.0 + 0.04,
        yr,
        zc - d / 2.0 + 0.02,
        w / 2.0 - 0.04,
        yr + 0.03,
        zc + d / 2.0 - 0.02,
        "ny",
    );
    p.paint(SIGN_FACE, 0.3, 0.0).r#box(
        -w / 2.0,
        yr + 0.03,
        zc - d / 2.0,
        w / 2.0,
        yr + 0.03 + h,
        zc + d / 2.0,
        "ny",
    );
    for end in [-1.0, 1.0] {
        let z = zc + end * (d / 2.0 + 0.003);
        // (Read from in front of the car, its +x is on the left, as the world is drawn mirrored in z; from behind, on the
        // right: the word runs from -x at the front, +x at the back.)
        lettering(
            p,
            &move |u: f64, v: f64| -> V3 { [-end * u, yr + 0.03 + v, z] },
            [0.0, 0.0, end],
            h,
        );
    }
}

/// Door `d` of the taxi (`paint_door` with its paint), its part of the chequered band on it.
pub fn paint_taxi_door(p: &mut Painter, d: usize) {
    let body = &CARS[TAXI_BODY];
    paint_door(p, body, TAXI_PAINT, d, 1);
    let Door { side, hinge, .. } = car_door(body, d);
    let [rear, front] = door_span(body, d);
    // (In the door's frame, as `paint_door`'s: x out from the car's side, z back from the hinge.)
    let x = side * (0.008 + 0.004);
    checks(
        p,
        rear,
        front,
        body.cabin[4],
        &move |z: f64, y: f64| -> V3 { [x, y, z - hinge] },
        [side, 0.0, 0.0],
    );
}

/// Where door `d`'s panel runs (z, rear to front) at the band's height.
fn door_span(body: &CarBody, d: usize) -> [f64; 2] {
    let Door {
        hinge,
        rear_belt,
        rear_low,
        sill,
        ..
    } = car_door(body, d);
    let yb = body.cabin[4];
    let t = 1f64.min(0f64.max((yb - CHECK_DROP - CHECK - sill) / (yb - sill)));
    [rear_low + (rear_belt - rear_low) * t, hinge]
}

/// The chequered band from `z0` to `z1`: two rows of squares on a white strip under the belt line `yb`, its squares on
/// the car's own grid (a door's line up with the body's), placed by `at(z, y)` facing `n`.
fn checks(p: &mut Painter, z0: f64, z1: f64, yb: f64, at: &dyn Fn(f64, f64) -> V3, n: V3) {
    if z1 - z0 < 0.01 {
        return;
    }
    let top = yb - CHECK_DROP;
    let bottom = top - 2.0 * CHECK;
    let lift = |q: V3, k: f64| -> V3 { [q[0] + n[0] * k, q[1] + n[1] * k, q[2] + n[2] * k] };
    p.paint("#F4F2EC", 0.3, 0.0).poly(
        &[at(z0, bottom), at(z1, bottom), at(z1, top), at(z0, top)],
        n,
    );
    p.paint(INK, 0.4, 0.0);
    let mut k = (z0 / CHECK).floor();
    while k * CHECK < z1 {
        let a = z0.max(k * CHECK);
        let b = z1.min((k + 1.0) * CHECK);
        if b - a >= 0.005 {
            // (Black on alternate squares, each row the other way: `k` may be negative.)
            let row = ((k % 2.0) + 2.0) % 2.0;
            let y0 = if row == 0.0 { bottom } else { bottom + CHECK };
            p.poly(
                &[
                    lift(at(a, y0), 0.002),
                    lift(at(b, y0), 0.002),
                    lift(at(b, y0 + CHECK), 0.002),
                    lift(at(a, y0 + CHECK), 0.002),
                ],
                n,
            );
        }
        k += 1.0;
    }
}

/// TAXI in block letters on a sign `h` high, placed by `at(u, v)` (u across from its middle, v up from its foot) facing `n`.
fn lettering(p: &mut Painter, at: &dyn Fn(f64, f64) -> V3, n: V3, h: f64) {
    p.paint(INK, 0.4, 0.0);
    let mut quad = |a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]| {
        p.poly(
            &[
                at(a[0], a[1]),
                at(b[0], b[1]),
                at(c[0], c[1]),
                at(d[0], d[1]),
            ],
            n,
        );
    };
    let (lw, gap, s) = (0.085, 0.032, 0.021);
    let (v0, v1) = (h * 0.2, h * 0.8);
    let vm = (v0 + v1) / 2.0;
    let total = 4.0 * lw + 3.0 * gap;
    for (i, ch) in ['T', 'A', 'X', 'I'].into_iter().enumerate() {
        let u0 = -total / 2.0 + i as f64 * (lw + gap);
        let (u1, uc) = (u0 + lw, u0 + lw / 2.0);
        match ch {
            'T' => {
                quad([u0, v1 - s], [u1, v1 - s], [u1, v1], [u0, v1]);
                quad(
                    [uc - s / 2.0, v0],
                    [uc + s / 2.0, v0],
                    [uc + s / 2.0, v1 - s],
                    [uc - s / 2.0, v1 - s],
                );
            }
            'A' => {
                quad(
                    [u0, v0],
                    [u0 + s, v0],
                    [uc + s / 2.0, v1],
                    [uc - s / 2.0, v1],
                );
                quad(
                    [u1 - s, v0],
                    [u1, v0],
                    [uc + s / 2.0, v1],
                    [uc - s / 2.0, v1],
                );
                quad(
                    [u0 + lw * 0.27, vm - s * 0.7],
                    [u1 - lw * 0.27, vm - s * 0.7],
                    [u1 - lw * 0.32, vm + s * 0.3],
                    [u0 + lw * 0.32, vm + s * 0.3],
                );
            }
            'X' => {
                quad([u0, v0], [u0 + s, v0], [u1, v1], [u1 - s, v1]);
                quad([u1 - s, v0], [u1, v0], [u0 + s, v1], [u0, v1]);
            }
            _ => quad(
                [uc - s / 2.0, v0],
                [uc + s / 2.0, v0],
                [uc + s / 2.0, v1],
                [uc - s / 2.0, v1],
            ),
        }
    }
}

// ---- the snapshot's car rows -------------------------------------------------------------

/// Where car row `row` starts in a snapshot laid out as `layout` (None: the layout has no cars).
pub fn car_row_at(layout: &SnapshotLayout, row: usize) -> Option<usize> {
    match (layout.car_base, layout.car_stride, &layout.car) {
        (Some(base), Some(stride), Some(_)) => Some((base + row as f64 * stride) as usize),
        _ => None,
    }
}

/// Whether car row `row` of `snap` is a work taxi's (`car.kind`, sim-core `snapshot::car::KIND`): none is in a layout
/// without kinds (every car a household's), nor past the rows there are.
pub fn car_row_is_taxi(snap: &[f32], layout: &SnapshotLayout, row: i64) -> bool {
    let (Some(f), Some(count)) = (&layout.car, layout.header.car_count) else {
        return false;
    };
    let (Some(kind), Some(kinds)) = (f.kind, &f.kinds) else {
        return false;
    };
    if row < 0 {
        return false;
    }
    let Some(o) = car_row_at(layout, row as usize) else {
        return false;
    };
    if row >= i64::from(snap[count as usize] as i32) {
        return false;
    }
    f64::from(snap[o + kind as usize]) == kinds.taxi
}

/// Door `d` of `body` (`car_door`) in `p`'s frame with its hinge at the origin (the door's front edge on the car's side,
/// on the ground at `y`), shut: the panel, its window in a painted frame, the inside facing in. Turned about its hinge
/// (outwards: rear edge away from the car), it opens.
pub fn paint_door(p: &mut Painter, body: &CarBody, paint: &str, d: usize, age: CarAge) {
    let Door {
        side,
        hinge,
        rear_belt,
        rear_low,
        sill,
        u0,
        u1,
    } = car_door(body, d);
    let yb = body.cabin[4];
    let (colour, gloss) = aged(paint, age);
    let hw = body.wid / 2.0;
    let out = 0.008;
    // (Relative to the hinge: x outwards from the car's side, z back from the hinge.)
    let xf = |x: f64| side * (x - hw + out);
    let zf = |z: f64| z - hinge;
    let n: V3 = [side, 0.0, 0.0];
    let panel: [V3; 4] = [
        [xf(hw), sill, zf(hinge)],
        [xf(hw), yb, zf(hinge)],
        [xf(hw), yb, zf(rear_belt)],
        [xf(hw), sill, zf(rear_low)],
    ];
    p.paint(&colour, gloss, 0.0).poly(&panel, n);
    p.paint(INSIDE, 0.9, 0.0).poly(
        &panel.map(|[x, y, z]| [x - side * 0.035, y, z]),
        [-side, 0.0, 0.0],
    );
    // The window: the side window's part between `u0` and `u1`, sloping in to the roof (glazed as far back as the body's
    // `sideGlass`), as the body's greenhouse has it (`Greenhouse`: from behind the front pillar's cut to under the roof's
    // eased edge).
    let gh = Greenhouse::of(body);
    let at = |u: f64, v: f64| -> V3 {
        let [x, y, z] = gh.side(1.0, u, v);
        [xf(x), y, zf(z)]
    };
    let frame = [at(u0, 0.0), at(u1, 0.0), at(u1, 1.0), at(u0, 1.0)];
    let fn_ = facing_out(&frame, [side, 0.3, 0.0]);
    let face = |p: &mut Painter, q: &[V3; 4], normal: V3, lift: f64| {
        p.poly(
            &q.map(|[x, y, z]| {
                [
                    x + normal[0] * lift,
                    y + normal[1] * lift,
                    z + normal[2] * lift,
                ]
            }),
            normal,
        );
    };
    p.paint(&colour, gloss, 0.0);
    face(p, &frame, fn_, 0.0);
    let glass = |u: f64, v: f64| at(u0 + (u1 - u0) * u, v);
    let end = 0.92f64.min((body.side_glass.unwrap_or(1.0) - u0) / (u1 - u0));
    if end <= 0.2 {
        return;
    }
    p.paint("#1C252D", 0.06, 0.0);
    let pane = [
        glass(0.08, 0.1),
        glass(end, 0.1),
        glass(end, 0.86),
        glass(0.08, 0.86),
    ];
    face(p, &pane, fn_, 0.006);
    face(p, &pane, [-fn_[0], -fn_[1], -fn_[2]], 0.03);
}

/// Wheel `w` of a body (0 front right, 1 front left, 2 back right, 3 back left: front ones steer): its side (+1: +x),
/// and where its hub is (x, z; y is its radius).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelAt {
    pub side: f64,
    pub x: f64,
    pub z: f64,
    pub front: bool,
}

pub fn wheel_at(body: &CarBody, w: usize) -> WheelAt {
    let side = if w.is_multiple_of(2) { 1.0 } else { -1.0 };
    let front = w < 2;
    WheelAt {
        side,
        x: side * (body.wid / 2.0 + 0.012),
        z: if front {
            body.wheel_base / 2.0
        } else {
            -body.wheel_base / 2.0
        },
        front,
    }
}

/// Where a car is: its middle and which way it faces (0: towards +z).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarPose {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// Where (x, z) is in `body` standing at `pose` (its box seen from above): along it (+: towards its front) and across it
/// (+: towards +x at yaw 0); None when it is not in it.
fn place_in(body: &CarBody, pose: &CarPose, x: f64, z: f64) -> Option<(f64, f64)> {
    let (dx, dz) = (x - pose.x, z - pose.z);
    // (Further off along x or z than its corners can be, however it's turned: no turn worked out. Asked for every car
    // shown by every resident sat down.)
    let r = (body.len + body.wid) / 2.0;
    if dx.abs() > r || dz.abs() > r {
        return None;
    }
    let (s, c) = (pmath::sin(pose.yaw), pmath::cos(pose.yaw));
    let along = dx * s + dz * c;
    let across = dx * c - dz * s;
    (along.abs() < body.len / 2.0 && across.abs() < body.wid / 2.0).then_some((along, across))
}

/// Whether (x, z) is in `body` standing at `pose` (its box seen from above): someone sat in it.
pub fn in_car(body: &CarBody, pose: &CarPose, x: f64, z: f64) -> bool {
    place_in(body, pose, x, z).is_some()
}

/// Someone at (x, z) facing `yaw` with `body` at `from`: where they are with it at `to` instead, carried along rigidly,
/// turned with it; None when they aren't in it. Those riding in a car that drives: sat where the snapshot has them in
/// it, drawn where the car is drawn.
pub fn carried_along(
    body: &CarBody,
    from: &CarPose,
    to: &CarPose,
    x: f64,
    z: f64,
    yaw: f64,
) -> Option<CarPose> {
    let (along, across) = place_in(body, from, x, z)?;
    let (s1, c1) = (pmath::sin(to.yaw), pmath::cos(to.yaw));
    Some(CarPose {
        x: to.x + across * c1 + along * s1,
        z: to.z - across * s1 + along * c1,
        yaw: wrap_angle(to.yaw + wrap_angle(yaw - from.yaw)),
    })
}

/// How far a tyre's shoulders are rounded off, across it and in from its tread (m): a tyre's, not a drum's edge.
const TYRE_SHOULDER: f64 = 0.03;
/// A car's wheels are about this round (m): `paint_wheel`'s, made a metre round, is scaled to its car's across y and z only.
const WHEEL_R: f64 = 0.32;

/// A tyre along `axis` from `a0` (in under the car) to `a1` (its face), its hub at (`cu`, `cv`), `r` round, its shoulders
/// at both ends rounded off `across` along it and `inward` in from its tread: tread, shoulder and face each turn under
/// the 60° an edge shows hard at.
#[allow(clippy::too_many_arguments)]
fn tyre(
    p: &mut Painter,
    a0: f64,
    a1: f64,
    cu: f64,
    cv: f64,
    r: f64,
    across: f64,
    inward: f64,
    seg: usize,
    axis: char,
) {
    let d = (a1 - a0).signum() * if a1 == a0 { 0.0 } else { 1.0 };
    p.tube(axis, a0, a0 + d * across, cu, cv, r - inward, r, seg, false);
    p.tube(
        axis,
        a0 + d * across,
        a1 - d * across,
        cu,
        cv,
        r,
        r,
        seg,
        false,
    );
    p.tube(axis, a1 - d * across, a1, cu, cv, r, r - inward, seg, false);
    // (Its ends round as the tube's own rings are: the tube's two other axes, in x, y, z order.)
    for (a, n) in [(a0, -d), (a1, d)] {
        let ring: Vec<V3> = (0..seg)
            .map(|i| {
                let t = (std::f64::consts::PI * 2.0 * i as f64) / seg as f64;
                let (u, v) = (
                    cu + pmath::cos(t) * (r - inward),
                    cv + pmath::sin(t) * (r - inward),
                );
                if axis == 'x' { [a, u, v] } else { [u, v, a] }
            })
            .collect();
        p.poly(
            &ring,
            if axis == 'x' {
                [n, 0.0, 0.0]
            } else {
                [0.0, 0.0, n]
            },
        );
    }
}

/// A wheel of radius 1 (scaled to a car's `wheel_r` across y and z: `wheel_at`) in `p`'s frame, turning about x through
/// its hub at the origin: the tyre in from the hub's face (x 0, facing +x, out from the car), a hubcap with five holes,
/// so it can be seen to turn. The left wheels are turned round.
pub fn paint_wheel(p: &mut Painter) {
    p.paint("#1A1A1C", 0.85, 0.0);
    tyre(
        p,
        -0.232,
        0.0,
        0.0,
        0.0,
        1.0,
        TYRE_SHOULDER,
        TYRE_SHOULDER / WHEEL_R,
        12,
        'x',
    );
    p.paint("#B4B8BC", 0.3, 1.0)
        .tube('x', 0.0, 0.008, 0.0, 0.0, 0.6, 0.5, 10, true);
    p.paint("#2A2C2F", 0.6, 0.0);
    for k in 0..5 {
        let a = (k as f64 / 5.0) * std::f64::consts::PI * 2.0;
        let (y, z) = (pmath::cos(a) * 0.3, pmath::sin(a) * 0.3);
        p.r#box(0.008, y - 0.07, z - 0.07, 0.011, y + 0.07, z + 0.07, "nx");
    }
}

/// `q`'s normal (its first three corners), turned to face `towards`.
fn facing_out(q: &[V3], towards: V3) -> V3 {
    facing(q[0], q[1], q[2], towards)
}

/// Clearance from a driveway's inner end to the car parked on it (m; sim-core `cars::PARK_GAP`).
const PARK_GAP: f64 = 0.45;

/// A driveway's inner end (its middle, `x`, `z`), which way it runs from there to the street (`front`: +1 towards +z)
/// and the middle of that street (`street`, z): where a car parks (sim-core `cars::Drive`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveEnd {
    pub x: f64,
    pub z: f64,
    pub front: f64,
    pub street: f64,
}

/// The inner end of the driveway `drive` on `plot`, by the street the plot faces (one of its z edges lies on a street's
/// edge); None when it faces none.
pub fn drive_end(plot: &Rect, drive: &Rect, streets: &[Rect]) -> Option<DriveEnd> {
    for st in streets {
        if st.w < st.d || plot.x + plot.w <= st.x || plot.x >= st.x + st.w {
            continue;
        }
        if (plot.z + plot.d - st.z).abs() < 0.05 {
            return Some(DriveEnd {
                x: drive.x + drive.w / 2.0,
                z: drive.z,
                front: 1.0,
                street: st.z + st.d / 2.0,
            });
        }
        if (plot.z - (st.z + st.d)).abs() < 0.05 {
            return Some(DriveEnd {
                x: drive.x + drive.w / 2.0,
                z: drive.z + drive.d,
                front: -1.0,
                street: st.z + st.d / 2.0,
            });
        }
    }
    None
}

/// Where a house's car parks: its middle, which way it faces (0: towards +z), the middle of the street its driveway
/// leads to, its body and paint (indices into `CARS`, `CAR_PAINT`) and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedCar {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub street: f64,
    pub body: usize,
    pub paint: usize,
    pub len: f64,
    pub wid: f64,
}

/// The car of the house on `plot`, on its driveway (at its inner end `spot`, `drive_end`: beside the house, not in the
/// front yard Sims cross), facing the house or the street; None when the house has none (about one in five). From the
/// plot's place, so the town, the menus and the game agree: one of the family cars (`FAMILY_CARS`), which the sim changes
/// for the one its household's best earner's job calls for (sim-core `cars/looks.rs`; a town's own game draws the sim's).
pub fn park_car(plot: &Rect, spot: &DriveEnd, always: bool) -> Option<ParkedCar> {
    if !always && hash(plot.x, plot.z, 20.0) >= 0.8 {
        return None;
    }
    let DriveEnd { front, street, .. } = *spot;
    let body = (hash(plot.x, plot.z, 21.0) * FAMILY_CARS as f64).floor() as usize % FAMILY_CARS;
    let CarBody { len, wid, .. } = CARS[body];
    let yaw = (if hash(plot.x, plot.z, 22.0) < 0.65 {
        if front > 0.0 {
            std::f64::consts::PI
        } else {
            0.0
        }
    } else if front > 0.0 {
        0.0
    } else {
        std::f64::consts::PI
    }) + (hash(plot.x, plot.z, 23.0) - 0.5) * 0.06;
    Some(ParkedCar {
        x: spot.x,
        z: spot.z + front * (PARK_GAP + len / 2.0),
        yaw,
        street,
        body,
        paint: (hash(plot.x, plot.z, 24.0) * CAR_PAINT.len() as f64).floor() as usize
            % CAR_PAINT.len(),
        len,
        wid,
    })
}

/// The car of the house on `plot` with the driveway `drive` (both on the town; the plot's street on its side `facing`, as
/// `WorldMeta.facing`: 0 north, 1 west, 2 south, 3 east), on the town: `park_car` with the plot laid out as the street
/// lays it out (turned a quarter when its street is east or west of it), so the town's cars
/// (the sim's `cars`) stand where the street drew them, look as it drew them and go on the same houses
/// (about four in five). `always`: a car even on a house the street would leave without one.
pub fn house_car(plot: &Rect, facing: i32, drive: &Rect, always: bool) -> Option<ParkedCar> {
    let turned = facing % 2 == 1;
    let laid = |r: &Rect| {
        if turned {
            Rect {
                x: r.z,
                z: -(r.x + r.w),
                w: r.d,
                d: r.w,
            }
        } else {
            *r
        }
    };
    let front = if facing == 2 || facing == 1 {
        1.0
    } else {
        -1.0
    };
    let d = laid(drive);
    let car = park_car(
        &laid(plot),
        &DriveEnd {
            x: d.x + d.w / 2.0,
            z: if front > 0.0 { d.z } else { d.z + d.d },
            front,
            street: 0.0,
        },
        always,
    )?;
    if !turned {
        return Some(car);
    }
    Some(ParkedCar {
        x: -car.z,
        z: car.x,
        yaw: car.yaw - std::f64::consts::PI / 2.0,
        ..car
    })
}

// ---- garages ---------------------------------------------------------------------------

/// Half a wall's thickness.
const WALL_HALF: f64 = 0.07;
/// How far a garage keeps from the things on the lot (m): a tile, to use them from and walk round them by.
const GARAGE_CLEAR: f64 = 1.0;

/// A garage: its wall centre lines (sim-core `cars::Garage`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Garage {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// A house's wall box (`{ x0, z0, x1, z1 }`).
pub type HouseBox = Garage;

/// The garage of the house (`h`: its wall box) on `plot` at the inner end of its driveway `d` (the street on its `front`
/// side), when it has one (about seven in ten) and it fits clear of `blocked` (things on the lot, by `GARAGE_CLEAR`): wall
/// centre lines. The town as it's made decides it (the sim's `garages`), and so the menus and the game agree.
pub fn garage_for(
    plot: &Rect,
    h: &HouseBox,
    d: &Rect,
    front: f64,
    blocked: &[Rect],
) -> Option<Garage> {
    if hash(plot.x, plot.z, 50.0) > 0.7 {
        return None;
    }
    garage_at(plot, h, d, front, blocked)
}

/// The garage `garage_for` gives a house that has one, on any house (the player builds it: Build mode's Garage tool, at
/// the end of their driveway): None when it doesn't fit there.
pub fn garage_at(
    plot: &Rect,
    h: &HouseBox,
    d: &Rect,
    front: f64,
    blocked: &[Rect],
) -> Option<Garage> {
    // As wide as the drive and a little more, at least a single garage's `GARAGE_WIDTH`, moved (off the drive's middle if
    // it must) to stand clear of the house and the plot's edge.
    let to_right = d.x >= h.x1;
    let (lo, hi) = if to_right {
        (h.x1 + 0.35, plot.x + plot.w - 0.45)
    } else {
        (plot.x + 0.45, h.x0 - 0.35)
    };
    let w = (d.w + 0.3).max(GARAGE_WIDTH);
    if hi - lo < w {
        return None;
    }
    let x0 = (d.x + d.w / 2.0 - w / 2.0).max(lo).min(hi - w);
    let x1 = x0 + w;
    let inner = if front > 0.0 { d.z } else { d.z + d.d };
    let (z0, z1) = if front > 0.0 {
        (inner - GARAGE_DEPTH, inner)
    } else {
        (inner, inner + GARAGE_DEPTH)
    };
    if z0 < plot.z + 0.8 || z1 > plot.z + plot.d - 0.8 {
        return None;
    }
    let r = Rect {
        x: x0 - WALL_HALF,
        z: z0 - WALL_HALF,
        w: x1 - x0 + 2.0 * WALL_HALF,
        d: z1 - z0 + 2.0 * WALL_HALF,
    };
    let m = GARAGE_CLEAR;
    if blocked.iter().any(|b| {
        r.x - m < b.x + b.w && r.x + r.w + m > b.x && r.z - m < b.z + b.d && r.z + r.d + m > b.z
    }) {
        return None;
    }
    Some(Garage { x0, z0, x1, z1 })
}

#[cfg(test)]
mod tests;
