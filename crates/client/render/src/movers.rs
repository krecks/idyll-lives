//! What moves in the town and is drawn near: the traffic lights, the cars and taxis (where each is drawn this frame),
//! as CPU rules the drawn frame acts on. No GPU here: the app's glue places the copies.
//!
//! - **`Signals`**: the heads where the newest snapshot has them, each showing its lamp. The rows are read into arrays
//!   made once (`SignalRows`) and compared; the copies are written again only when a head's lamp changes, the heads
//!   change or the view does, and a lamp changing writes the glows from the heads' matrices as the poles were last
//!   written, never looking the ground up again.
//! - **`CarPoses`**: each car where the snapshot has it, between the last two along the way it went, the
//!   households' first in the structure's order, then the taxis' rows as they come; whether it is drawn near (in
//!   town, in the chunks streamed in, within `FAR` of the camera's target), else the town view's to draw; none on
//!   the ground dug away over a basement in view (`hidden`).

use client_base::chunks::chunk_at;
use client_base::noise::smooth;
use client_base::snapshot_layout::SnapshotLayout;
use client_scene::cars::way::{WayPose, pose_on_way, way_of};
use client_scene::cars::{
    CAR_PAINT, CARS, CarAge, DOORS, TAXI_BODY, TAXI_PAINT, car_age, car_row_at, car_row_is_taxi,
};
use client_scene::math::{compose, quat_yaw_pitch_roll};
use client_scene::street::signals::SignalRows;
use std::collections::HashSet;

/// Heads further than this from the camera's target aren't drawn (m), as the cars.
pub const FAR: f64 = 650.0;
/// Heads further than this (m) draw the far version (the street's models' `FAR_MODELS`).
pub const FAR_MODELS: f64 = 100.0;
/// The view is worked out again once the camera's target has moved this far (m).
const REFRAME: f64 = 4.0;
/// How bright a lit lens glows by day and at night (the glow's strength).
pub const GLOW_DAY: f64 = 1.6;
pub const GLOW_NIGHT: f64 = 1.1;

/// A placement's matrix, column-major (game space).
pub type Mat = [f32; 16];

/// The signals' copies as last written: the poles near (the model) and far (its far version), the pedestrians'
/// housings, each lamp's lit lenses, the walk and don't-walk figures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignalDraws {
    pub near: Vec<Mat>,
    pub far: Vec<Mat>,
    pub housing: Vec<Mat>,
    pub glows: [Vec<Mat>; 3],
    pub walk: Vec<Mat>,
    pub dont_walk: Vec<Mat>,
}

/// The traffic lights' heads, their rule.
pub struct Signals {
    rows: SignalRows,
    /// The model's draws are made (`set_model`: whether it has a far version and the pedestrians' head).
    model: Option<(bool, bool)>,
    due: bool,
    chunks: Option<HashSet<i64>>,
    eye: [f64; 2],
    reframed: bool,
    crosswalks: Option<Vec<u8>>,
    ground: Option<Box<dyn Fn(f64, f64) -> f64>>,
    /// Each head's matrix as the poles were last written: a lamp changing writes the glows from them.
    heads: Vec<Mat>,
    /// The copies as last written, and whether the poles' changed then (else the lamps only).
    pub draws: SignalDraws,
    pub poles_written: bool,
    /// The poles changed where they cast into the sun's map.
    pub moved: bool,
    /// The glows' strength (`set_night`).
    pub glow: f64,
}

impl Default for Signals {
    fn default() -> Self {
        Signals::new()
    }
}

impl Signals {
    pub fn new() -> Signals {
        Signals {
            rows: SignalRows::default(),
            model: None,
            due: false,
            chunks: None,
            eye: [f64::NAN; 2],
            reframed: false,
            crosswalks: None,
            ground: None,
            heads: Vec::new(),
            draws: SignalDraws::default(),
            poles_written: false,
            moved: false,
            glow: GLOW_DAY,
        }
    }

