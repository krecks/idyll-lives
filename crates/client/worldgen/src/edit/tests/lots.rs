//! editLots.test.ts (12 cases) on the generated hamlet: the same flows, every step held to the TS's (g08.ts), and the
//! test's own checks.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::Edited;
use super::super::ground::{RoadSpot, entries_of, town_ground};
use super::super::lots::*;
use super::*;
use crate::housegen_types::GardenSize;
use crate::place_lots::PlaceWhat;
use crate::places::CIVIC;
use crate::town::{LotPlacer, frontage_of, generated_id, homes_on, house_for};
use crate::town_types::{LotSize, SlotKind, plot_rect};

fn fit_json(f: &Result<LotFit, String>) -> Value {
    match f {
        Err(e) => json!({ "refused": e }),
        Ok(f) => {
            let mut v = json!({ "x": f.x, "z": f.z, "w": f.w, "d": f.d, "facing": f.facing as u8 });
            if let Some(a) = &f.about {
                v["about"] = json!(a);
            }
            v
        }
    }
}

/// Every spot along road `road` (or every road), every `step` m, both sides.
fn spots(d: &NeighbourhoodDraft, road: Option<usize>, step: f64) -> Vec<RoadSpot> {
    let mut out = Vec::new();
    for (i, r) in d.roads.iter().enumerate() {
        if road.is_some_and(|x| x != i) {
            continue;
        }
        let ls = crate::roads::lengths(&r.points);
        let mut s = 0.0;
        while s < ls[ls.len() - 1] {
            out.push(RoadSpot {
                road: i as i64,
                s,
                side: 1,
            });
            out.push(RoadSpot {
                road: i as i64,
                s,
                side: -1,
            });
            s += step;
        }
    }
    out
}

/// The first spot (along `road`, or any) where `what` fits.
fn fitting(d: &NeighbourhoodDraft, what: &LotWhat, seed: f64, road: Option<usize>) -> RoadSpot {
    let t = templates();
    *spots(d, road, 2.0)
        .iter()
        .find(|p| can_place(d, t, **p, what, seed).is_ok())
        .expect("nowhere fits")
}

fn homes_along(d: &NeighbourhoodDraft, road: usize) -> Vec<usize> {
    let e = entries_of(d, templates());
    d.slots
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            s.kind == SlotKind::House && s.lot != Some(LotSize::Farm) && e[*i].road == road as i64
        })
        .map(|(_, s)| s.index as usize)
        .collect()
}

/// The houses along `road` numbered as the generator numbers them.
fn numbered_in_turn(d: &NeighbourhoodDraft, road: usize) {
    let e = entries_of(d, templates());
    let name = d.roads[road].name.clone().unwrap();
    for side in [1i8, -1] {
        let mut along: Vec<(f64, &str)> = d
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                s.kind == SlotKind::House
                    && s.lot != Some(LotSize::Farm)
                    && e[*i].road == road as i64
                    && e[*i].side == side
            })
            .map(|(i, s)| (e[i].s, s.name.as_str()))
            .collect();
        along.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for (k, (_, n)) in along.iter().enumerate() {
            assert_eq!(
                *n,
                format!("{} {name}", k * 2 + if side > 0 { 1 } else { 2 })
            );
        }
    }
}

fn house(size: LotSize, garden: Option<GardenSize>) -> LotWhat {
    LotWhat::New(LotChoice::House { size, garden })
}

fn public(kind: SlotKind, template: &str) -> LotChoice {
    LotChoice::Public {
        kind,
        template: template.into(),
    }
}

fn civic_index(label: &str) -> usize {
    CIVIC.iter().position(|c| c.label == label).unwrap()
}

fn swaps_json(v: &[CivicSwap]) -> Value {
    Value::Array(
        v.iter()
            .map(|c| json!({ "civic": c.civic, "label": c.label }))
            .collect(),
    )
}

