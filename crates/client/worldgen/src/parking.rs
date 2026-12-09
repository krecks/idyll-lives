//! A town's public parking: a port of web/src/game/parking.ts (G-02).
//!
//! Marked bays in rows (car parks) off a straight stretch of street, nose in (sim-core `cars::parking_bay`), kept
//! clear of every driveway (`clear_of_drives`). The TS's `WeakMap` caches (driveways by cell, the roads' index) are
//! values the caller keeps here: `Drives` and `ParkAs::index`.

use std::collections::HashMap;
use std::f64::consts::PI;

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{CarPark, ParkingBay, RoadKind, RoadPlan};

use crate::centre::{EDGE, Ground};
use crate::footprints::{add, r2, rect_from, tiles_of};
use crate::roads::{Pt, RoadIndex, left_of, lengths, nearest, point_at, straight_around};
use crate::town_types::{Frontage, Rect, bounds_of};

// ---- The simulation's parking rules (sim-core `cars/parking.rs`, held to it by the `parking_rules` tests) ----

/// How near a driveway's mouth a bay's middle may not be (m).
pub const MOUTH_CLEAR: f64 = 7.0;
/// How near a driveway (the line from its inner end to its mouth) a bay's middle may not be (m).
pub const DRIVE_CLEAR: f64 = 2.5;
/// A bay: 3 m along the road by 6 m deep, side by side 3 m apart in a car park's row (m).
pub const BAY_WIDE: f64 = 3.0;
pub const BAY_DEEP: f64 = 6.0;
/// The lines painted round a bay, across and along it (m, about its middle).
pub const BAY_LINES: [f64; 2] = [2.8, 5.6];

// ---- Laying car parks out ----

/// How far a car park's stretch of road may turn (radians over its length and a bay either side).
pub const PARK_BEND: f64 = 0.3;
/// How far a single bay's stretch may turn where an area has no straighter one for its share.
pub const LOOSE_BEND: f64 = 0.6;
/// How far off the grid's axes (radians) a row of more than two bays may run.
const ROW_SLANT: f64 = 0.35;
/// How near its square a main town's car park goes (m), and one by a big place past its lot's half-size at most.
const SQUARE_REACH: f64 = 120.0;
const PLACE_REACH: f64 = 40.0;

fn r4(v: f64) -> f64 {
    js::round(v * 1e4) / 1e4
}

/// A car park laid out: the car park, its bays, and its asphalt with `MOUTH_CLEAR` m more along the road either end.
#[derive(Clone, Debug, PartialEq)]
pub struct CarParkLaid {
    pub park: CarPark,
    pub bays: Vec<ParkingBay>,
    pub clear: Vec<Pt>,
}

/// What else a car park is (`Pick<CarPark, 'serves' | 'square'>`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Also {
    pub serves: Option<f64>,
    pub square: Option<bool>,
}

/// A car park of `n` bays (area `area`) on side `side` of road `road`, its row's middle at `s`: each bay facing away
/// from the road at its own nearest point; its asphalt from the verge back the bays' depth; its P sign past its far end.
pub fn car_park_at(
    roads: &[RoadPlan],
    road: usize,
    s: f64,
    side: f64,
    n: usize,
    area: f64,
    also: Also,
) -> CarParkLaid {
    let rd = &roads[road];
    let ls = lengths(&rd.points);
    let q = point_at(&rd.points, s, &ls);
    let (p, t) = (q.p, q.t);
    let l = left_of(t);
    let out: Pt = [l[0] * side, l[1] * side];
    let reach = rd.width / 2.0 + 0.5;
    let nf = n as f64;
    let bays = (0..n)
        .map(|k| {
            let mid = add(
                add(p, t, BAY_WIDE * (k as f64 - (nf - 1.0) / 2.0)),
                out,
                reach + BAY_DEEP / 2.0,
            );
            let q = point_at(
                &rd.points,
                nearest(&rd.points, mid[0], mid[1], Some(&ls)).s,
                &ls,
            )
            .p;
            ParkingBay {
                x: r2(mid[0]),
                z: r2(mid[1]),
                yaw: r4(pmath::atan2(mid[0] - q[0], mid[1] - q[1])),
                area,
                park: None,
            }
        })
        .collect();
    let front = add(p, out, reach);
    let poly = rect_from(front, t, out, BAY_WIDE * nf, BAY_DEEP)
        .into_iter()
        .map(|[x, z]| [r2(x), r2(z)])
        .collect();
    let sign = add(add(p, t, (BAY_WIDE * nf) / 2.0 + 1.0), out, reach + 0.4);
    let park = CarPark {
        area,
        poly,
        sign: [r2(sign[0]), r2(sign[1]), r4(pmath::atan2(-out[0], -out[1]))],
        serves: also.serves,
        square: also.square,
    };
    CarParkLaid {
        park,
        bays,
        clear: rect_from(front, t, out, BAY_WIDE * nf + 2.0 * MOUTH_CLEAR, BAY_DEEP),
    }
}