    /// The heads where the newest snapshot `curr` has them, each showing its lamp. True when the copies were written
    /// again (`draws`).
    pub fn update(&mut self, curr: &[f32], layout: &SnapshotLayout, shadows: bool) -> bool {
        self.moved = false;
        let change = self.rows.read(curr, layout);
        if change.placed || change.lit {
            self.due = true;
        }
        if !self.due || self.model.is_none() {
            return false;
        }
        self.write(change.placed, shadows);
        true
    }

    /// How many heads the snapshot has (the model is wanted once there is one).
    pub fn count(&self) -> usize {
        self.rows.count
    }

    /// The model's draws are made: with a far version (`far`), with the pedestrians' head (`ped`). The heads are
    /// written at the next update.
    pub fn set_model(&mut self, far: bool, ped: bool) {
        self.model = Some((far, ped));
        self.reframed = true;
        self.due = true;
    }

    /// The world's junctions: which heads' poles get the pedestrians' head (`crosswalk_rows`; None: every one).
    pub fn set_crosswalks(&mut self, c: Option<Vec<u8>>) {
        if c == self.crosswalks {
            return;
        }
        self.crosswalks = c;
        self.reframed = true;
        if self.rows.count > 0 {
            self.due = true;
        }
    }

    /// The ground the poles stand on (game space, m), or 0 everywhere (None).
    pub fn set_ground(&mut self, ground: Option<Box<dyn Fn(f64, f64) -> f64>>) {
        self.ground = ground;
        self.reframed = true;
        self.due = true;
    }

    /// The chunks streamed in (None: the whole town) and the camera's target (x, z): heads outside them, or further
    /// than `FAR`, aren't drawn.
    pub fn set_view(&mut self, chunks: Option<&[f64]>, x: f64, z: f64) {
        // (The first view: no eye yet, NaN, moved.)
        let d = (x - self.eye[0]).hypot(z - self.eye[1]);
        let moved = d.is_nan() || d >= REFRAME;
        let chunks: Option<HashSet<i64>> = chunks.map(|c| c.iter().map(|&i| i as i64).collect());
        if chunks == self.chunks && !moved {
            return;
        }
        self.chunks = chunks;
        if moved {
            self.eye = [x, z];
        }
        self.reframed = true;
        if self.rows.count > 0 {
            self.due = true;
        }
    }

    /// The lit lenses brighter as the lamps come up (0 by day to 1 at night).
    pub fn set_night(&mut self, lamps: f64) {
        let g = ((lamps - 0.3) / 0.45).clamp(0.0, 1.0);
        self.glow = GLOW_DAY + (GLOW_NIGHT - GLOW_DAY) * g;
    }

    /// No heads (a new world: the next snapshot's are placed).
    pub fn clear(&mut self) {
        self.rows.clear();
        self.draws = SignalDraws::default();
        self.due = false;
    }

    fn write(&mut self, placed: bool, shadows: bool) {
        let Some((far, ped)) = self.model else {
            return;
        };
        self.due = false;
        let moved = placed || self.reframed;
        self.reframed = false;
        let rows = &self.rows;
        if moved {
            self.heads.resize(rows.count, [0.0; 16]);
        }
        let d = &mut self.draws;
        if moved {
            d.near.clear();
            d.far.clear();
            d.housing.clear();
        }
        for g in &mut d.glows {
            g.clear();
        }
        d.walk.clear();
        d.dont_walk.clear();
        let looked = !self.eye[0].is_nan();
        let mut m = [0.0f64; 16];
        for k in 0..rows.count {
            let (x, z) = (f64::from(rows.x[k]), f64::from(rows.z[k]));
            if self
                .chunks
                .as_ref()
                .is_some_and(|c| !c.contains(&(chunk_at(x, z) as i64)))
            {
                continue;
            }
            let dist = if looked {
                (x - self.eye[0]).hypot(z - self.eye[1])
            } else {
                0.0
            };
            if dist > FAR {
                continue;
            }
            // (Where it stands only when the poles are written: a lamp changing has it from then.)
            if moved {
                let y = self.ground.as_ref().map_or(0.0, |g| g(x, z));
                let q = quat_yaw_pitch_roll(f64::from(rows.yaw[k]), 0.0, 0.0);
                compose(1.0, 1.0, 1.0, &q, x, y, z, &mut m);
                self.heads[k] = m.map(|v| v as f32);
            }
            let head = self.heads[k];
            if far && dist > FAR_MODELS {
                if moved {
                    d.far.push(head);
                }
            } else {
                if moved {
                    d.near.push(head);
                }
                // (A pedestrians' head only where there's a crosswalk to cross.)
                let row = rows.row[k] as usize;
                if ped
                    && self
                        .crosswalks
                        .as_ref()
                        .is_none_or(|c| c.get(row) == Some(&1))
                {
                    if moved {
                        d.housing.push(head);
                    }
                    if rows.walk[k] != 0 {
                        d.walk.push(head);
                    } else {
                        d.dont_walk.push(head);
                    }
                }
            }
            if let Some(g) = d.glows.get_mut(rows.lamp[k] as usize) {
                g.push(head);
            }
        }
        self.poles_written = moved;
        if moved && shadows {
            self.moved = true;
        }
    }
}

