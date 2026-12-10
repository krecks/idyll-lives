//! Infill: where blocks are filled in, small villages folded, parked cars set again.

use super::*;

/// Where the blocks are filled in.
pub(super) fn infill_spots(
    codes: &[u8],
    cols: usize,
    rows: usize,
    built: &[Vec<usize>],
) -> Vec<Pt> {
    let mut taken = vec![0u8; codes.len()];
    for cells in built {
        for &k in cells {
            taken[k] = 1;
        }
    }
    let mut seen = vec![0u8; codes.len()];
    let mut out = Vec::new();
    let apart = INFILL_APART / USE_CELL;
    for k0 in 0..codes.len() {
        let c = codes[k0];
        if seen[k0] != 0 || taken[k0] != 0 || c == 0 || c == code(UseKind::Green) {
            continue;
        }
        let mut cells = Vec::new();
        let mut stack = vec![k0];
        seen[k0] = 1;
        while let Some(k) = stack.pop() {
            cells.push(k);
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let n = b as usize * cols + a as usize;
                if seen[n] != 0 || taken[n] != 0 || codes[n] != c {
                    continue;
                }
                seen[n] = 1;
                stack.push(n);
            }
        }
        let n = cells.len() as f64;
        let mi = cells.iter().fold(0.0, |s, &k| s + (k % cols) as f64) / n;
        let mj = cells.iter().fold(0.0, |s, &k| s + (k / cols) as f64) / n;
        let d = |k: usize| pmath::hypot((k % cols) as f64 - mi, (k / cols) as f64 - mj);
        cells.sort_by(|&x, &y| {
            let dd = d(x) - d(y);
            if dd != 0.0 && !dd.is_nan() {
                dd.partial_cmp(&0.0).unwrap()
            } else {
                x.cmp(&y)
            }
        });
        let mut picked: Vec<(f64, f64)> = Vec::new();
        for k in cells {
            let (i, j) = ((k % cols) as f64, (k / cols) as f64);
            if picked
                .iter()
                .any(|&(pi, pj)| pmath::hypot(pi - i, pj - j) < apart)
            {
                continue;
            }
            picked.push((i, j));
            out.push([(i + 0.5) * USE_CELL, (j + 0.5) * USE_CELL]);
        }
    }
    out
}

/// `draft` with each of `villages` that has fewer than `VILLAGE_LOTS` lots folded into the nearest other area.
pub(super) fn fold_small_villages(
    draft: &NeighbourhoodDraft,
    villages: &[usize],
    t: &Templates,
) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    if villages.is_empty() {
        return draft.clone();
    }
    let small: Vec<usize> = villages
        .iter()
        .copied()
        .filter(|&v| {
            v > 0
                && draft
                    .slots
                    .iter()
                    .filter(|s| s.area.unwrap_or(0.0) == v as f64 && s.kind != SlotKind::Outdoor)
                    .count()
                    < VILLAGE_LOTS
        })
        .collect();
    if small.is_empty() {
        return draft.clone();
    }
    let areas = open.areas.clone();
    let keep: Vec<usize> = (0..areas.len()).filter(|i| !small.contains(i)).collect();
    let mid = |i: usize| middle(&area_rect(&areas[i]));
    let into = |a: usize| {
        if keep.contains(&a) {
            a
        } else {
            keep.iter().copied().fold(keep[0], |k, b| {
                if dist(mid(b), mid(a)) < dist(mid(k), mid(a)) {
                    b
                } else {
                    k
                }
            })
        }
    };
    let mut draft = draft.clone();
    // (Its outdoor spots too far from the area it goes with: gone, and their trails.)
    let spots: BTreeSet<usize> = draft
        .slots
        .iter()
        .filter(|s| {
            let a = s.area.unwrap_or(0.0) as usize;
            s.kind == SlotKind::Outdoor
                && small.contains(&a)
                && off_rect(&area_rect(&areas[into(a)]), middle(&plot_rect(t, s)))
                    > crate::proposal::SPOT_REACH
        })
        .map(|s| s.index as usize)
        .collect();
    if !spots.is_empty() {
        let trails: BTreeSet<usize> = spots
            .iter()
            .filter_map(|&i| own_trail(&draft.roads, t, &draft.slots[i]))
            .collect();
        draft = remove_lots(&draft, &spots);
        draft.roads = draft
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !trails.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
    }
    let to = |a: f64| keep.iter().position(|&k| k == into(a as usize)).unwrap() as f64;
    for r in draft.roads.iter_mut() {
        if let Some(a) = r.area {
            r.area = Some(to(a));
        }
    }
    for s in draft.slots.iter_mut() {
        s.area = Some(to(s.area.unwrap_or(0.0)));
    }
    let o = draft.open.as_mut().unwrap();
    o.areas = keep.iter().map(|&a| areas[a].clone()).collect();
    o.places = Some(
        o.places
            .take()
            .unwrap_or_default()
            .into_iter()
            .map(|p| client_base::protocol_town::TownPlace {
                area: to(p.area),
                ..p
            })
            .collect(),
    );
    for p in o.parking.iter_mut() {
        p.area = to(p.area);
    }
    if let Some(parks) = o.car_parks.as_mut() {
        for p in parks.iter_mut() {
            p.area = to(p.area);
        }
    }
    draft
}

