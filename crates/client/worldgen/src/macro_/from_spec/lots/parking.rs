//! The lots' car parks: by the square, each area's share along its verges, and the bays kept clear of driveways.

use super::*;

/// A car park along `frontage`, as one is on the street or by a place: `bays` (fewest and most), kept off the corners
/// by `off_all`. Whether one was laid.
#[allow(clippy::too_many_arguments)]
pub(super) fn park_by(
    base_roads: &[RoadPlan],
    off_all: &dyn Fn(&Frontage) -> bool,
    dp: &mut DensePass,
    parks: &mut Vec<CarParkLaid>,
    frontage: &[Frontage],
    bays: [usize; 2],
    area: f64,
    also: Also,
) -> bool {
    let as_ = ParkAs {
        area,
        also,
        ..Default::default()
    };
    match park_along(
        base_roads,
        &mut dp.lots.ground,
        frontage,
        bays,
        &off_all,
        &as_,
    ) {
        Some(laid) => {
            parks.push(laid);
            true
        }
        None => false,
    }
}

/// A car park by each big place laid since `parked_up_to`, on its road beside its lot.
#[allow(clippy::too_many_arguments)]
pub(super) fn park_big_places(
    t: &Templates,
    classic: bool,
    base_roads: &[RoadPlan],
    off_all: &dyn Fn(&Frontage) -> bool,
    dp: &mut DensePass,
    parks: &mut Vec<CarParkLaid>,
    parked_up_to: &mut usize,
    dense: &mut Rand,
) {
    if classic {
        return;
    }
    while *parked_up_to < dp.lots.slots.len() {
        let i = *parked_up_to;
        *parked_up_to += 1;
        let Some(f) = dp
            .lots
            .placed
            .iter()
            .find(|(k, _)| *k == i)
            .map(|(_, f)| f.clone())
        else {
            continue;
        };
        let s = dp.lots.slots[i].clone();
        if !BIG_PLACES.contains(&s.template.as_str()) {
            continue;
        }
        let r = plot_rect(t, &s);
        let mid: Pt = [r.x + r.w / 2.0, r.z + r.d / 2.0];
        let along = beside_place(
            &frontage_of(base_roads, Some(&[f.road as usize]), mid, dense),
            f.side,
            &r,
        );
        let also = Also {
            serves: Some(s.index),
            square: None,
        };
        let area = s.area.unwrap_or(0.0);
        if !park_by(
            base_roads, off_all, dp, parks, &along, PLACE_BAYS, area, also,
        ) {
            park_by(base_roads, off_all, dp, parks, &along, [1, 2], area, also);
        }
    }
}