// ---- the cars ---------------------------------------------------------------------------------------------------

/// A car as drawn this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct CarPose {
    /// Its row in the snapshot's cars.
    pub row: usize,
    pub taxi: bool,
    /// Its body (`CARS`), paint (`CAR_PAINT`; -1 a taxi's) and age.
    pub body: usize,
    pub paint: i64,
    pub age: CarAge,
    /// Where it is drawn now, and how: 0 not shown (out of town, or on the ground `CarPoses::hidden`), 1 parked,
    /// 2 moving.
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub shown: u8,
    /// Its doors' bits as the newest snapshot has them (open while someone gets in or out).
    pub doors: u32,
    /// Drawn near (`visible`); else, while shown, the town view's.
    pub near: bool,
}

impl CarPose {
    /// Its paint as the town view's movers have it (sRGB `#rrggbb`).
    pub fn paint_hex(&self) -> &'static str {
        if self.taxi {
            TAXI_PAINT
        } else {
            CAR_PAINT[self.paint.max(0) as usize % CAR_PAINT.len()]
        }
    }
}

/// A household's car as the world structure lists it: body, paint, age, where it first stands.
#[derive(Clone, Copy, Debug)]
pub struct CarInfo {
    pub body: f64,
    pub paint: f64,
    pub age: Option<f64>,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// Where each car is drawn this frame.
#[derive(Default)]
pub struct CarPoses {
    pub cars: Vec<CarPose>,
    key: String,
    scanned: usize,
    /// Those standing in here (x0, z0, x1, z1) aren't drawn, near or in the town view: the ground dug away over a
    /// basement in view, which they would hang over.
    pub hidden: Option<[f64; 4]>,
    chunks: Option<HashSet<i64>>,
    eye: Option<[f64; 2]>,
    /// The simulation's rows not drawn (their lot laid otherwise on New game's stage: `stand`).
    off: Vec<usize>,
    /// The newest snapshot's playback rate (s of the sim's real time a real second) and the layout's drive scale
    /// (s of drive time a step): the doors swing, the wheels turn and the bodies tilt by them.
    pub rate: f64,
    pub drive_scale: f64,
}

/// The row of a car that stands where the world lays it, not the simulation's (`CarPoses::stand`).
pub const STANDING: usize = usize::MAX;

impl CarPoses {
    /// Cars that stand where `still` has them, parked, on no row of the simulation's (New game's stage: a lot laid
    /// otherwise than its simulation has it), in place of those before; the simulation's rows `off` not drawn.
    pub fn stand(&mut self, still: &[CarInfo], off: Vec<usize>) {
        self.cars.retain(|c| c.row != STANDING);
        self.cars.extend(still.iter().map(|c| CarPose {
            row: STANDING,
            taxi: false,
            body: (c.body as usize) % CARS.len(),
            paint: (c.paint as i64).rem_euclid(CAR_PAINT.len() as i64),
            age: car_age(c.age),
            x: c.x,
            z: c.z,
            yaw: c.yaw,
            shown: 1,
            doors: 0,
            near: false,
        }));
        self.off = off;
    }