fn choice_of(w: &LotWhat) -> &LotChoice {
    match w {
        LotWhat::New(c) => c,
        _ => unreachable!(),
    }
}

#[test]
fn lot_edits_match_the_goldens() {
    let (c, t) = ct();
    let h = hamlet();
    let mut check = Check::new();
    check.draft("lots.hamlet", h);
    check.value(
        "lots.entries",
        Value::Array(entries_of(h, t).iter().map(spot_json).collect()),
    );

    // A street is filled with homes from the lot mix, off its corners, numbered, the same for the same seed.
    let mut roads: Vec<usize> = (0..h.roads.len()).collect();
    roads.sort_by_key(|&r| std::cmp::Reverse(homes_along(h, r).len()));
    let road = roads[0];
    let gone: BTreeSet<usize> = homes_along(h, road).into_iter().collect();
    assert!(gone.len() > 3);
    let bare_h = remove_lots(h, &gone);
    check.draft("lots.bare", &bare_h);
    let f11 = fill_street(&bare_h, t, c, road, 11.0);
    check.edit("lots.fill11", &f11);
    let filled = made_of(&f11);
    assert!(filled.slots.len() - bare_h.slots.len() > 3);
    numbered_in_turn(&filled, road);
    assert_eq!(made_of(&fill_street(&bare_h, t, c, road, 11.0)), filled);
    check.edit("lots.fill12", &fill_street(&bare_h, t, c, road, 12.0));
    let trail = h
        .roads
        .iter()
        .position(|r| r.kind == Some(client_base::protocol_town::RoadKind::Trail))
        .unwrap();
    let ft = fill_street(h, t, c, trail, 1.0);
    assert_eq!(ft, Err("A footpath has no lots along it.".into()));
    check.edit("lots.fillTrail", &ft);

    // A lot is added only where it fits and a car can drive out, just where the generator's placer would put it.
    let choice = house(LotSize::Medium, Some(GardenSize::Roomy));
    let mut rand7 = stream(7.0);
    let hf = house_for(t, LotSize::Medium, GardenSize::Roomy, &mut rand7);
    let u = crate::town_types::Unplaced {
        kind: SlotKind::House,
        area: None,
        template: hf.template.clone(),
        name: String::new(),
        lot: Some(LotSize::Medium),
        w: hf.w,
        d: hf.d,
        garden: hf.garden,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    };
    let mut fits = Vec::new();
    let (mut n_fits, mut n_room) = (0, 0);
    for (k, f) in frontage_of(&h.roads, None, [0.0, 0.0], &mut || 0.0)
        .iter()
        .enumerate()
    {
        if k % 3 != 0 {
            continue;
        }
        let fit = can_place(
            h,
            t,
            RoadSpot {
                road: f.road as i64,
                s: f.s,
                side: f.side,
            },
            &choice,
            7.0,
        );
        fits.push(fit_json(&fit));
        let why = fit.as_ref().err().cloned().unwrap_or_else(|| "fits".into());
        if why == "fits" {
            n_fits += 1;
        }
        if why == "There is no room for it here." {
            n_room += 1;
        }
        if why != "fits" && !why.contains("room") && !why.contains("driveway") {
            continue;
        }
        let mut placer = LotPlacer::new(c, t, town_ground(h, t, None), &h.roads, [0.0, 0.0], true);
        let mut r1 = stream(1.0);
        placer.place(
            std::slice::from_ref(&u),
            std::slice::from_ref(f),
            &[],
            [0.0, 0.0],
            None,
            true,
            &mut r1,
        );
        assert_eq!(placer.slots.len(), if why == "fits" { 1 } else { 0 });
        if let Ok(fit) = fit {
            let r = plot_rect(t, &placer.slots[0]);
            assert_eq!((fit.x, fit.z, fit.w, fit.d), (r.x, r.z, r.w, r.d));
        }
    }
    assert!(n_fits > 5 && n_room > 5);
    check.value("lots.fits", Value::Array(fits));
    let at7 = fitting(h, &choice, 7.0, None);
    check.value("lots.at7", spot_json(&at7));
    let add7 = add_lot(h, t, c, at7, choice_of(&choice), 7.0);
    check.edit("lots.add7", &add7);
    let town = made_of(&add7);
    assert_eq!(town.slots[h.slots.len()].template, u.template);
    numbered_in_turn(&town, at7.road as usize);
    let busy = entries_of(h, t)[h
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House && s.lot == Some(LotSize::Medium))
        .unwrap()];
    let add_busy = add_lot(h, t, c, busy, choice_of(&choice), 7.0);
    assert_eq!(add_busy, Err("There is no room for it here.".into()));
    check.edit("lots.addBusy", &add_busy);

    // Farms, public places and outdoor spots are added with what goes with them.
    let farm_w = LotWhat::New(LotChoice::Farm);
    check.edit(
        "lots.farm",
        &add_lot(
            h,
            t,
            c,
            fitting(h, &farm_w, 3.0, None),
            &LotChoice::Farm,
            3.0,
        ),
    );
    let cafe = public(SlotKind::Shop, "cafe");
    let cafe_w = LotWhat::New(cafe.clone());
    let with_cafe = add_lot(h, t, c, fitting(h, &cafe_w, 0.0, None), &cafe, 1.0);
    check.edit("lots.cafe", &with_cafe);
    let wc = made_of(&with_cafe);
    let place = wc
        .open
        .as_ref()
        .unwrap()
        .places
        .as_ref()
        .unwrap()
        .iter()
        .find(|p| p.plot == (wc.slots.len() - 1) as f64)
        .unwrap();
    assert_eq!(
        place.work,
        Some(vec!["culinary".to_string(), "hospitality".to_string()])
    );
    let spot = public(SlotKind::Outdoor, "lookout");
    let with_spot = add_lot(
        h,
        t,
        c,
        fitting(h, &LotWhat::New(spot.clone()), 0.0, None),
        &spot,
        1.0,
    );
    check.edit("lots.spot", &with_spot);
    assert_eq!(made_of(&with_spot).roads.len(), h.roads.len() + 1);
    let park_cafe = add_lot(
        h,
        t,
        c,
        fitting(h, &cafe_w, 0.0, None),
        &public(SlotKind::Park, "cafe"),
        1.0,
    );
    assert!(park_cafe.is_err());
    check.edit("lots.parkCafe", &park_cafe);

    // A lot moved keeps its house, garden, kind and household.
    let e = entries_of(h, t);
    let from = h
        .slots
        .iter()
        .find(|s| {
            s.kind == SlotKind::House
                && s.lot != Some(LotSize::Farm)
                && s.lot != Some(LotSize::Terrace)
        })
        .unwrap();
    let left = e[from.index as usize].road;
    let mut lived = h.clone();
    lived.households = vec![crate::town_types::DraftHousehold {
        household: serde_json::from_value(json!({ "name": "Test", "members": [], "bonds": [] }))
            .unwrap_or_else(|_| panic!("a household")),
        slot: from.index,
        flat: None,
    }];
    let slot_w = LotWhat::Slot(from.index as usize);
    let mroad = (0..h.roads.len())
        .find(|&i| {
            i as i64 != left
                && h.roads[i].kind != Some(client_base::protocol_town::RoadKind::Trail)
                && spots(&lived, Some(i), 2.0)
                    .iter()
                    .any(|p| can_place(&lived, t, *p, &slot_w, 0.0).is_ok())
        })
        .unwrap();
    let mat = fitting(&lived, &slot_w, 0.0, Some(mroad));
    check.value("lots.moveAt", json!({ "road": mroad, "at": spot_json(&mat), "fit": fit_json(&can_place(&lived, t, mat, &slot_w, 0.0)) }));
    let mv = move_lot(&lived, t, from.index as usize, mat);
    check.edit("lots.move", &mv);
    let town = made_of(&mv);
    numbered_in_turn(&town, mroad);
    numbered_in_turn(&town, left as usize);
    assert_eq!(town.households, lived.households);
    let onto: Vec<Value> = h
        .slots
        .iter()
        .filter(|s| s.index != from.index && s.kind == SlotKind::House)
        .map(
            |s| match move_lot(&lived, t, from.index as usize, e[s.index as usize]) {
                Err(why) => json!(why),
                Ok(_) => json!("moved"),
            },
        )
        .collect();
    check.value("lots.onto", Value::Array(onto));

    // The town's last home and last park are kept.
    let homes: BTreeSet<usize> = h
        .slots
        .iter()
        .filter(|s| homes_on(s, true) > 0.0)
        .map(|s| s.index as usize)
        .collect();
    let rh = remove_lots_edit(h, &homes);
    assert_eq!(rh, Err("The town keeps its last home.".into()));
    check.edit("lots.removeHomes", &rh);
    check.edit(
        "lots.removeAllButOne",
        &remove_lots_edit(h, &homes.iter().skip(1).copied().collect()),
    );
    let parks: Vec<usize> = h
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::Park && s.template != "market")
        .map(|s| s.index as usize)
        .collect();
    assert_eq!(parks.len(), 1);
    check.edit(
        "lots.removePark",
        &remove_lots_edit(h, &BTreeSet::from([parks[0]])),
    );
    check.edit("lots.swapPark", &swap_place(h, t, c, parks[0], "grocer"));
    let market = h.slots.iter().position(|s| s.template == "market").unwrap();
    check.edit(
        "lots.removeMarket",
        &remove_lots_edit(h, &BTreeSet::from([market])),
    );
    check.draft("lots.removeLotsHomes", &remove_lots(h, &homes));

    // The same seed draws the same house, another seed another.
    let large = house(LotSize::Large, None);
    let at5 = fitting(h, &large, 5.0, None);
    check.edit(
        "lots.large5",
        &add_lot(h, t, c, at5, choice_of(&large), 5.0),
    );
    check.edit(
        "lots.large6",
        &add_lot(h, t, c, at5, choice_of(&large), 6.0),
    );

    // A lot's garden, house, public place and a civic place's lot changed.
    let home = h
        .slots
        .iter()
        .find(|s| {
            s.kind == SlotKind::House
                && s.template.starts_with("gen:")
                && !matches!(s.lot, Some(LotSize::Farm) | Some(LotSize::Terrace))
                && !matches!(s.garden, Some(GardenSize::Snug) | Some(GardenSize::Tight))
        })
        .unwrap();
    let snug = set_garden(h, t, home.index as usize, GardenSize::Snug);
    check.edit("lots.snug", &snug);
    assert_eq!(
        made_of(&snug).slots[home.index as usize].template,
        with_garden_id(&home.template, GardenSize::Snug)
    );
    check.edit(
        "lots.sameGarden",
        &set_garden(h, t, home.index as usize, home.garden.unwrap()),
    );
    let smaller = generated_id(home.lot.unwrap(), 123.0, Some(GardenSize::Snug));
    check.edit(
        "lots.another",
        &another_house(h, t, home.index as usize, &smaller),
    );
    let farm = h
        .slots
        .iter()
        .position(|s| s.lot == Some(LotSize::Farm))
        .unwrap();
    assert_eq!(
        another_house(h, t, farm, &smaller),
        Err("A farm keeps its farmhouse.".into())
    );
    check.edit("lots.anotherFarm", &another_house(h, t, farm, &smaller));
    check.value("lots.publicChoices", json!(public_choices(t, None)));
    check.edit("lots.bakery", &swap_place(h, t, c, market, "bakery"));
    check.edit("lots.lookout", &swap_place(h, t, c, market, "lookout"));
    let hall = h
        .slots
        .iter()
        .position(|s| civic_of_lot(Some(s)) == 0)
        .unwrap();
    assert_eq!(h.slots[hall].template, "parishHall");
    check.edit("lots.hallBakery", &swap_place(h, t, c, hall, "bakery"));
    let school = civic_index("School");
    check.value("lots.hallSwaps", swaps_json(&civic_swaps(h, hall)));
    check.edit("lots.hallSchool", &swap_civic(h, t, c, hall, school, 1.0));
    let mut grown = h.clone();
    let n = h.slots.len();
    grown
        .slots
        .extend((0..60).map(|k| crate::town_types::PlotSlot {
            index: (n + k) as f64,
            ..home.clone()
        }));
    check.value("lots.grownSwaps", swaps_json(&civic_swaps(&grown, hall)));
    let gs = swap_civic(&grown, t, c, hall, school, 1.0);
    assert_eq!(gs, Err("There is no room for the school here.".into()));
    check.edit("lots.grownSchool", &gs);
    let inn = h.slots.iter().position(|s| s.template == "inn").unwrap();
    check.value("lots.innSwaps", swaps_json(&civic_swaps(&grown, inn)));
    check.edit(
        "lots.garage",
        &swap_civic(&grown, t, c, inn, civic_index("Garage"), 1.0),
    );
    let st = swap_civic(&grown, t, c, inn, civic_index("Studios"), 1.0);
    check.edit("lots.studios", &st);
    assert_eq!(st.as_ref().unwrap().cleared, vec![inn]);
    check.edit(
        "lots.church",
        &swap_civic(h, t, c, hall, civic_index("Church"), 0.0),
    );
    let ms = swap_civic(h, t, c, market, school, 0.0);
    assert_eq!(ms, Err("That is not a civic place.".into()));
    check.edit("lots.marketSchool", &ms);

    // A town with lots removed, added and moved.
    let mut town = h.clone();
    let hs: Vec<usize> = town
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && s.lot != Some(LotSize::Farm))
        .map(|s| s.index as usize)
        .collect();
    let step = |check: &mut Check, label: &str, e: Edited| -> NeighbourhoodDraft {
        check.edit(label, &e);
        made_of(&e)
    };
    town = step(
        &mut check,
        "lots.mix1",
        remove_lots_edit(&town, &BTreeSet::from([hs[1], hs[4]])),
    );
    let small = house(LotSize::Small, None);
    town = step(
        &mut check,
        "lots.mix2",
        add_lot(
            &town,
            t,
            c,
            fitting(&town, &small, 21.0, None),
            choice_of(&small),
            21.0,
        ),
    );
    town = step(
        &mut check,
        "lots.mix3",
        add_lot(&town, t, c, fitting(&town, &cafe_w, 0.0, None), &cafe, 22.0),
    );
    let camp = public(SlotKind::Outdoor, "campfire");
    town = step(
        &mut check,
        "lots.mix4",
        add_lot(
            &town,
            t,
            c,
            fitting(&town, &LotWhat::New(camp.clone()), 0.0, None),
            &camp,
            23.0,
        ),
    );
    let mover = town
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House && s.lot == Some(LotSize::Medium))
        .unwrap();
    let at = fitting(&town, &LotWhat::Slot(mover), 0.0, None);
    town = step(&mut check, "lots.mix5", move_lot(&town, t, mover, at));
    let outdoor = town
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::Outdoor)
        .unwrap();
    let at = fitting(&town, &LotWhat::Slot(outdoor), 0.0, None);
    town = step(&mut check, "lots.mix6", move_lot(&town, t, outdoor, at));
    let country = (0..town.roads.len())
        .find(|&i| {
            town.roads[i].kind == Some(client_base::protocol_town::RoadKind::Country)
                && town.roads[i].bridge.is_none()
                && fill_street(&town, t, c, i, 24.0).is_ok()
        })
        .unwrap();
    town = step(
        &mut check,
        "lots.mix7",
        fill_street(&town, t, c, country, 24.0),
    );
    let mk = town
        .slots
        .iter()
        .position(|s| s.template == "market")
        .unwrap();
    town = step(
        &mut check,
        "lots.mix8",
        swap_place(&town, t, c, mk, "grocer"),
    );
    assert!(town.slots.len() > h.slots.len());
    let probs = |d: &NeighbourhoodDraft| {
        let p = super::super::checked::edited_problems(d, t, c);
        json!({ "hard": p.hard, "soft": p.soft })
    };
    check.value("lots.mixProblems", probs(&town));
    check.value("lots.hamletProblems", probs(h));
    let _ = PlaceWhat::Civic(0);
    check.done();
}

