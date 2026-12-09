//! The bikes and e-scooters a new town gives its households: a port of web/src/game/townRides.ts (G-05). What each
//! household has (`rides_for`: about a bicycle a grown-up or teen, up to three, more often with no car; a kids' bike a
//! child; an e-scooter now and then) and where they stand on its lot (`place_rides`): outdoors by the house or the
//! garage, their backs to it, clear of the driveway and the car on it, the paths, the doors and what's used in the
//! garden, each reached from the street (round the porch's posts) and leaving everything else reached as before.
//!
//! Plot coordinates throughout (the street along z = 0, as `town.ts` lays a house out).

use client_base::content_index::Content;
use client_base::content_types_a::Layer;
use client_base::household_types::HouseholdDraft;

use crate::garden_fences::hash;
use crate::surfaces::{Shape, front_tile, size_of};
use crate::town_types::{Axis, Door, Placement, Rect, Wall};

/// What a household rides (content ids).
pub const RIDE_BIKE: &str = "bicycle";
pub const RIDE_KIDS: &str = "bicycleChild";
pub const RIDE_SCOOTER: &str = "eScooter";
/// The bicycles a household may have, a city bike twice so it stays the common one.
pub const BIKES: [&str; 6] = [
    "bicycle",
    "bicycle",
    "mountainBike",
    "eBike",
    "roadBike",
    "cargoBike",
];
/// Bicycles a household gets at most.
const MOST_BIKES: usize = 3;
/// The chance a teen or grown-up gets a bicycle, with a car at home and without one.
const BIKE_CHANCE: (f64, f64) = (0.55, 0.9);
/// The chance a household with someone old enough gets an e-scooter too.
const SCOOTER_CHANCE: f64 = 1.0 / 6.0;
/// Children this old or older get a kids' bike.
const KIDS_BIKE_AGE: f64 = 4.0;

/// A number 0..1 for the plot at `at`, draw `k`: the same each time the town is laid out.
fn draw(at: [f64; 2], k: f64) -> f64 {
    hash(at[0], at[1], 70.0 + k)
}

/// The `k`th bicycle of the household at `at`: one of `BIKES` this content has.
fn bike_for(content: &Content, at: [f64; 2], k: f64) -> &'static str {
    let have: Vec<&'static str> = BIKES
        .iter()
        .copied()
        .filter(|d| content.object(d).is_some())
        .collect();
    have.get((draw(at, 40.0 + k) * have.len() as f64).floor() as usize)
        .copied()
        .unwrap_or(RIDE_BIKE)
}

/// The rides of `household`, living on the plot at `at` (its corner on the town), with a car at home or not.
pub fn rides_for(
    content: &Content,
    household: &HouseholdDraft,
    car: bool,
    at: [f64; 2],
) -> Vec<String> {
    let stage = |age: f64| content.stage_of(age).map_or("", |s| s.id.as_str());
    let riders = household
        .members
        .iter()
        .filter(|m| !["baby", "child"].contains(&stage(m.age)))
        .count();
    let mut out: Vec<&str> = Vec::new();
    let mut k = 0.0;
    let mut i = 0;
    while i < riders && out.len() < MOST_BIKES {
        let d = draw(at, k);
        k += 1.0;
        if d < if car { BIKE_CHANCE.0 } else { BIKE_CHANCE.1 } {
            out.push(bike_for(content, at, i as f64));
        }
        i += 1;
    }
    if riders > 0 && draw(at, 20.0) < SCOOTER_CHANCE {
        out.push(RIDE_SCOOTER);
    }
    for m in &household.members {
        if stage(m.age) == "child" && m.age >= KIDS_BIKE_AGE {
            out.push(RIDE_KIDS);
        }
    }
    out.into_iter()
        .filter(|d| content.object(d).is_some())
        .map(String::from)
        .collect()
}

/// What `place_rides` keeps clear and goes by, in plot coordinates.
pub struct RideLot<'a> {
    pub width: f64,
    pub depth: f64,
    pub walls: &'a [Wall],
    pub doors: &'a [Door],
    pub objects: &'a [Placement],
    /// Garden paths and the driveway, and anything else not to stand on (a farm's fields).
    pub paths: &'a [Rect],
    pub drive: Option<&'a Rect>,
    /// The garage, and where the player could build one: wall boxes.
    pub garages: &'a [Rect],
    pub keep: &'a [Rect],
    /// Where the posts of the porch over the front door stand: nobody walks through them.
    pub posts: &'a [[f64; 2]],
}

/// Tiles kept clear round a door, out from it.
const DOORSTEP: i64 = 2;