    /// The world's cars (built again only when they change): their rows the structure's order.
    pub fn build(&mut self, list: &[CarInfo]) -> bool {
        let key = format!(
            "{:?}",
            list.iter()
                .map(|c| [c.body, c.paint, c.age.unwrap_or(-1.0)])
                .collect::<Vec<_>>()
        );
        if key == self.key {
            return false;
        }
        self.key = key;
        self.cars = list
            .iter()
            .enumerate()
            .map(|(row, c)| CarPose {
                row,
                taxi: false,
                body: (c.body as usize) % CARS.len(),
                paint: (c.paint as i64).rem_euclid(CAR_PAINT.len() as i64),
                age: car_age(c.age),
                x: c.x,
                z: c.z,
                yaw: c.yaw,
                shown: 0,
                doors: 0,
                near: false,
            })
            .collect();
        self.scanned = list.len();
        true
    }

    /// The chunks streamed in (None: all) and the camera's target: those outside them, or further than `FAR`, aren't
    /// drawn near.
    pub fn set_view(&mut self, chunks: Option<&[f64]>, x: f64, z: f64) {
        self.chunks = chunks.map(|c| c.iter().map(|&i| i as i64).collect());
        self.eye = Some([x, z]);
    }

    /// `shown` for a car at (x, z): none standing on the ground `hidden`.
    fn shown_at(&self, x: f64, z: f64, shown: u8) -> u8 {
        let hid = (self.hidden).is_some_and(|r| crate::in_rect(r, x, z));
        if hid { 0 } else { shown }
    }

    /// Whether a car at (x, z), shown, is drawn near.
    fn visible(&self, x: f64, z: f64, shown: u8) -> bool {
        if shown == 0 {
            return false;
        }
        if self
            .chunks
            .as_ref()
            .is_some_and(|c| !c.contains(&(chunk_at(x, z) as i64)))
        {
            return false;
        }
        self.eye
            .is_none_or(|[ex, ez]| (x - ex).hypot(z - ez) <= FAR)
    }