/// What a car park is checked against and laid as (`car_park_fits`): the driveways its bays keep clear of, how far its
/// stretch may bend (`PARK_BEND` by default), its area, what else it is, and the roads' index if the caller has one.
#[derive(Clone, Copy)]
pub struct ParkAs<'a> {
    pub drives: Option<&'a Drives>,
    pub bend: f64,
    pub area: f64,
    pub also: Also,
    pub index: Option<&'a RoadIndex<'a>>,
}

impl Default for ParkAs<'_> {
    fn default() -> Self {
        ParkAs {
            drives: None,
            bend: PARK_BEND,
            area: 0.0,
            also: Also::default(),
            index: None,
        }
    }
}

/// Whether a car park of `n` bays fits at frontage `f`: its stretch straight, its ends off corners (`off_corners`), its
/// asphalt and `MOUTH_CLEAR` m either end on land nothing takes inside the world's edge, every bay clear of every
/// driveway and nearer its own street than any other road.
pub fn car_park_fits(
    roads: &[RoadPlan],
    ground: &Ground,
    f: &Frontage,
    n: usize,
    off_corners: &dyn Fn(&Frontage) -> bool,
    as_: &ParkAs,
) -> Option<CarParkLaid> {
    let road = &roads[f.road as usize];
    let ls = lengths(&road.points);
    let l = ls[ls.len() - 1];
    let half = (BAY_WIDE * n as f64) / 2.0;
    if f.s - half < 4.0 || f.s + half > l - 4.0 {
        return None;
    }
    if !straight_around(&road.points, f.s, half + BAY_WIDE, as_.bend, &ls) {
        return None;
    }
    // (A row of three or more only along a street running near enough along x or z.)
    if n > 2 {
        let t = point_at(&road.points, f.s, &ls).t;
        let a = pmath::atan2(t[1].abs(), t[0].abs());
        if f64::min(a, PI / 2.0 - a) > ROW_SLANT {
            return None;
        }
    }
    for s in [f.s - half, f.s + half] {
        let at = Frontage {
            s,
            p: point_at(&road.points, s, &ls).p,
            ..f.clone()
        };
        if !off_corners(&at) {
            return None;
        }
    }
    let laid = car_park_at(
        roads,
        f.road as usize,
        f.s,
        f.side as f64,
        n,
        as_.area,
        as_.also,
    );
    // (Every tile it touches but its own road's, which reach a little past its verge.)
    let roads0 = ground.road_tiles();
    let q0 = point_at(&road.points, f.s, &ls);
    let l0 = left_of(q0.t);
    let out0 = [l0[0] * f.side as f64, l0[1] * f.side as f64];
    let own = |x: f64, z: f64| {
        roads0[z as usize * ground.w + x as usize] == 1
            && (x + 0.5 - q0.p[0]) * out0[0] + (z + 0.5 - q0.p[1]) * out0[1]
                < road.width / 2.0 + 1.5
    };
    let (gw, gd) = (ground.w as f64, ground.d as f64);
    let bad = tiles_of(&laid.clear, 0.0, &mut |x, z| {
        x < EDGE
            || z < EDGE
            || x >= gw - EDGE
            || z >= gd - EDGE
            || (!own(x, z) && ground.taken_at(x + 0.5, z + 0.5))
    });
    if bad {
        return None;
    }
    // (No bay by a driveway, and every bay nearer its own street than any other road.)
    if as_.drives.is_some_and(|d| !clear_of(&laid.bays, d)) {
        return None;
    }
    let made;
    let index = match as_.index {
        Some(i) => i,
        None => {
            made = RoadIndex::new(roads);
            &made
        }
    };
    for b in &laid.bays {
        if nearest_road(
            roads,
            index,
            b.x,
            b.z,
            nearest(&road.points, b.x, b.z, Some(&ls)).dist + 1.0,
        ) != f.road as i64
        {
            return None;
        }
    }
    Some(laid)
}