impl Lots<'_> {
    /// The public parking's car parks: by the square before any lot.
    pub(in super::super) fn square_parking(&mut self, dr: &mut Draft) {
        let spec = self.spec;
        let Lots {
            base_roads,
            dp,
            parks,
            road_lens,
            all_roads,
            meets,
            heart0,
            ..
        } = self;
        let heart0 = *heart0;
        let centre = &dr.centre;
        let off_all = corners_with(base_roads, &road_lens[..], all_roads, CORNER, meets);
        let mut dense = || dr.dense_stream.next();
        if let (Some(c), Some(h0), false) = (&centre, heart0, spec.classic) {
            {
                let by = by_square(
                    base_roads,
                    &frontage_of(base_roads, Some(all_roads), h0, &mut dense),
                    h0,
                );
                // (On a side street first: the high street's frontage is the centre's shops'.)
                let streets: Vec<Frontage> = by
                    .iter()
                    .filter(|f| f.road != c.road)
                    .chain(by.iter().filter(|f| f.road == c.road))
                    .cloned()
                    .collect();
                let sq = Also {
                    serves: None,
                    square: Some(true),
                };
                if !park_by(
                    base_roads,
                    &off_all,
                    dp,
                    parks,
                    &streets,
                    SQUARE_BAYS,
                    0.0,
                    sq,
                ) {
                    park_by(base_roads, &off_all, dp, parks, &streets, [1, 2], 0.0, sq);
                }
            }
        }
    }

    /// Parking in each area: pairs of bays by the verge nearest its middle till it has its share.
    pub(in super::super) fn parking_in_areas(&mut self, dr: &mut Draft) {
        let (content, t, spec) = (self.content, self.t, self.spec);
        let Lots {
            base_roads,
            dp,
            parks,
            road_lens,
            all_roads,
            meets,
            ..
        } = self;
        let plans = &dr.plans;
        let off_all = corners_with(base_roads, &road_lens[..], all_roads, CORNER, meets);
        let near_corners = corners_with(base_roads, &road_lens[..], all_roads, NEAR_CORNER, meets);
        let mut rand = || dr.world_rand.borrow_mut().next();
        let footprint = footprint_in(content);
        let drives = Drives::new(drive_lines(t, &dp.lots.slots, base_roads, &footprint));
        for (a, plan) in plans.iter().enumerate() {
            let homes = if spec.classic {
                0.0
            } else {
                dp.lots
                    .slots
                    .iter()
                    .filter(|s| s.kind == SlotKind::House && s.area.unwrap_or(0.0) as usize == a)
                    .count() as f64
            };
            let spaces = parking_for(homes, a == 0);
            let frontage = frontage_of(base_roads, Some(&plan.roads), plan.centre, &mut rand);
            let bays = parks
                .iter()
                .filter(|p| p.park.area == a as f64)
                .map(|p| p.bays.len())
                .sum::<usize>() as f64;
            let want = (spaces - bays).max(0.0) as usize;
            let pairs = verge_parking(
                base_roads,
                &mut dp.lots.ground,
                &frontage,
                want,
                a as f64,
                &off_all,
                Some(&drives),
                PARK_BEND,
                None,
            );
            let got: usize = pairs.iter().map(|p| p.bays.len()).sum();
            parks.extend(pairs);
            // (An area whose streets bend too much for its share, or meet too often: single bays on looser stretches.)
            let short = spaces - bays - got as f64;
            if short > 0.0 {
                parks.extend(verge_parking(
                    base_roads,
                    &mut dp.lots.ground,
                    &frontage,
                    short as usize,
                    a as f64,
                    &near_corners,
                    Some(&drives),
                    LOOSE_BEND,
                    None,
                ));
            }
        }
    }

    /// The lots are down: the bays kept clear of every driveway, and an area whose bays all went given a pair, or one.
    /// What the lots left goes into the world.
    pub(in super::super) fn bays_clear_of_drives(self, dr: &mut Draft) {
        let (content, t, spec) = (self.content, self.t, self.spec);
        let Lots {
            base_roads,
            mut dp,
            parks,
            trails,
            pads,
            orchards,
            farm_middles,
            road_lens,
            all_roads,
            meets,
            ..
        } = self;
        let (plans, slots) = (&dr.plans, &dr.slots);
        let world_roads = &mut dr.world_roads;
        let near_corners =
            corners_with(base_roads, &road_lens[..], &all_roads, NEAR_CORNER, &meets);
        let mut rand = || dr.world_rand.borrow_mut().next();
        let footprint = footprint_in(content);
        let mut ground = std::mem::replace(&mut dp.lots.ground, Ground::new(1, 1, &[], &[]));
        drop(dp);
        world_roads.extend(trails);
        // The bays, every one clear of every driveway.
        let lines = Drives::new(drive_lines(t, slots, base_roads, &footprint));
        let (mut parking, mut car_parks): (Vec<ParkingBay>, Vec<CarPark>) =
            clear_of_drives(&parks, &lines);
        // (An area whose bays all went: a pair, or one, by the verge where none is by a driveway now.)
        for (a, plan) in plans.iter().enumerate() {
            if spec.classic || parking.iter().any(|b| b.area == a as f64) {
                continue;
            }
            let frontage = frontage_of(world_roads, Some(&plan.roads), plan.centre, &mut rand);
            let mut verge = |most, corners: &dyn Fn(&Frontage) -> bool| {
                verge_parking(
                    world_roads,
                    &mut ground,
                    &frontage,
                    most,
                    a as f64,
                    corners,
                    Some(&lines),
                    LOOSE_BEND,
                    None,
                )
            };
            let mut got = verge(2, &near_corners);
            if got.is_empty() {
                got = verge(1, &near_corners);
            }
            if got.is_empty() {
                // (Last, one bay nearer a corner than the rule: a village with none has nowhere for a visitor's car.)
                got = verge(1, &|_| true);
            }
            for p in got {
                let k = car_parks.len() as f64;
                parking.extend(p.bays.iter().map(|b| ParkingBay {
                    park: Some(k),
                    ..b.clone()
                }));
                car_parks.push(p.park);
            }
        }

        dr.parking = parking;
        dr.car_parks = car_parks;
        dr.pads = pads;
        dr.orchards = orchards;
        dr.farm_middles = farm_middles;
    }
}