    /// Each car where the snapshots have it this frame: `prev` and `curr` `steps` sim steps apart, the frame at
    /// `alpha` between them; `ahead`: how far past the newest a car driving may go (steps). True when a taxi's row
    /// came (a car more to draw).
    pub fn pose(
        &mut self,
        prev: &[f32],
        curr: &[f32],
        layout: &SnapshotLayout,
        alpha: f64,
        steps: f64,
        ahead: f64,
    ) -> bool {
        for i in 0..self.cars.len() {
            if self.cars[i].row == STANDING {
                let shown = self.shown_at(self.cars[i].x, self.cars[i].z, 1);
                let near = self.visible(self.cars[i].x, self.cars[i].z, shown);
                (self.cars[i].shown, self.cars[i].near) = (shown, near);
            }
        }
        self.rate = client_scene::object_motion::playback_rate(curr, &layout.header);
        self.drive_scale = layout.drive_scale;
        let (Some(f), Some(count_at)) = (&layout.car, layout.header.car_count) else {
            return false;
        };
        let read = |s: &[f32], i: usize| s.get(i).copied().map_or(0.0, f64::from);
        let count = read(curr, count_at as usize) as usize;
        let before = read(prev, count_at as usize) as usize;
        let r = (alpha - 1.0) * steps;
        let mut came = false;
        // A taxi's row come (after the households' and the taxis' before it): drawn as the taxi from now on.
        while self.scanned < count {
            let row = self.scanned;
            self.scanned += 1;
            if !car_row_is_taxi(curr, layout, row as i64) {
                continue;
            }
            let Some(o) = car_row_at(layout, row) else {
                continue;
            };
            came = true;
            self.cars.push(CarPose {
                row,
                taxi: true,
                body: TAXI_BODY,
                paint: -1,
                age: car_age(Some(1.0)),
                x: read(curr, o + f.x as usize),
                z: read(curr, o + f.z as usize),
                yaw: read(curr, o + f.yaw as usize),
                shown: 0,
                doors: 0,
                near: false,
            });
        }
        for i in 0..self.cars.len() {
            let (row, taxi) = (self.cars[i].row, self.cars[i].taxi);
            if row == STANDING {
                continue;
            }
            let Some(o) = car_row_at(layout, row) else {
                continue;
            };
            // (A row not what it was taken for, as a household's car whose structure is a step behind: not shown.)
            let mut shown = if row < count
                && car_row_is_taxi(curr, layout, row as i64) == taxi
                && !self.off.contains(&row)
            {
                read(curr, o + f.shown as usize) as u8
            } else {
                0
            };
            let mut at = WayPose {
                x: self.cars[i].x,
                z: self.cars[i].z,
                yaw: self.cars[i].yaw,
            };
            if shown != 0 {
                let was = if row < before {
                    read(prev, o + f.shown as usize) as u8
                } else {
                    0
                };
                let snap = WayPose {
                    x: read(curr, o + f.x as usize),
                    z: read(curr, o + f.z as usize),
                    yaw: read(curr, o + f.yaw as usize),
                };
                let way = way_of(curr, layout, o);
                if was == 0 {
                    // Come into sight since the snapshot before: from where it did (its way's start; not yet: not
                    // drawn), else there.
                    let tf = layout.trail.as_ref().map_or(0.0, |t| t.t);
                    let t0 = if way.n > 0 {
                        f64::from(way.snap[way.at + tf as usize])
                    } else {
                        0.0
                    };
                    if r < t0 {
                        shown = 0;
                    } else if way.n == 0 {
                        at = snap;
                    } else {
                        let tr = layout.trail.as_ref().expect("a way has its layout");
                        let p = |k: f64| f64::from(way.snap[way.at + k as usize]);
                        let from = WayPose {
                            x: p(tr.x),
                            z: p(tr.z),
                            yaw: p(tr.yaw),
                        };
                        at = pose_on_way(from, snap, &way, -t0, r, 0.0);
                    }
                } else {
                    let from = WayPose {
                        x: read(prev, o + f.x as usize),
                        z: read(prev, o + f.z as usize),
                        yaw: read(prev, o + f.yaw as usize),
                    };
                    let on = if shown == 2 && was == 2 { ahead } else { 0.0 };
                    at = pose_on_way(from, snap, &way, steps, r, on);
                }
            }
            let doors = f.doors.map_or(0, |d| read(curr, o + d as usize) as u32);
            let shown = self.shown_at(at.x, at.z, shown);
            let near = self.visible(at.x, at.z, shown);
            let c = &mut self.cars[i];
            (c.x, c.z, c.yaw, c.shown, c.doors, c.near) = (at.x, at.z, at.yaw, shown, doors, near);
        }
        came
    }
}

// ---- the cars drawn ---------------------------------------------------------------------------------------------

/// How far up a car's body sits over the ground under its middle (m).
const LIFT: f64 = 0.015;

/// What a car's copy was made for: its body, age, taxi and paint.
type CopyOf = (usize, CarAge, bool, i64);

/// A body, age and taxi's meshes on the side core: in one piece (doors shut), without its doors, each door (from its
/// hinge), all without wheels.
#[derive(Clone)]
struct CarMeshes {
    whole: Vec<(u32, crate::lot::Kind)>,
    bare: Vec<(u32, crate::lot::Kind)>,
    doors: [Vec<(u32, crate::lot::Kind)>; DOORS],
}

/// A car's copies on the side core and its moving parts.
struct CarCopy {
    made: CopyOf,
    /// Drawn (near), and drawn apart (a door open).
    shown: bool,
    apart: bool,
    whole: Vec<u32>,
    bare: Vec<u32>,
    doors: [Vec<u32>; DOORS],
    wheels: Vec<u32>,
    /// Its wheels' turn and steer, its body's tilt (`policy::cars`).
    state: crate::policy::cars::Car,
    /// How far open each door is (0..1) and how wide it opens (degrees, `door_swing`).
    open: [f64; DOORS],
    swing: [f64; DOORS],
}

/// The cars near on the lot's side core: each car its body (in one piece while its doors are shut,
/// apart with its doors on their hinges while one is open: `paint_door`), tilted as it speeds up and slows down, and
/// its four wheels (`paint_wheel`), turning as it goes, the front ones steering; meshes made once per body and age
/// (painted white and tinted by the copy to its paint: `TINT_PAINT`; the taxis' their own), where `CarPoses` has it
/// this frame. They cast the sun's movers.
///
/// shortcut: no ride for those in it and no contact shadows; add them when a close shot
/// needs it.
#[derive(Default)]
pub struct CarDraws {
    pub poses: CarPoses,
    /// The side core's region the cars are in (None: not on this side core yet).
    region: Option<u32>,
    /// Each body, age and taxi's meshes on the side core, and the wheel's.
    meshes: std::collections::HashMap<(usize, u8, bool), CarMeshes>,
    wheel: Option<Vec<(u32, crate::lot::Kind)>>,
    /// Each car's copies (by `poses.cars`' order) (the list changed under them: made again).
    copies: Vec<CarCopy>,
    /// The frame's time last drawn (ms).
    last_now: Option<f64>,
}

impl CarDraws {
    /// The side core is a new one (the lot before did not hand one on): everything goes up again.
    pub fn forget(&mut self) {
        self.region = None;
        self.meshes.clear();
        self.wheel = None;
        self.copies.clear();
    }