/// A car park of `few` to `most` bays (the most that fit) along the first of `frontage` it fits, its land taken on `ground`.
pub fn park_along(
    roads: &[RoadPlan],
    ground: &mut Ground,
    frontage: &[Frontage],
    [few, most]: [usize; 2],
    off_corners: &dyn Fn(&Frontage) -> bool,
    as_: &ParkAs,
) -> Option<CarParkLaid> {
    for n in (few..=most).rev() {
        for f in frontage {
            if let Some(laid) = car_park_fits(roads, ground, f, n, off_corners, as_) {
                take_car_park(ground, &laid);
                return Some(laid);
            }
        }
    }
    None
}

/// Of `frontage`, that on the streets near a main town's square (its middle `sq`; no country road).
pub fn by_square(roads: &[RoadPlan], frontage: &[Frontage], sq: Pt) -> Vec<Frontage> {
    frontage
        .iter()
        .filter(|f| {
            pmath::hypot(f.p[0] - sq[0], f.p[1] - sq[1]) < SQUARE_REACH
                && roads[f.road as usize].kind != Some(RoadKind::Country)
        })
        .cloned()
        .collect()
}

/// Of `frontage` (along a big place's road), that on the place's side of it near its lot `r`.
pub fn beside_place(frontage: &[Frontage], side: i8, r: &Rect) -> Vec<Frontage> {
    frontage
        .iter()
        .filter(|g| g.side == side && g.far < f64::max(r.w, r.d) / 2.0 + PLACE_REACH)
        .cloned()
        .collect()
}

/// Pairs of bays by the verge (a single one for the last) along the first of `frontage` each fits, of area `area`,
/// till they make `spaces` bays; each car park's land taken on `ground` as it goes down.
#[allow(clippy::too_many_arguments)]
pub fn verge_parking(
    roads: &[RoadPlan],
    ground: &mut Ground,
    frontage: &[Frontage],
    spaces: usize,
    area: f64,
    off_corners: &dyn Fn(&Frontage) -> bool,
    drives: Option<&Drives>,
    bend: f64,
    index: Option<&RoadIndex>,
) -> Vec<CarParkLaid> {
    let mut out: Vec<CarParkLaid> = Vec::new();
    let as_ = ParkAs {
        drives,
        bend,
        area,
        also: Also::default(),
        index,
    };
    let mut n = spaces;
    while n > 0 {
        let want = usize::min(2, n);
        let Some(laid) = frontage
            .iter()
            .find_map(|f| car_park_fits(roads, ground, f, want, off_corners, &as_))
        else {
            break;
        };
        take_car_park(ground, &laid);
        out.push(laid);
        n = spaces.saturating_sub(out.iter().map(|p| p.bays.len()).sum());
    }
    out
}

/// Takes a car park's land on `ground`: every tile its asphalt and `MOUTH_CLEAR` m either end touch.
pub fn take_car_park(ground: &mut Ground, laid: &CarParkLaid) {
    let mut tiles = Vec::new();
    tiles_of(&laid.clear, 0.0, &mut |x, z| {
        tiles.push((x, z));
        false
    });
    for (x, z) in tiles {
        ground.take_tile(x, z);
    }
}

/// The box (town tiles) a car park's asphalt covers.
pub fn car_park_rect(p: &CarPark) -> Rect {
    bounds_of(&p.poly)
}

