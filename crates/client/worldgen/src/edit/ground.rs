//! The generator's `Ground` made again from a draft, for the town edits: a port of web/src/game/edit/ground.ts. Its
//! roads, greens, water with its shore strip, every lot, the parking (its car parks and their bays), the squares, the
//! trails and the orchards, each taken as the generator took it when it laid them (`macro.ts` `generateFromSpec`); and
//! where each lot meets its road, and the public parking without some of its bays (a car park goes whole:
//! `without_bays`).

use std::collections::BTreeSet;

use client_base::protocol_town::{CarPark, ParkingBay, RoadKind, ZoneKind};

use crate::land_masks::unrle;
use crate::macro_::{SHORE_GAP, grown};
use crate::open_draft::OpenWorldDraft;
use crate::parking::{bay_rect, car_park_rect};
use crate::roads::{Pt, RoadIndex, inside, lengths, nearest, point_at};
use crate::town::{Ground, turner};
use crate::town_types::{
    Facing, NeighbourhoodDraft, PlotSlot, SlotKind, Templates, bounds_of, plot_rect,
};

/// A place along a road: which road, how far along it (m), and which side (+1: its left, looking along it; -1: its
/// right). `road` is -1 in a town with no roads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadSpot {
    pub road: i64,
    pub s: f64,
    pub side: i8,
}