    /// The cars as `poses` has them this frame (`now`, ms) on `lot`'s side core, in the street's plain finish's
    /// material slot `plain`, standing on `ground` (game space), the world drawn `datum` lower. True when the picture
    /// changed.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        lot: &mut crate::lot::Lot,
        gpu: &crate::device::Gpu,
        plain: u16,
        ground: &dyn Fn(f64, f64) -> f64,
        datum: f64,
        now: f64,
    ) -> bool {
        use crate::gpu::instances::{InstanceRow, flags};
        use crate::policy::cars::{Car, Shape, Spot, Wheel, roll, settle};
        use client_scene::cars::{CarAt, door_swing, wheel_at};
        let region = *self
            .region
            .get_or_insert_with(|| lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]));
        // (Doors swing in the sim's real time, still while paused; the cars go on the traffic's clock.)
        let real = ((now - self.last_now.unwrap_or(now)) / 1000.0).clamp(0.0, 0.1);
        self.last_now = Some(now);
        let rate = self.poses.rate;
        let drive = rate * self.poses.drive_scale;
        let step = real * rate / client_scene::doors::DOOR_SWING;
        let mut changed = false;
        let made = |car: &CarPose| (car.body, car.age, car.taxi, car.paint);
        // (Copies whose car is gone or another taken off.)
        let keep = self
            .copies
            .iter()
            .zip(&self.poses.cars)
            .take_while(|(c, car)| c.made == made(car))
            .count();
        for c in self.copies.drain(keep..) {
            let ids: Vec<u32> = [&c.whole, &c.bare, &c.wheels]
                .into_iter()
                .chain(&c.doors)
                .flatten()
                .copied()
                .collect();
            lot.side_unplace(region, &ids);
            changed = true;
        }
        let at = |c: &CarPose| CarAt {
            x: c.x,
            z: c.z,
            yaw: c.yaw,
            len: CARS[c.body].len,
            wid: CARS[c.body].wid,
        };
        for i in 0..self.poses.cars.len() {
            let car = &self.poses.cars[i];
            let body = &CARS[car.body];
            if i >= self.copies.len() {
                let key = (car.body, car.age, car.taxi);
                let meshes = match self.meshes.get(&key) {
                    Some(m) => m.clone(),
                    None => {
                        let made = car_meshes(lot, gpu, key, plain);
                        self.meshes.insert(key, made.clone());
                        made
                    }
                };
                let wheel = self
                    .wheel
                    .get_or_insert_with(|| wheel_mesh(lot, gpu, plain))
                    .clone();
                let f = flags::HIDDEN
                    | flags::SHOWN
                    | flags::CASTS_SUN
                    | flags::MOVER
                    | flags::NO_LAMPS;
                let painted = if car.taxi { f } else { f | flags::TINT_WHITE };
                let paint = if car.taxi {
                    "#FFFFFF".to_string()
                } else {
                    client_scene::cars::car_paint_colour(car.paint_hex(), car.age)
                };
                let c = client_scene::model_parts_b::hex_color(&paint);
                let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
                let tint = q(c[0]) | (q(c[1]) << 8) | (q(c[2]) << 16) | (255 << 24);
                let mut place = |meshes: &[(u32, crate::lot::Kind)], n: usize, f: u32| {
                    let ids = lot.side_place(gpu, region, meshes, &vec![[0.0; 16]; n], f);
                    if f & flags::TINT_WHITE != 0 {
                        lot.side_tint(&ids, tint, 0);
                    }
                    ids
                };
                let whole = place(&meshes.whole, 1, painted);
                let bare = place(&meshes.bare, 1, painted);
                let doors = std::array::from_fn(|d| place(&meshes.doors[d], 1, painted));
                let wheels = place(&wheel, 4, f);
                let shape = Shape {
                    wheel_r: body.wheel_r,
                    wheel_base: body.wheel_base,
                    wheels: std::array::from_fn(|w| {
                        let w = wheel_at(body, w);
                        Wheel {
                            side: w.side,
                            x: w.x,
                            z: w.z,
                            front: w.front,
                        }
                    }),
                };
                self.copies.push(CarCopy {
                    made: made(car),
                    shown: false,
                    apart: false,
                    whole,
                    bare,
                    doors,
                    wheels,
                    state: Car::new(shape, car.x, car.z, car.yaw),
                    open: [0.0; DOORS],
                    swing: [0.0; DOORS],
                });
                changed = true;
            }
            let copy = &mut self.copies[i];
            // Its wheels turn and steer by the way it went, its body tilts by how its speed changed (paused, nothing
            // goes on settling); its doors swing open as their bits say.
            if car.shown != 0 {
                let c = &mut copy.state;
                c.at = Spot {
                    x: car.x,
                    z: car.z,
                    yaw: car.yaw,
                    shown: car.shown,
                };
                if c.at != c.last {
                    roll(c, real, drive);
                } else if rate > 0.0 {
                    settle(c, real, drive);
                }
                c.last = c.at;
                for d in 0..DOORS {
                    let target = f64::from(u8::from(car.doors & (1 << d) != 0));
                    if target > 0.0 && copy.open[d] == 0.0 {
                        // (How wide it opens, from the cars beside it as it starts to.)
                        let others: Vec<CarAt> = self
                            .poses
                            .cars
                            .iter()
                            .enumerate()
                            .filter(|&(k, o)| k != i && o.shown != 0)
                            .map(|(_, o)| at(o))
                            .collect();
                        copy.swing[d] = door_swing(body, d, &at(car), &others);
                    }
                    copy.open[d] = if target > copy.open[d] {
                        (copy.open[d] + step).min(1.0)
                    } else {
                        (copy.open[d] - step).max(0.0)
                    };
                }
            }
            let apart = copy.open.iter().any(|&o| o > 0.0);
            if car.near {
                let s = &copy.state;
                let mut body_m = [0.0f64; 16];
                compose(
                    1.0,
                    1.0,
                    1.0,
                    &quat_yaw_pitch_roll(car.yaw, -s.pitch, 0.0),
                    car.x,
                    ground(car.x, car.z) - datum + LIFT,
                    car.z,
                    &mut body_m,
                );
                let rows = |m: &[f64; 16]| InstanceRow::rows_of(&m.map(|v| v as f32));
                changed |=
                    lot.side_move(if apart { &copy.bare } else { &copy.whole }, rows(&body_m));
                if apart {
                    // The rear edge swings out about the hinge (`paint_door`'s frame).
                    for d in 0..DOORS {
                        let local = door_matrix(body, d, copy.swing[d], copy.open[d]);
                        let mut m = [0.0f64; 16];
                        client_scene::math::multiply(&local, &body_m, &mut m);
                        changed |= lot.side_move(&copy.doors[d], rows(&m));
                    }
                }
                let (sn, cs) = (car.yaw.sin(), car.yaw.cos());
                let r = body.wheel_r;
                for (w, wheel) in s.shape.wheels.iter().enumerate() {
                    // The left ones turned round (their hubs face out), turning the other way for it.
                    let yaw = car.yaw
                        + if wheel.front { s.steer } else { 0.0 }
                        + if wheel.side < 0.0 {
                            std::f64::consts::PI
                        } else {
                            0.0
                        };
                    let spin = if wheel.side < 0.0 { -s.spin } else { s.spin };
                    let (wx, wz) = (
                        car.x + wheel.x * cs + wheel.z * sn,
                        car.z - wheel.x * sn + wheel.z * cs,
                    );
                    let mut m = [0.0f64; 16];
                    compose(
                        1.0,
                        r,
                        r,
                        &quat_yaw_pitch_roll(yaw, spin, 0.0),
                        wx,
                        r + LIFT + ground(wx, wz) - datum,
                        wz,
                        &mut m,
                    );
                    // (No wheel when its mesh could not be added: the buffer full.)
                    if let Some(id) = copy.wheels.get(w) {
                        changed |= lot.side_move(std::slice::from_ref(id), rows(&m));
                    }
                }
            }
            if car.near != copy.shown || (car.near && apart != copy.apart) {
                copy.shown = car.near;
                copy.apart = apart;
                let (near, apart) = (car.near, apart);
                lot.side_hidden(&copy.whole, !(near && !apart));
                lot.side_hidden(&copy.bare, !(near && apart));
                for d in &copy.doors {
                    lot.side_hidden(d, !(near && apart));
                }
                lot.side_hidden(&copy.wheels, !near);
                changed = true;
            }
        }
        changed
    }
}