/// `draft` with the parking of each area of `areas` laid again as the generator lays it.
pub(super) fn parked_again(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    areas: &BTreeSet<usize>,
    seed: f64,
) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    if areas.is_empty() {
        return draft.clone();
    }
    // (The car parks of the areas laid again go, the others' kept with their bays numbered again.)
    let drop: Vec<usize> = (0..open.parking.len())
        .filter(|&i| areas.contains(&(open.parking[i].area as usize)))
        .collect();
    let left = open_without_bays(open, drop);
    let mut parking = left.parking.clone();
    let mut car_parks: Vec<CarPark> = left.car_parks.clone().unwrap_or_default();
    let mut ground = town_ground(
        &NeighbourhoodDraft {
            open: Some(left),
            ..draft.clone()
        },
        t,
        None,
    );
    let roads = &draft.roads;
    let foot = |def: &str| {
        content
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(x, z)| [x, z])
    };
    let drives = Drives::new(drive_lines(t, &draft.slots, roads, &foot));
    let all_roads: Vec<usize> = (0..roads.len())
        .filter(|&i| roads[i].kind != Some(RoadKind::Trail))
        .collect();
    let meets: HashMap<usize, Vec<f64>> = meets_of(roads, all_roads.iter().copied());
    let off_all = corners_of(roads, &all_roads, CORNER, &meets);
    let put = |laid: CarParkLaid, parking: &mut Vec<ParkingBay>, car_parks: &mut Vec<CarPark>| {
        let k = car_parks.len() as f64;
        parking.extend(
            laid.bays
                .into_iter()
                .map(|b| ParkingBay { park: Some(k), ..b }),
        );
        car_parks.push(laid.park);
    };
    for &a in areas {
        let Some(area) = open.areas.get(a) else {
            continue;
        };
        let own: Vec<usize> = (0..roads.len())
            .filter(|&i| roads[i].area == Some(a as f64) && fronted(&roads[i]))
            .collect();
        if own.is_empty() {
            continue;
        }
        let mut rand = stream(mix(seed, &["parking", &num(a as f64)]));
        let as_ = |also: Also| ParkAs {
            drives: Some(&drives),
            bend: PARK_BEND,
            area: a as f64,
            also,
            index: None,
        };
        // By the square: on the streets nearest it.
        let square = open
            .centre
            .as_ref()
            .and_then(|cs| cs.iter().find(|c| c.area == a as f64))
            .and_then(|c| c.square.clone())
            .or_else(|| {
                if a == 0 {
                    open.squares.as_ref().and_then(|s| s.first().cloned())
                } else {
                    None
                }
            });
        if let Some(sq) = square.filter(|s| !s.is_empty()) {
            let c = centroid(&sq);
            let by = by_square(
                roads,
                &frontage_of(roads, Some(&all_roads), c, &mut rand),
                c,
            );
            if let Some(laid) = park_along(
                roads,
                &mut ground,
                &by,
                SQUARE_BAYS,
                &off_all,
                &as_(Also {
                    serves: None,
                    square: Some(true),
                }),
            ) {
                put(laid, &mut parking, &mut car_parks);
            }
        }
        // By each big place, on its road beside its lot.
        for s in &draft.slots {
            if s.area.unwrap_or(0.0) != a as f64
                || s.kind != SlotKind::Shop
                || !BIG_PLACES.contains(&s.template.as_str())
            {
                continue;
            }
            let spot = entry_of(draft, t, s);
            if spot.road < 0 {
                continue;
            }
            let r = plot_rect(t, s);
            let front = frontage_of(roads, Some(&[spot.road as usize]), middle(&r), &mut rand);
            let by = beside_place(&front, spot.side, &r);
            if let Some(laid) = park_along(
                roads,
                &mut ground,
                &by,
                PLACE_BAYS,
                &off_all,
                &as_(Also {
                    serves: Some(s.index),
                    square: None,
                }),
            ) {
                put(laid, &mut parking, &mut car_parks);
            }
        }
        // (Pairs of bays by the verge, as the generator lays them, its car parks' bays counted.)
        let homes = draft
            .slots
            .iter()
            .filter(|s| s.kind == SlotKind::House && s.area.unwrap_or(0.0) == a as f64)
            .count() as f64;
        let spaces = parking_for(homes, a == 0)
            - parking.iter().filter(|p| p.area == a as f64).count() as f64;
        let mut fr = stream(mix(seed, &["parking", &num(a as f64)]));
        let front = frontage_of(roads, Some(&own), middle(&area_rect(area)), &mut fr);
        for p in verge_parking(
            roads,
            &mut ground,
            &front,
            spaces.max(0.0) as usize,
            a as f64,
            &off_all,
            Some(&drives),
            PARK_BEND,
            None,
        ) {
            put(p, &mut parking, &mut car_parks);
        }
    }
    let mut out = draft.clone();
    let o = out.open.as_mut().unwrap();
    o.parking = parking;
    o.car_parks = Some(car_parks);
    out
}