/// The box (town tiles) a bay covers: its `BAY_WIDE` × `BAY_DEEP` turned to its yaw.
pub fn bay_rect(x: f64, z: f64, yaw: f64) -> Rect {
    let (ax, az) = (pmath::sin(yaw).abs(), pmath::cos(yaw).abs());
    let hw = (BAY_WIDE * az + BAY_DEEP * ax) / 2.0;
    let hd = (BAY_WIDE * ax + BAY_DEEP * az) / 2.0;
    let (x0, z0) = ((x - hw).floor(), (z - hd).floor());
    Rect {
        x: x0,
        z: z0,
        w: (x + hw).ceil() - x0,
        d: (z + hd).ceil() - z0,
        look: None,
    }
}

/// The driveways of the houses of `slots` (and the bays of its flats buildings) as `layoutTown` lays them, as lines
/// (`driveLines`, G-06): the generator keeps its public parking clear of them (`Drives::new`).
pub fn drive_lines(
    t: &crate::town_types::Templates,
    slots: &[crate::town_types::PlotSlot],
    roads: &[RoadPlan],
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Vec<DriveLine> {
    use crate::town::{house_drive, house_template, line_meets, on_lot, turn_onto};
    use crate::town_types::SlotKind;
    let index = RoadIndex::new(roads);
    let mut out = Vec::new();
    for s in slots {
        let turn = turn_onto(t, s);
        let mut line = |r: &Rect, meets: Option<(usize, f64)>| {
            if let Some((road, at)) = meets {
                out.push(DriveLine {
                    inner: turn.point([r.x + r.w / 2.0, r.d]),
                    mouth: point_at(&roads[road].points, at, &lengths(&roads[road].points)).p,
                });
            }
        };
        // (A flats building's bays are its flats' driveways.)
        if s.kind == SlotKind::Flats {
            for b in crate::flats::flats_template(t, &s.template, &[])
                .map(|f| f.bays)
                .unwrap_or_default()
            {
                line(
                    &b.rect,
                    line_meets(roads, &index, &turn, &b.rect).map(|m| (m.road, m.s)),
                );
            }
        }
        let h = if s.kind == SlotKind::House {
            house_template(t, &s.template, None)
        } else {
            None
        };
        if let Some(side) = h
            .and_then(|h| house_drive(t, s, &on_lot(t, &h, s, footprint), roads, &index, footprint))
        {
            line(&side.r, side.meets.map(|m| (m.road, m.s)));
        }
    }
    out
}

/// A driveway as the simulation measures a bay against it: its inner end and its mouth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveLine {
    pub inner: Pt,
    pub mouth: Pt,
}

/// How far a point is from a segment.
fn off_segment([x, z]: Pt, [ax, az]: Pt, [bx, bz]: Pt) -> f64 {
    let (dx, dz) = (bx - ax, bz - az);
    let l2 = dx * dx + dz * dz;
    let k = if l2 != 0.0 {
        (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    pmath::hypot(x - ax - dx * k, z - az - dz * k)
}

/// Grid cells (m) the driveways are filed under.
const DRIVE_CELL: f64 = 16.0;

/// A list of driveways, each filed under every `DRIVE_CELL` cell its line comes within `MOUTH_CLEAR` m of, about (the TS's `driveCells`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drives {
    pub lines: Vec<DriveLine>,
    cells: HashMap<i64, Vec<usize>>,
}

fn cell_key(cx: f64, cz: f64) -> i64 {
    cx as i64 * 65536 + cz as i64
}

impl Drives {
    pub fn new(lines: Vec<DriveLine>) -> Self {
        let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
        for (i, d) in lines.iter().enumerate() {
            let (x0, x1) = (
                f64::min(d.inner[0], d.mouth[0]) - MOUTH_CLEAR,
                f64::max(d.inner[0], d.mouth[0]) + MOUTH_CLEAR,
            );
            let (z0, z1) = (
                f64::min(d.inner[1], d.mouth[1]) - MOUTH_CLEAR,
                f64::max(d.inner[1], d.mouth[1]) + MOUTH_CLEAR,
            );
            let mut cz = (z0 / DRIVE_CELL).floor();
            while cz <= (z1 / DRIVE_CELL).floor() {
                let mut cx = (x0 / DRIVE_CELL).floor();
                while cx <= (x1 / DRIVE_CELL).floor() {
                    cells.entry(cell_key(cx, cz)).or_default().push(i);
                    cx += 1.0;
                }
                cz += 1.0;
            }
        }
        Drives { lines, cells }
    }

    fn near(&self, x: f64, z: f64) -> impl Iterator<Item = &DriveLine> {
        let key = cell_key((x / DRIVE_CELL).floor(), (z / DRIVE_CELL).floor());
        self.cells
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&i| &self.lines[i])
    }
}