/// The tiles right in front of a thing, along its front.
fn front_row(x: f64, z: f64, w: f64, d: f64, rot: f64) -> Vec<[f64; 2]> {
    match ((rot + 2.0) % 4.0) as i64 {
        0 => (0..w as i64).map(|i| [x + i as f64, z - 1.0]).collect(),
        1 => (0..d as i64).map(|i| [x - 1.0, z + i as f64]).collect(),
        2 => (0..w as i64).map(|i| [x + i as f64, z + d]).collect(),
        _ => (0..d as i64).map(|i| [x + w, z + i as f64]).collect(),
    }
}

/// The tiles right behind a thing, along its back.
fn back_tiles(x: f64, z: f64, w: f64, d: f64, rot: f64) -> Vec<[f64; 2]> {
    front_row(x, z, w, d, rot + 2.0)
}

fn overlaps(r: &Rect, x: f64, z: f64, m: f64) -> bool {
    x < r.x + r.w + m && x + 1.0 > r.x - m && z < r.z + r.d + m && z + 1.0 > r.z - m
}

/// Where `defs` stand on `lot` (one that finds no room is left out): each outdoors with its back to the house or the
/// garage, near the front door and the others, clear of the driveway by a tile, of the paths, the doorsteps and the
/// tiles things are used from, a tile in from the plot's edge; its own front tile reached from the street, and every
/// tile reached before still reached. `rand` (0..1, by draw) breaks ties the same way each time.
pub fn place_rides(
    content: &Content,
    lot: &RideLot,
    defs: &[String],
    rand: &dyn Fn(f64) -> f64,
) -> Vec<Placement> {
    let (ww, dd) = (lot.width as i64, lot.depth as i64);
    let key = |x: f64, z: f64| (z as i64 * ww + x as i64) as usize;
    let in_lot = |x: f64, z: f64| x >= 0.0 && z >= 0.0 && x < lot.width && z < lot.depth;
    let n_tiles = (ww * dd).max(0) as usize;
    let mut blocked = vec![false; n_tiles];
    let xs: Vec<f64> = lot.walls.iter().flat_map(|w| [w[0], w[2]]).collect();
    let zs: Vec<f64> = lot.walls.iter().flat_map(|w| [w[1], w[3]]).collect();
    let house = (!xs.is_empty()).then(|| {
        let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
        let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (min(&xs), min(&zs), max(&xs), max(&zs))
    });
    let in_house = |x: f64, z: f64| {
        house.is_some_and(|(x0, z0, x1, z1)| x >= x0 && x < x1 && z >= z0 && z < z1)
    };
    let in_garage = |x: f64, z: f64| lot.garages.iter().any(|g| overlaps(g, x, z, 0.0));
    for z in 0..dd {
        for x in 0..ww {
            if in_house(x as f64, z as f64) || in_garage(x as f64, z as f64) {
                blocked[key(x as f64, z as f64)] = true;
            }
        }
    }
    for &[x, z] in lot.posts {
        if in_lot(x, z) {
            blocked[key(x, z)] = true;
        }
    }
    // Not to stand on: the paths, the driveway and a tile round it, doorsteps, where things are used from.
    let mut keep = vec![false; n_tiles];
    for o in lot.objects {
        let def = content.object(&o.def);
        let shape = def.map(Shape::from);
        let [w, d] = size_of(shape.as_ref(), o.rot, None);
        let ground = def.is_none_or(|d| d.layer.is_none_or(|l| l == Layer::Floor));
        for dz in 0..d as i64 {
            for dx in 0..w as i64 {
                let (x, z) = (o.x.floor() + dx as f64, o.z.floor() + dz as f64);
                if in_lot(x, z) {
                    if ground {
                        blocked[key(x, z)] = true
                    } else {
                        keep[key(x, z)] = true
                    }
                }
            }
        }
        if def.is_some_and(|d| !d.interactions.is_empty()) {
            let [fx, fz] = front_tile(o.x.floor(), o.z.floor(), w, d, o.rot);
            if in_lot(fx, fz) {
                keep[key(fx, fz)] = true;
            }
        }
    }
    for z in 0..dd {
        for x in 0..ww {
            let (fx, fz) = (x as f64, z as f64);
            if lot
                .paths
                .iter()
                .chain(lot.keep)
                .any(|r| overlaps(r, fx, fz, 0.0))
                || lot.drive.is_some_and(|r| overlaps(r, fx, fz, 1.0))
            {
                keep[key(fx, fz)] = true;
            }
        }
    }
    for door in lot.doors {
        // The two tiles either side of the doorway; out from the one outside the house.
        let (a, b) = if door.axis == Axis::X {
            ([door.x, door.z - 1.0], [door.x, door.z])
        } else {
            ([door.x - 1.0, door.z], [door.x, door.z])
        };
        let (out, inside) = if in_house(a[0], a[1]) { (b, a) } else { (a, b) };
        let (sx, sz) = (out[0] - inside[0], out[1] - inside[1]);
        for k in 0..DOORSTEP {
            for side in [-1.0, 0.0, 1.0] {
                let (x, z) = (
                    out[0] + sx * k as f64 + if sz != 0.0 { side } else { 0.0 },
                    out[1] + sz * k as f64 + if sx != 0.0 { side } else { 0.0 },
                );
                if in_lot(x, z) {
                    keep[key(x, z)] = true;
                }
            }
        }
    }
    // Where the street gets in: the paths' and the driveway's tiles on the front row.
    let mut gates: Vec<usize> = (0..ww)
        .filter(|&x| {
            lot.paths
                .iter()
                .chain(lot.drive)
                .any(|r| overlaps(r, x as f64, 0.0, 0.0))
        })
        .map(|x| key(x as f64, 0.0))
        .collect();
    let doorstep = match lot.doors.first() {
        Some(f) => {
            if f.axis == Axis::X {
                [f.x, f.z - 1.0]
            } else {
                [f.x - 1.0, f.z]
            }
        }
        None => [(lot.width / 2.0).floor(), 1.0],
    };
    if gates.is_empty() {
        gates.push(key(doorstep[0], doorstep[1]));
    }
    let reach = |blocked: &[bool]| -> Vec<bool> {
        let mut seen = vec![false; n_tiles];
        let mut queue: Vec<usize> = gates.iter().copied().filter(|&k| !blocked[k]).collect();
        for &k in &queue {
            seen[k] = true;
        }
        let mut i = 0;
        while i < queue.len() {
            let (x, z) = ((queue[i] as i64 % ww) as f64, (queue[i] as i64 / ww) as f64);
            for (nx, nz) in [(x + 1.0, z), (x - 1.0, z), (x, z + 1.0), (x, z - 1.0)] {
                if !in_lot(nx, nz) || blocked[key(nx, nz)] || seen[key(nx, nz)] {
                    continue;
                }
                seen[key(nx, nz)] = true;
                queue.push(key(nx, nz));
            }
            i += 1;
        }
        seen
    };
    let before = reach(&blocked);
    let mut out: Vec<Placement> = Vec::new();
    let mut taken: Vec<[f64; 2]> = Vec::new();
    let mut n = 0.0;
    let near = |x: f64, z: f64| {
        [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
            .iter()
            .any(|&(ox, oz)| in_house(x + ox, z + oz) || in_garage(x + ox, z + oz))
    };
    for def in defs {
        let shape = content.object(def).map(Shape::from);
        struct Spot {
            x: f64,
            z: f64,
            rot: f64,
            score: f64,
        }
        let mut spots: Vec<Spot> = Vec::new();
        for rot in [0.0, 1.0, 2.0, 3.0] {
            let [w, d] = size_of(shape.as_ref(), rot, None);
            let mut z = 1.0;
            while z + d <= lot.depth - 1.0 {
                let mut x = 1.0;
                while x + w <= lot.width - 1.0 {
                    let fronts = front_row(x, z, w, d, rot);
                    let bad = fronts.iter().any(|&[fx, fz]| {
                        fx < 1.0
                            || fz < 1.0
                            || fx >= lot.width - 1.0
                            || fz >= lot.depth - 1.0
                            || blocked[key(fx, fz)]
                            || lot.drive.is_some_and(|r| overlaps(r, fx, fz, 0.0))
                    });
                    if !bad {
                        let [fx, fz] = front_tile(x, z, w, d, rot);
                        let free = (0..d as i64).all(|dz| {
                            (0..w as i64).all(|dx| {
                                !blocked[key(x + dx as f64, z + dz as f64)]
                                    && !keep[key(x + dx as f64, z + dz as f64)]
                            })
                        });
                        if free {
                            // Its back against the house or the garage (or a tile off), near the front door and the others.
                            let back = back_tiles(x, z, w, d, rot);
                            let against = back
                                .iter()
                                .all(|&[bx, bz]| in_house(bx, bz) || in_garage(bx, bz));
                            if against || back.iter().any(|&[bx, bz]| near(bx, bz)) {
                                let door = (fx - doorstep[0]).abs() + (fz - doorstep[1]).abs();
                                let others = if taken.is_empty() {
                                    0.0
                                } else {
                                    taken
                                        .iter()
                                        .map(|[tx, tz]| (tx - x).abs() + (tz - z).abs())
                                        .fold(f64::INFINITY, f64::min)
                                };
                                let score = door * 0.5
                                    + others
                                    + if against { 0.0 } else { 4.0 }
                                    + rand(n) * 3.0;
                                n += 1.0;
                                spots.push(Spot { x, z, rot, score });
                            }
                        }
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        spots.sort_by(|a, b| (a.score - b.score).partial_cmp(&0.0).unwrap());
        for s in spots.iter().take(12) {
            let [w, d] = size_of(shape.as_ref(), s.rot, None);
            let set = |blocked: &mut [bool], v: bool| {
                for dz in 0..d as i64 {
                    for dx in 0..w as i64 {
                        blocked[key(s.x + dx as f64, s.z + dz as f64)] = v;
                    }
                }
            };
            set(&mut blocked, true);
            let after = reach(&blocked);
            let row = front_row(s.x, s.z, w, d, s.rot);
            let ok = row.iter().all(|&[fx, fz]| after[key(fx, fz)])
                && before
                    .iter()
                    .enumerate()
                    .all(|(k, &v)| !v || after[k] || blocked[k]);
            if ok {
                out.push(Placement {
                    def: def.clone(),
                    x: s.x,
                    z: s.z,
                    rot: s.rot,
                    turn: None,
                    offset: None,
                    plot: None,
                });
                taken.push([s.x, s.z]);
                for [fx, fz] in row {
                    keep[key(fx, fz)] = true;
                }
                break;
            }
            set(&mut blocked, false);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // Goldens from g05.ts (`rides.json`): the rides of households at spots, and where they stand on generated houses'
    // lots with a path, a driveway, a garage, a kept corner and porch posts, each as the TS has them.
    use super::*;
    use crate::housegen::generate_house;
    use crate::housegen::tests::{content, residents, templates};
    use crate::housegen_types::GardenSize;
    use serde_json::Value;

    fn goldens() -> Value {
        serde_json::from_str(include_str!("../goldens/rides.json")).unwrap()
    }
    fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }

    #[test]
    fn rides_match_the_goldens() {
        for case in goldens()["rides"].as_array().unwrap() {
            let ages: Vec<f64> = from(&case["ages"]);
            let members: Vec<String> = ages.iter().enumerate().map(|(k, a)| format!(r##"{{"uid":"m{k}","name":"m{k}","gender":"female","attractedTo":[],"appearance":{{"body":"#fff","skin":"#eee","hair":"#000","hairStyle":"sideSwept","height":1}},"traits":[],"perks":[],"age":{a}}}"##)).collect();
            let h: HouseholdDraft = serde_json::from_str(&format!(
                r#"{{"name":"H","members":[{}],"bonds":[]}}"#,
                members.join(",")
            ))
            .unwrap();
            let at = [
                case["at"]["x"].as_f64().unwrap(),
                case["at"]["z"].as_f64().unwrap(),
            ];
            let want: Vec<String> = from(&case["rides"]);
            assert_eq!(
                rides_for(content(), &h, case["car"].as_bool().unwrap(), at),
                want,
                "{case}"
            );
        }
    }

    #[test]
    fn placed_rides_match_the_goldens() {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
        for case in goldens()["place"].as_array().unwrap() {
            let garden: GardenSize = from(&case["garden"]);
            let h = generate_house(
                cfg,
                info,
                lot,
                t.plot.width,
                "medium",
                case["seed"].as_f64().unwrap(),
                t.lamp_tiles.unwrap(),
                t.window_tiles.unwrap(),
                residents("family").as_ref(),
                Some(garden),
            )
            .unwrap();
            let l = &case["lot"];
            let (paths, garages, keep): (Vec<Rect>, Vec<Rect>, Vec<Rect>) =
                (from(&l["paths"]), from(&l["garages"]), from(&l["keep"]));
            let (drive, posts): (Option<Rect>, Vec<[f64; 2]>) =
                (from(&l["drive"]), from(&l["posts"]));
            let ride_lot = RideLot {
                width: l["width"].as_f64().unwrap(),
                depth: l["depth"].as_f64().unwrap(),
                walls: &h.walls,
                doors: &h.doors,
                objects: &h.objects,
                paths: &paths,
                drive: drive.as_ref(),
                garages: &garages,
                keep: &keep,
                posts: &posts,
            };
            let defs: Vec<String> = from(&case["defs"]);
            let (ax, az) = (
                case["at"]["x"].as_f64().unwrap(),
                case["at"]["z"].as_f64().unwrap(),
            );
            let got = place_rides(content(), &ride_lot, &defs, &|k| hash(ax, az, 90.0 + k));
            let want: Vec<Placement> = from(&case["placed"]);
            assert_eq!(got, want, "seed {}", case["seed"]);
        }
    }
}