#[test]
fn a_lots_key_is_where_it_stands_to_the_whole_metre() {
    assert_eq!(lot_key(10.4, 20.6), "10,21");
    assert_eq!(
        lot_key(-3.5, 7.5),
        format!(
            "{},{}",
            client_base::js::round(-3.5),
            client_base::js::round(7.5)
        )
    );
    let h = hamlet();
    assert_eq!(slot_of(h, &lot_key(h.slots[5].x, h.slots[5].z)), Some(5));
    // Numbered again, a generated town's names stay as they were.
    let every: Vec<i64> = (0..h.roads.len() as i64).collect();
    assert_eq!(&renumber(h, templates(), &every), h);
}

#[test]
fn the_ground_has_every_lot_the_car_parks_the_water_and_the_roads() {
    let (_, t) = ct();
    let h = hamlet();
    let ground = town_ground(h, t, None);
    for s in &h.slots {
        assert!(!ground.free(&plot_rect(t, s), 0.0, false));
    }
    for p in h.open.as_ref().unwrap().car_parks.iter().flatten() {
        assert!(!ground.free(&crate::town_types::bounds_of(&p.poly), 0.0, false));
    }
    let water = crate::land_masks::unrle(
        &h.open.as_ref().unwrap().water,
        (h.width * h.depth) as usize,
    );
    let wet = water.iter().position(|&w| w == 1).unwrap();
    assert!(ground.taken_at(
        (wet % h.width as usize) as f64 + 0.5,
        (wet / h.width as usize) as f64 + 0.5
    ));
    let [x, z] = h.roads[0].points[10];
    assert!(ground.taken_at(x, z));
    // Each home meets the road its address names.
    let e = entries_of(h, t);
    let homes: Vec<_> = h
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && s.lot != Some(LotSize::Farm))
        .collect();
    assert!(homes.len() > 10);
    for s in homes {
        assert!(s.name.ends_with(
            &format!(" {}", h.roads[e[s.index as usize].road as usize].name.as_ref().unwrap())
        ));
    }
}

#[test]
fn the_check_on_every_pointer_move_is_under_5_ms() {
    let t = templates();
    let h = hamlet();
    let choice = house(LotSize::Small, Some(GardenSize::Roomy));
    let home = h
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House && s.lot == Some(LotSize::Medium))
        .unwrap();
    let along: Vec<RoadSpot> = spots(h, None, 1.0)
        .into_iter()
        .enumerate()
        .filter(|(k, _)| k % 7 == 0)
        .map(|(_, s)| s)
        .collect();
    let _ = can_place(h, t, along[0], &choice, 9.0);
    let _ = can_place(h, t, along[0], &LotWhat::Slot(home), 0.0);
    let t0 = std::time::Instant::now();
    for at in &along {
        let _ = can_place(h, t, *at, &choice, 9.0);
        let _ = can_place(h, t, *at, &LotWhat::Slot(home), 0.0);
    }
    let each = t0.elapsed().as_secs_f64() * 1000.0 / (along.len() * 2) as f64;
    assert!(along.len() > 100);
    println!(
        "can_place: {each:.3} ms a check ({} checks)",
        along.len() * 2
    );
    assert!(each < 5.0, "{each} ms");
}