/// The tiles the water (with its shore strip), the parking, the squares, the trails and the orchards take on `draft`'s
/// world.
fn base_of(draft: &NeighbourhoodDraft) -> Vec<u8> {
    let (w, d) = (draft.width as usize, draft.depth as usize);
    let open = draft.open.as_ref();
    let mut mask = vec![0u8; w * d];
    let take = |mask: &mut Vec<u8>, x: f64, z: f64, rw: f64, rd: f64, grow: f64| {
        let mut zz = (z - grow).max(0.0);
        while zz < (d as f64).min(z + rd + grow) {
            let mut xx = (x - grow).max(0.0);
            while xx < (w as f64).min(x + rw + grow) {
                mask[zz as usize * w + xx as usize] = 1;
                xx += 1.0;
            }
            zz += 1.0;
        }
    };
    if let Some(o) = open {
        mask = grown(&unrle(&o.water, w * d), w, d, SHORE_GAP);
        // A car park's asphalt and a parking bay's ground, and a metre round each.
        for p in o.car_parks.iter().flatten() {
            let r = car_park_rect(p);
            take(&mut mask, r.x, r.z, r.w, r.d, 1.0);
        }
        for p in &o.parking {
            let r = bay_rect(p.x, p.z, p.yaw);
            take(&mut mask, r.x, r.z, r.w, r.d, 1.0);
        }
        // A square's own tiles (those whose middle is in it).
        for q in o.squares.iter().flatten() {
            let b = bounds_of(q);
            let mut z = b.z.floor().max(0.0);
            while z < (d as f64).min((b.z + b.d).ceil()) {
                let mut x = b.x.floor().max(0.0);
                while x < (w as f64).min((b.x + b.w).ceil()) {
                    if inside(q, x + 0.5, z + 0.5) {
                        mask[z as usize * w + x as usize] = 1;
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    }
    // Nothing goes down on a trail (a tile round each of its points), nor in an orchard (and 2 m round it).
    for r in &draft.roads {
        if r.kind == Some(RoadKind::Trail) {
            for &[x, z] in &r.points {
                take(&mut mask, x.floor() - 1.0, z.floor() - 1.0, 3.0, 3.0, 0.0);
            }
        }
    }
    for zone in open.map(|o| o.zones.as_slice()).unwrap_or(&[]) {
        if zone.kind == ZoneKind::Orchard && !zone.poly.is_empty() {
            let b = bounds_of(&zone.poly);
            take(&mut mask, b.x, b.z, b.w, b.d, 2.0);
        }
    }
    mask
}

/// What a set of roads' fixed ground was made from (the TS's `bases`, a `WeakMap` by the roads and compared by
/// identity; here by value, the last one kept per thread).
#[derive(PartialEq)]
struct BaseKey {
    w: f64,
    d: f64,
    roads: Vec<client_base::protocol_town::RoadPlan>,
    greens: Vec<Vec<Pt>>,
    water: Option<Vec<f64>>,
    parking: Option<Vec<ParkingBay>>,
    car_parks: Option<Vec<CarPark>>,
    squares: Option<Vec<Vec<Pt>>>,
    zones: Option<Vec<client_base::protocol_town::WorldZone>>,
}

thread_local! {
    static BASE: std::cell::RefCell<Option<(BaseKey, Ground)>> = const { std::cell::RefCell::new(None) };
}

/// The ground of `draft`'s roads, greens, water, parking, squares, trails and orchards (what the lots don't change).
/// shortcut: one set kept per thread, compared by value; G-09 keys it by the draft's generation.
fn base_ground(draft: &NeighbourhoodDraft) -> Ground {
    let open = draft.open.as_ref();
    let same = |k: &BaseKey| {
        k.w == draft.width
            && k.d == draft.depth
            && k.roads == draft.roads
            && k.greens == draft.greens
            && k.water.as_ref() == open.map(|o| &o.water)
            && k.parking.as_ref() == open.map(|o| &o.parking)
            && k.car_parks.as_ref() == open.and_then(|o| o.car_parks.as_ref())
            && k.squares.as_ref() == open.and_then(|o| o.squares.as_ref())
            && k.zones.as_ref() == open.map(|o| &o.zones)
    };
    if let Some(g) = BASE.with(|b| {
        b.borrow()
            .as_ref()
            .filter(|(k, _)| same(k))
            .map(|(_, g)| g.clone())
    }) {
        return g;
    }
    let mut ground = Ground::new(
        draft.width as usize,
        draft.depth as usize,
        &draft.roads,
        &draft.greens,
    );
    ground.block(&base_of(draft));
    let key = BaseKey {
        w: draft.width,
        d: draft.depth,
        roads: draft.roads.clone(),
        greens: draft.greens.clone(),
        water: open.map(|o| o.water.clone()),
        parking: open.map(|o| o.parking.clone()),
        car_parks: open.and_then(|o| o.car_parks.clone()),
        squares: open.and_then(|o| o.squares.clone()),
        zones: open.map(|o| o.zones.clone()),
    };
    BASE.with(|b| *b.borrow_mut() = Some((key, ground.clone())));
    ground
}

/// The ground of `draft` as the generator would have it with everything on it laid already (see the module's note),
/// and every lot (a terrace lot with a metre round it). `except`: that lot left off (one being moved or refitted).
pub fn town_ground(draft: &NeighbourhoodDraft, t: &Templates, except: Option<usize>) -> Ground {
    let mut ground = base_ground(draft);
    for s in &draft.slots {
        if Some(s.index as usize) != except {
            let grow = if s.lot == Some(crate::town_types::LotSize::Terrace) {
                1.0
            } else {
                0.0
            };
            ground.take(&plot_rect(t, s), grow);
        }
    }
    ground
}

/// The middle of a lot's front edge on the town: where it meets its road.
pub fn front_of(t: &Templates, s: &PlotSlot) -> Pt {
    let r = plot_rect(t, s);
    let odd = (s.facing as u8) % 2 == 1;
    let (lw, ld) = if odd { (r.d, r.w) } else { (r.w, r.d) };
    turner(r.x, r.z, lw, ld, s.facing as u8).point([lw / 2.0, 0.0])
}

/// Where each lot of `draft` meets its road (by slot index; see `entry_of`).
pub fn entries_of(draft: &NeighbourhoodDraft, t: &Templates) -> Vec<RoadSpot> {
    let index = RoadIndex::new(&draft.roads);
    draft
        .slots
        .iter()
        .map(|s| entry_on(draft, &index, t, s))
        .collect()
}

/// Where lot `s` meets its road: the road nearest the middle of its front (not a trail, but for an outdoor place,
/// which its trail leads to), how far along it and which side. A park on a green meets the road nearest it.
pub fn entry_of(draft: &NeighbourhoodDraft, t: &Templates, s: &PlotSlot) -> RoadSpot {
    entry_on(draft, &RoadIndex::new(&draft.roads), t, s)
}

fn entry_on(
    draft: &NeighbourhoodDraft,
    index: &RoadIndex,
    t: &Templates,
    s: &PlotSlot,
) -> RoadSpot {
    let roads = &draft.roads;
    let [fx, fz] = front_of(t, s);
    let may = |r: usize| (roads[r].kind == Some(RoadKind::Trail)) == (s.kind == SlotKind::Outdoor);
    // The way out of its front: a road straight ahead of it before one off to the side at a corner.
    let [ox, oz] = match s.facing {
        Facing::North => [0.0, -1.0],
        Facing::West => [-1.0, 0.0],
        Facing::South => [0.0, 1.0],
        Facing::East => [1.0, 0.0],
    };
    let mut best: i64 = -1;
    let mut score = f64::INFINITY;
    for (road, hit) in index.around(fx, fz, 40.0) {
        if !may(road) {
            continue;
        }
        let pts = &roads[road].points;
        let [px, pz] = point_at(pts, hit.s, &lengths(pts)).p;
        let ahead = if hit.dist > 0.01 {
            ((px - fx) * ox + (pz - fz) * oz) / hit.dist
        } else {
            1.0
        };
        let by = hit.dist / ahead.max(0.2);
        if by < score {
            best = road as i64;
            score = by;
        }
    }
    // (Far from any of its kind: the nearest of all.)
    if best < 0 {
        let mut dist = f64::INFINITY;
        for (i, r) in roads.iter().enumerate() {
            let d = if r.points.is_empty() {
                f64::INFINITY
            } else {
                nearest(&r.points, fx, fz, None).dist
            };
            if d < dist {
                best = i as i64;
                dist = d;
            }
        }
    }
    if best < 0 {
        return RoadSpot {
            road: -1,
            s: 0.0,
            side: 1,
        };
    }
    let n = nearest(&roads[best as usize].points, fx, fz, None);
    RoadSpot {
        road: best,
        s: n.s,
        side: n.side,
    }
}

/// Whether point `p` is inside one of the town centres' outlines (`open.centre`).
pub fn in_centre(draft: &NeighbourhoodDraft, [x, z]: Pt) -> bool {
    draft
        .open
        .as_ref()
        .and_then(|o| o.centre.as_ref())
        .is_some_and(|cs| {
            cs.iter()
                .any(|c| c.poly.len() >= 3 && inside(&c.poly, x, z))
        })
}

// ---- the public parking ----------------------------------------------------------------------------

/// The bays of `parking` that go with `bays` (indices into it): every bay of a car park any of them is in, since a car
/// park goes whole. Sorted.
pub fn whole_parks(parking: &[ParkingBay], bays: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut out: BTreeSet<usize> = BTreeSet::new();
    let mut parks: Vec<f64> = Vec::new();
    for i in bays {
        let Some(b) = parking.get(i) else { continue };
        out.insert(i);
        if let Some(p) = b.park {
            parks.push(p);
        }
    }
    if !parks.is_empty() {
        for (i, b) in parking.iter().enumerate() {
            if b.park.is_some_and(|p| parks.contains(&p)) {
                out.insert(i);
            }
        }
    }
    out.into_iter().collect()
}

/// The public parking (`parking`, `car_parks`) without the bays `bays` and the car parks they are in, whole: the bays
/// left, each numbered by its car park again, and the car parks left (None where there were none).
pub fn without_bays(
    parking: &[ParkingBay],
    car_parks: Option<&[CarPark]>,
    bays: impl IntoIterator<Item = usize>,
) -> (Vec<ParkingBay>, Option<Vec<CarPark>>) {
    let gone: BTreeSet<usize> = whole_parks(parking, bays).into_iter().collect();
    let left: Vec<ParkingBay> = parking
        .iter()
        .enumerate()
        .filter(|(i, _)| !gone.contains(i))
        .map(|(_, b)| b.clone())
        .collect();
    let Some(car_parks) = car_parks else {
        return (left, None);
    };
    // (A car park none of whose bays is left goes.)
    let kept: Vec<usize> = (0..car_parks.len())
        .filter(|&k| left.iter().any(|b| b.park == Some(k as f64)))
        .collect();
    let number = |k: f64| kept.iter().position(|&q| q as f64 == k).map(|i| i as f64);
    let parking = left
        .into_iter()
        .map(|b| match b.park {
            None => b,
            Some(p) => ParkingBay {
                park: number(p),
                ..b
            },
        })
        .collect();
    (
        parking,
        Some(kept.iter().map(|&k| car_parks[k].clone()).collect()),
    )
}

/// `open` with its public parking without `bays` (`without_bays`).
pub fn open_without_bays(
    open: &OpenWorldDraft,
    bays: impl IntoIterator<Item = usize>,
) -> OpenWorldDraft {
    let (parking, car_parks) = without_bays(&open.parking, open.car_parks.as_deref(), bays);
    OpenWorldDraft {
        parking,
        car_parks,
        ..open.clone()
    }
}
