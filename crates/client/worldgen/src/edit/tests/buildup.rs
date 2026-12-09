//! editBuildup.test.ts (14 cases) on a town's plan (country 11, a town with a few villages): the same flows, every step
//! held to the TS's (g08.ts), and the test's own checks.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::buildup::*;
use super::super::ground::entries_of;
use super::super::lots::{civic_of_lot, remove_lots, swap_civic};
use super::super::streets::{StreetStroke, draw_street, remove_road};
use super::*;
use crate::edit_history::TownHistory;
use crate::places::CIVIC;
use crate::roads::{RoadIndex, inside};
use client_base::protocol_town::{RoadEnd, RoadKind};

fn town() -> &'static NeighbourhoodDraft {
    static T: OnceLock<NeighbourhoodDraft> = OnceLock::new();
    T.get_or_init(|| {
        let o = PartialWorldOptions {
            town: Some(TownSize::Town),
            villages: Some(Villages::Few),
            size: Some(client_base::protocol_town::LandSize::Medium),
            ..Default::default()
        };
        plan_of("country", 11.0, &o)
    })
}

fn offered_json(v: &[CivicOffer]) -> Value {
    Value::Array(
        v.iter()
            .map(|c| json!({ "civic": c.civic, "label": c.label }))
            .collect(),
    )
}