/// Whether every bay's middle is `MOUTH_CLEAR` m from every driveway's mouth and `DRIVE_CLEAR` m from its line.
pub fn clear_of(bays: &[ParkingBay], drives: &Drives) -> bool {
    bays.iter().all(|b| {
        drives.near(b.x, b.z).all(|d| {
            pmath::hypot(b.x - d.mouth[0], b.z - d.mouth[1]) >= MOUTH_CLEAR
                && off_segment([b.x, b.z], d.inner, d.mouth) >= DRIVE_CLEAR
        })
    })
}

/// The road (not a trail) whose middle line is nearest a point, by index (-1: none within `reach` m).
fn nearest_road(roads: &[RoadPlan], index: &RoadIndex, x: f64, z: f64, reach: f64) -> i64 {
    let (mut best, mut best_d) = (-1i64, f64::INFINITY);
    for i in index.roads_near(x, z, reach) {
        if roads[i].kind == Some(RoadKind::Trail) {
            continue;
        }
        let d = nearest(&roads[i].points, x, z, None).dist;
        if d < best_d {
            (best, best_d) = (i as i64, d);
        }
    }
    best
}

/// The car parks of `parks` with every bay by a driveway of `drives` taken out (a car park left with no bay goes): the
/// bays, numbered by their car parks, and the car parks.
pub fn clear_of_drives(parks: &[CarParkLaid], drives: &Drives) -> (Vec<ParkingBay>, Vec<CarPark>) {
    let mut bays: Vec<ParkingBay> = Vec::new();
    let mut car_parks: Vec<CarPark> = Vec::new();
    for p in parks {
        let kept: Vec<&ParkingBay> = p
            .bays
            .iter()
            .filter(|b| clear_of(std::slice::from_ref(*b), drives))
            .collect();
        if kept.is_empty() {
            continue;
        }
        let at = car_parks.len() as f64;
        bays.extend(kept.into_iter().map(|b| ParkingBay {
            park: Some(at),
            ..b.clone()
        }));
        car_parks.push(p.park.clone());
    }
    (bays, car_parks)
}

#[cfg(test)]
mod tests {
    use super::*;

    // parkingRules.test.ts.
    #[test]
    fn are_the_simulations() {
        use sim_core::cars as sim;
        assert_eq!(MOUTH_CLEAR as f32, sim::MOUTH_CLEAR);
        assert_eq!(DRIVE_CLEAR as f32, sim::DRIVE_CLEAR);
        assert_eq!(BAY_WIDE as f32, sim::BAY_WIDE);
        assert_eq!(BAY_DEEP as f32, sim::BAY_DEEP);
        assert_eq!(BAY_LINES.map(|v| v as f32), sim::BAY_LINES);
    }

    #[test]
    fn a_bays_lines_are_inside_it() {
        const { assert!(BAY_LINES[0] < BAY_WIDE) };
        const { assert!(BAY_LINES[1] < BAY_DEEP) };
    }
}

#[cfg(test)]
mod golden {
    use super::*;
    use crate::centre::tests::{from, goldens as centres, mask_hash};
    use crate::world::tests::same;
    use serde::Serialize;
    use serde_json::Value;