/// Door `d` of `body` in the car's frame (`paint_door`'s, from its hinge), `open` (0..1) of the way to `swing`
/// degrees: its rear edge swung out.
fn door_matrix(body: &client_scene::cars::CarBody, d: usize, swing: f64, open: f64) -> [f64; 16] {
    let door = client_scene::cars::car_door(body, d);
    let turn = -door.side * swing.to_radians() * smooth(open);
    let mut m = [0.0f64; 16];
    compose(
        1.0,
        1.0,
        1.0,
        &quat_yaw_pitch_roll(turn, 0.0, 0.0),
        door.side * body.wid / 2.0,
        0.0,
        door.hinge,
        &mut m,
    );
    m
}

/// A body (`CARS`), age and taxi's meshes on `lot`'s side core (`CarMeshes`).
fn car_meshes(
    lot: &mut crate::lot::Lot,
    gpu: &crate::device::Gpu,
    (body, age, taxi): (usize, u8, bool),
    plain: u16,
) -> CarMeshes {
    use client_scene::cars::{TINT_PAINT, paint_car, paint_door, paint_taxi, paint_taxi_door};
    let mut paint = |apart: bool| {
        mesh_of(lot, gpu, plain, &mut |p| {
            if taxi {
                paint_taxi(p, apart, false);
            } else {
                paint_car(p, &CARS[body], TINT_PAINT, apart, false, age);
            }
        })
    };
    let whole = paint(false);
    let bare = paint(true);
    let doors = std::array::from_fn(|d| {
        mesh_of(lot, gpu, plain, &mut |p| {
            if taxi {
                paint_taxi_door(p, d);
            } else {
                paint_door(p, &CARS[body], TINT_PAINT, d, age);
            }
        })
    });
    CarMeshes { whole, bare, doors }
}

/// The wheel's mesh (`paint_wheel`: radius 1, its axle along x).
fn wheel_mesh(
    lot: &mut crate::lot::Lot,
    gpu: &crate::device::Gpu,
    plain: u16,
) -> Vec<(u32, crate::lot::Kind)> {
    mesh_of(lot, gpu, plain, &mut client_scene::cars::paint_wheel)
}

/// What `paint` paints, one mesh on `lot`'s side core.
fn mesh_of(
    lot: &mut crate::lot::Lot,
    gpu: &crate::device::Gpu,
    plain: u16,
    paint: &mut dyn FnMut(&mut client_scene::street::painter::Painter),
) -> Vec<(u32, crate::lot::Kind)> {
    let mut p = client_scene::street::painter::Painter::new(client_scene::geometry::Geo::new());
    paint(&mut p);
    let v = crate::street::vertices(&p.geo, plain, true, 1.0);
    let mut i = p.geo.idx().to_vec();
    crate::lot::wound(&v, &mut i);
    lot.side(gpu)
        .meshes
        .add(gpu, None, &v, &i, false, true)
        .map(|mesh| vec![(mesh, crate::lot::Kind::Opaque)])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