#[test]
fn build_ups_match_the_goldens() {
    let (c, t) = ct();
    let town = town();
    let mut check = Check::new();
    check.draft("buildup.town", town);
    let centre = town.open.as_ref().unwrap().centre.as_ref().unwrap()[0]
        .poly
        .clone();
    let in_c = |r: usize| {
        town.roads[r]
            .points
            .iter()
            .filter(|&&[x, z]| inside(&centre, x, z))
            .count()
    };
    let plain_road = *streets_of(town, 0.0)
        .iter()
        .find(|&&i| in_c(i) == 0)
        .unwrap();
    check.value("buildup.plainRoad", json!(plain_road));
    let plain = bare(town, plain_road);
    let mut by_centre = streets_of(town, 0.0);
    by_centre.sort_by_key(|&i| std::cmp::Reverse(in_c(i)));
    let high_road = by_centre[0];
    check.value("buildup.highRoad", json!(high_road));
    let high = bare(town, high_road);
    let up = |d: &NeighbourhoodDraft, road: usize, mode: BuildMode, seed: f64| {
        build_up(d, t, c, BuildUpOp { road, mode, seed })
    };
    for (mode, name, seed) in [
        (BuildMode::Both, "both", 7.0),
        (BuildMode::Both, "both", 8.0),
        (BuildMode::Homes, "homes", 9.0),
        (BuildMode::Both, "both", 9.0),
        (BuildMode::Buildings, "buildings", 9.0),
        (BuildMode::Both, "both", 2.0),
    ] {
        check.edit(
            &format!("buildup.plain.{name}.{seed}"),
            &up(&plain, plain_road, mode, seed),
        );
    }
    // The same build-up twice gives the same buildings; the draft it was made on is untouched.
    let a = made_of(&up(&plain, plain_road, BuildMode::Both, 7.0));
    assert_eq!(made_of(&up(&plain, plain_road, BuildMode::Both, 7.0)), a);
    let fresh = &a.slots[plain.slots.len()..];
    let buildings: Vec<usize> = fresh
        .iter()
        .filter(|s| is_town_building(s))
        .map(|s| s.index as usize)
        .collect();
    assert!(buildings.len() > 1);
    let entries = entries_of(&a, t);
    for e in &entries[plain.slots.len()..] {
        assert_eq!(e.road, plain_road as i64);
    }
    assert_eq!(buildings_on(&a, t, plain_road), buildings);
    check.edit("buildup.high", &up(&high, high_road, BuildMode::Both, 3.0));
    // A village's street gets a village's kinds and homes.
    let areas = &town.open.as_ref().unwrap().areas;
    let area = (1..areas.len())
        .find(|&a| !streets_of(town, a as f64).is_empty())
        .unwrap();
    let vroad = streets_of(town, area as f64)[0];
    check.value(
        "buildup.village",
        json!({ "area": area, "road": vroad, "areaOfRoad": area_of_road(town, vroad) }),
    );
    check.edit(
        "buildup.villageUp",
        &up(&bare(town, vroad), vroad, BuildMode::Both, 5.0),
    );
    // A country road out of every town and village is not built up, and says why.
    let croad = (0..town.roads.len())
        .find(|&i| {
            town.roads[i].kind == Some(RoadKind::Country)
                && town.roads[i].bridge.is_none()
                && area_of_road(town, i) < 0
        })
        .unwrap();
    let ce = up(town, croad, BuildMode::Both, 1.0);
    assert!(
        ce.as_ref()
            .unwrap_err()
            .contains("country road out of the town and its villages")
    );
    check.edit("buildup.country", &ce);
    let mut avenue = town.clone();
    avenue.roads[croad].kind = Some(RoadKind::Avenue);
    let ae = up(&avenue, croad, BuildMode::Both, 1.0);
    assert!(
        ae.as_ref()
            .unwrap_err()
            .contains("is an avenue out of the town and its villages")
    );
    check.edit("buildup.avenue", &ae);
    // Undo gives the draft back.
    let mut history = TownHistory::new(std::sync::Arc::new(plain.clone()));
    history.push(std::sync::Arc::new(made_of(&up(
        &plain,
        plain_road,
        BuildMode::Both,
        2.0,
    ))));
    assert_eq!(*history.undo().unwrap(), plain);
    // A street is built up until it is full, then refused with why; its buildings cleared.
    let mut d = plain.clone();
    let mut refused = String::new();
    let mut k = 0;
    while k < 12 && refused.is_empty() {
        let e = up(&d, plain_road, BuildMode::Both, 100.0 + k as f64);
        check.edit(&format!("buildup.full.{k}"), &e);
        match e {
            Err(why) => refused = why,
            Ok(m) => d = m.draft,
        }
        k += 1;
    }
    assert_eq!(
        refused,
        format!(
            "nothing more fits along {}",
            plain.roads[plain_road].name.as_ref().unwrap()
        )
    );
    let on = buildings_on(&d, t, plain_road);
    check.value("buildup.on", json!(on));
    let cl = clear_buildings(&d, t, plain_road);
    check.edit("buildup.clear", &cl);
    let cd = made_of(&cl);
    assert_eq!(buildings_on(&cd, t, plain_road), Vec::<usize>::new());
    check.edit("buildup.clearAgain", &clear_buildings(&cd, t, plain_road));

    // A civic place is offered until the town has it, then refused; put down by hand, it is a lot of its own.
    let civic_lot = |d: &NeighbourhoodDraft, a: f64, civic: i64| {
        d.slots
            .iter()
            .position(|s| s.area.unwrap_or(0.0) == a && civic_of_lot(Some(s)) == civic)
    };
    let church = civic_lot(town, 0.0, 1).unwrap();
    let without = remove_lots(town, &BTreeSet::from([church]));
    check.value("buildup.offered", offered_json(&civic_offered(&without, 0)));
    let door = town
        .open
        .as_ref()
        .unwrap()
        .places
        .as_ref()
        .unwrap()
        .iter()
        .find(|p| p.plot == church as f64)
        .unwrap();
    let near = RoadIndex::new(&without.roads)
        .nearest(door.x, door.z, Some(60.0))
        .unwrap();
    let mut put: Option<NeighbourhoodDraft> = None;
    let mut tries = Vec::new();
    let mut s = near.s.floor() - 10.0;
    while s <= near.s + 10.0 && put.is_none() {
        for side in [1i8, -1] {
            let e = add_civic(
                &without,
                t,
                c,
                CivicOp {
                    civic: 1,
                    road: near.road,
                    s,
                    side,
                    seed: 4.0,
                },
            );
            tries.push(match &e {
                Err(why) => json!(why),
                Ok(_) => json!("put"),
            });
            if e.is_ok() {
                check.edit("buildup.church", &e);
                put = Some(made_of(&e));
                break;
            }
        }
        s += 1.0;
    }
    check.value("buildup.churchTries", Value::Array(tries));
    let put = put.unwrap();
    let again = add_civic(
        &put,
        t,
        c,
        CivicOp {
            civic: 1,
            road: streets_of(&put, 0.0)[0],
            s: 40.0,
            side: 1,
            seed: 1.0,
        },
    );
    assert!(again.as_ref().unwrap_err().contains("has a church already"));
    check.edit("buildup.churchAgain", &again);
    let idx = |label: &str| CIVIC.iter().position(|c| c.label == label).unwrap();
    let (police, bank) = (idx("Police station"), idx("Bank"));
    check.edit(
        "buildup.hadBank",
        &swap_civic(
            town,
            t,
            c,
            civic_lot(town, 0.0, police as i64).unwrap(),
            bank,
            1.0,
        ),
    );
    let no_bank = remove_lots(
        town,
        &BTreeSet::from([civic_lot(town, 0.0, bank as i64).unwrap()]),
    );
    check.edit(
        "buildup.bank",
        &swap_civic(
            &no_bank,
            t,
            c,
            civic_lot(&no_bank, 0.0, police as i64).unwrap(),
            bank,
            1.0,
        ),
    );
    let probs = |d: &NeighbourhoodDraft| {
        let p = super::super::checked::edited_problems(d, t, c);
        json!({ "hard": p.hard, "soft": p.soft })
    };
    check.value("buildup.problems", probs(town));
    let dd = made_of(&up(&plain, plain_road, BuildMode::Both, 7.0));
    let hu = up(&bare(&dd, high_road), high_road, BuildMode::Both, 7.0);
    check.edit("buildup.highUp", &hu);
    check.value("buildup.problemsUp", probs(&made_of(&hu)));

    // A street drawn with the town buildings along it is one edit.
    let mut found: Option<(usize, NeighbourhoodDraft, Vec<crate::roads::Pt>, Edited)> = None;
    for road in streets_of(town, 0.0) {
        let r = &town.roads[road];
        if r.ends != [RoadEnd::Join, RoadEnd::Join] {
            continue;
        }
        let Ok(e) = remove_road(town, t, road as i64) else {
            continue;
        };
        let pts = r.points.clone();
        for points in [
            pts.clone(),
            vec![pts[0], pts[pts.len() / 2], pts[pts.len() - 1]],
        ] {
            let drawn = draw_street(
                &e.draft,
                t,
                c,
                &StreetStroke {
                    points: points.clone(),
                    kind: RoadKind::Street,
                    asked: false,
                    oneway: None,
                    clear: true,
                    fill: false,
                    seed: 6.0,
                },
            );
            if drawn.is_ok() {
                found = Some((road, e.draft.clone(), points, drawn));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let (road, gone, points, drawn) = found.unwrap();
    check.value("buildup.redrawRoad", json!(road));
    check.edit("buildup.removed", &Ok(Made::of(gone.clone(), Vec::new())));
    check.edit("buildup.drawn", &drawn);
    let along = built_along(&gone, drawn.clone(), t, c, BuildMode::Both, 6.0);
    check.edit("buildup.builtAlong", &along);
    assert_eq!(built_along(&gone, drawn, t, c, BuildMode::Both, 6.0), along);
    check.edit(
        "buildup.drawnFilled",
        &draw_street(
            &gone,
            t,
            c,
            &StreetStroke {
                points,
                kind: RoadKind::Street,
                asked: false,
                oneway: None,
                clear: true,
                fill: true,
                seed: 6.0,
            },
        ),
    );
    check.done();
}