    #[derive(Serialize)]
    struct Laid<'a> {
        park: &'a CarPark,
        bays: &'a [ParkingBay],
        clear: &'a [Pt],
    }
    fn laid(l: &CarParkLaid) -> Laid<'_> {
        Laid {
            park: &l.park,
            bays: &l.bays,
            clear: &l.clear,
        }
    }

    /// No TS test covers laying car parks out: `car_park_at`, `car_park_fits`, `park_along`, `verge_parking`,
    /// `clear_of_drives`, `by_square`, `beside_place`, `bay_rect`, `car_park_rect` on the centre goldens' three towns,
    /// against `goldens/parking.json` (`goldens/g02.ts`; the frontage is `town.ts` `frontageOf`'s).
    #[test]
    fn car_parks_match_the_goldens() {
        let g: Value = serde_json::from_str(include_str!("../goldens/parking.json")).unwrap();
        for (c, p) in centres()
            .as_array()
            .unwrap()
            .iter()
            .zip(g.as_array().unwrap())
        {
            let (w, d) = (
                c["box"]["w"].as_u64().unwrap() as usize,
                c["box"]["d"].as_u64().unwrap() as usize,
            );
            let roads: Vec<RoadPlan> = from(&c["roads"]);
            let greens: Vec<Vec<Pt>> = from(&c["greens"]);
            let mut ground = Ground::new(w, d, &roads, &greens);
            let front: Vec<Frontage> = from(&p["front"]);
            let drives = Drives::new(
                p["drives"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| DriveLine {
                        inner: from(&v["inner"]),
                        mouth: from(&v["mouth"]),
                    })
                    .collect(),
            );
            let off = |f: &Frontage| f.s > 10.0;
            let index = RoadIndex::new(&roads);
            let as_ = ParkAs {
                drives: Some(&drives),
                index: Some(&index),
                ..Default::default()
            };
            for (i, a) in p["at"].as_array().unwrap().iter().enumerate() {
                let f: Frontage = from(&a["f"]);
                let at = car_park_at(
                    &roads,
                    f.road as usize,
                    f.s,
                    f.side as f64,
                    3,
                    1.0,
                    Also {
                        serves: Some(2.0),
                        square: None,
                    },
                );
                same(&format!("at {i}"), &laid(&at), &a["laid"]);
                for (k, n) in [1, 2, 4].into_iter().enumerate() {
                    let fits = car_park_fits(&roads, &ground, &f, n, &off, &as_);
                    same(
                        &format!("fits {i} {n}"),
                        &fits.as_ref().map(laid),
                        &a["fits"][k],
                    );
                }
            }
            let along = park_along(
                &roads,
                &mut ground,
                &front,
                [2, 6],
                &off,
                &ParkAs {
                    also: Also {
                        serves: None,
                        square: Some(true),
                    },
                    ..as_
                },
            );
            same("along", &along.as_ref().map(laid), &p["along"]);
            let verge = verge_parking(
                &roads,
                &mut ground,
                &front[10..],
                7,
                1.0,
                &off,
                Some(&drives),
                LOOSE_BEND,
                None,
            );
            same(
                "verge",
                &verge.iter().map(laid).collect::<Vec<_>>(),
                &p["verge"],
            );
            let all: Vec<CarParkLaid> = along.into_iter().chain(verge).collect();
            let (bays, car_parks) = clear_of_drives(&all, &drives);
            same("cleared bays", &bays, &p["cleared"]["bays"]);
            same("cleared parks", &car_parks, &p["cleared"]["carParks"]);
            assert_eq!(mask_hash(&ground.mask()), p["mask"].as_f64().unwrap());
            assert_eq!(
                by_square(&roads, &front, from(&c["middle"])).len() as u64,
                p["square"].as_u64().unwrap()
            );
            let r = Rect {
                x: 0.0,
                z: 0.0,
                w: 30.0,
                d: 20.0,
                look: None,
            };
            assert_eq!(
                beside_place(&front, 1, &r).len() as u64,
                p["beside"].as_u64().unwrap()
            );
            let rects: Vec<Rect> = all
                .iter()
                .flat_map(|l| l.bays.iter().map(|b| bay_rect(b.x, b.z, b.yaw)))
                .collect();
            same("rects", &rects, &p["rects"]);
            same(
                "parkRects",
                &all.iter()
                    .map(|l| car_park_rect(&l.park))
                    .collect::<Vec<_>>(),
                &p["parkRects"],
            );
        }
    }
}
