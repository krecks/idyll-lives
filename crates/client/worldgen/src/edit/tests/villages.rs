//! editVillages.slow.test.ts's flows held to the TS's (g08.ts): a village placed, moved, removed; a generated
//! village removed; villages across painted rivers; a small land with no room for one.
#![cfg(feature = "slow-tests")]

use serde_json::{Value, json};

use super::super::lots::{LotChoice, add_lot};
use super::super::streets::remove_road;
use super::super::villages::*;
use super::*;
use crate::town_types::LotSize;
use client_base::protocol_town::{LandSize, RoadKind};

fn rect_json(r: &Result<crate::town_types::Rect, String>) -> Value {
    match r {
        Ok(r) => json!({ "x": r.x, "z": r.z, "w": r.w, "d": r.d }),
        Err(e) => json!({ "refused": e }),
    }
}

/// Every site of a 20 m grid: why a village may not go round it (None: it may), and those it may, nearest the middle first.
fn sites(d: &NeighbourhoodDraft, swap: bool) -> (Vec<([f64; 2], Option<String>)>, Vec<[f64; 2]>) {
    let t = templates();
    let mut all = Vec::new();
    let mut z = 60.0;
    while z < d.depth - 60.0 {
        let mut x = 60.0;
        while x < d.width - 60.0 {
            all.push(([x, z], can_place_village(d, t, x, z, swap).err()));
            x += 20.0;
        }
        z += 20.0;
    }
    let mid = [d.width / 2.0, d.depth / 2.0];
    let mut ok: Vec<[f64; 2]> = all.iter().filter(|s| s.1.is_none()).map(|s| s.0).collect();
    ok.sort_by(|a, b| {
        let da = client_base::pmath::hypot(a[0] - mid[0], a[1] - mid[1]);
        let db = client_base::pmath::hypot(b[0] - mid[0], b[1] - mid[1]);
        da.partial_cmp(&db).unwrap()
    });
    (all, ok)
}

fn whys(all: &[([f64; 2], Option<String>)]) -> Value {
    Value::Array(all.iter().map(|s| json!(s.1)).collect())
}

fn goes_json(g: &Result<VillageGoes, String>) -> Value {
    match g {
        Ok(g) => json!({ "roads": g.roads, "others": g.others, "lots": g.lots, "parking": g.parking }),
        Err(e) => json!({ "refused": e }),
    }
}

#[test]
fn village_edits_are_the_tss() {
    let (c, t) = ct();
    let mut check = Check::new();
    let big = plan_of("country", 11.0, &PartialWorldOptions { town: Some(TownSize::Village), villages: Some(Villages::None), size: Some(LandSize::Large), ..Default::default() });
    check.draft("villages.big", &big);
    assert_eq!(big.width, 960.0);
    let (all, ok) = sites(&big, false);
    check.value("villages.sites", whys(&all));
    let at = ok[0];
    let placed = place_village(&big, t, c, VillageAt { x: at[0], z: at[1], swap: false, seed: 5.0 });
    check.edit("villages.placed", &placed);
    assert_eq!(place_village(&big, t, c, VillageAt { x: at[0], z: at[1], swap: false, seed: 5.0 }), placed);
    check.edit("villages.other", &place_village(&big, t, c, VillageAt { x: at[0], z: at[1], swap: false, seed: 6.0 }));
    let placed = placed.unwrap();
    assert!(placed.notes.is_none());
    let d0 = placed.draft.clone();
    let a = d0.open.as_ref().unwrap().areas.len() - 1;
    let name = d0.open.as_ref().unwrap().areas[a].name.clone();
    let settled = edit_settle(&d0, None, Some(&[big.clone(), d0.clone()]));
    check.draft("villages.settled", &settled.draft);
    check.value("villages.settledRefused", refused_json(&settled.refused));
    let mut shift: Option<(f64, f64)> = None;
    let mut tries = Vec::new();
    for k in [6.0, 8.0, 10.0, 12.0, 14.0] {
        for (ux, uz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            if shift.is_some() {
                continue;
            }
            let (dx, dz) = (ux * k * 10.0, uz * k * 10.0);
            let cm = can_move_village(&d0, t, a as i64, dx, dz);
            tries.push(rect_json(&cm));
            if cm.is_ok() {
                shift = Some((dx, dz));
            }
        }
    }
    check.value("villages.moveTries", Value::Array(tries));
    let (dx, dz) = shift.unwrap();
    let moved = move_village(&d0, t, a as i64, dx, dz);
    check.edit("villages.moved", &moved);
    let ms = edit_settle(&moved.as_ref().unwrap().draft, None, Some(&[d0.clone(), moved.as_ref().unwrap().draft.clone()]));
    check.value("villages.movedRefused", refused_json(&ms.refused));
    // A home on the village's road.
    let road = d0.roads.iter().position(|r| r.kind == Some(RoadKind::Country) && r.name.as_ref().is_some_and(|n| n.starts_with(&format!("{name} ")))).unwrap();
    let ls = crate::roads::lengths(&d0.roads[road].points);
    let mut home_at = -1.0;
    let mut s = 20.0;
    while s < ls[ls.len() - 1] - 20.0 && home_at < 0.0 {
        for side in [1i8, -1] {
            let e = add_lot(&d0, t, c, super::super::ground::RoadSpot { road: road as i64, s, side }, &LotChoice::House { size: LotSize::Medium, garden: None }, 9.0);
            let Ok(e) = e else { continue };
            let m = move_village(&e.draft, t, a as i64, dx, dz);
            if m.as_ref().err().is_some_and(|w| w == "a lot stands there") {
                continue;
            }
            home_at = s * 10.0 + if side > 0 { 1.0 } else { 0.0 };
            check.edit("villages.withHome", &Ok(e));
            check.edit("villages.withHomeMoved", &m);
            break;
        }
        s += 6.0;
    }
    check.value("villages.homeAt", json!(home_at));
    check.value("villages.goes", goes_json(&village_goes(&d0, t, a as i64)));
    let removed = remove_village(&d0, t, a as i64);
    check.edit("villages.removed", &removed);
    let r = removed.unwrap().draft;
    assert_eq!(r.roads, big.roads);
    assert_eq!(r.slots, big.slots);
    check.edit("villages.removeMain", &remove_village(&big, t, 0));
    check.edit("villages.moveMain", &move_village(&big, t, 0, 100.0, 0.0));
    check.edit("villages.roadRemoved", &remove_road(&d0, t, road as i64));
    // A generated village removed.
    let coast = plan_of("coast", 5.0, &PartialWorldOptions { town: Some(TownSize::Village), villages: Some(Villages::Few), size: Some(LandSize::Large), ..Default::default() });
    check.draft("villages.coast", &coast);
    let n = coast.open.as_ref().unwrap().areas.len();
    check.value("villages.coastGoes", Value::Array((0..n).map(|i| if i == 0 { Value::Null } else { goes_json(&village_goes(&coast, t, i as i64)) }).collect()));
    let order: Vec<usize> = (1..n - 1).chain(std::iter::once(n - 1)).collect();
    let k = *order.iter().find(|&&i| village_goes(&coast, t, i as i64).is_ok()).unwrap();
    check.value("villages.coastK", json!(k));
    check.edit("villages.coastRemoved", &remove_village(&coast, t, k as i64));
    let (call, _) = sites(&coast, false);
    check.value("villages.coastSites", whys(&call));
    let first = coast.open.as_ref().unwrap().areas[0].name.clone();
    let near = call.iter().find(|s| s.1.as_ref().is_some_and(|w| w.contains(&format!("of {first}")) || w.contains(&format!("{first}'s")))).unwrap();
    let wet = all.iter().find(|s| s.1.as_ref().is_some_and(|w| w.contains("water"))).unwrap();
    let np = place_village(&coast, t, c, VillageAt { x: near.0[0], z: near.0[1], swap: false, seed: 1.0 });
    assert_eq!(np.as_ref().err(), near.1.as_ref());
    check.edit("villages.nearPlaced", &np);
    check.edit("villages.wetPlaced", &place_village(&big, t, c, VillageAt { x: wet.0[0], z: wet.0[1], swap: false, seed: 1.0 }));
    // Across a painted river.
    for (across, label) in [(30.0, "river30"), (50.0, "river50")] {
        let options = PartialWorldOptions { town: Some(TownSize::Village), villages: Some(Villages::None), size: Some(LandSize::Large), ..Default::default() };
        let land = land_job("country", 11.0, &options);
        let site = land.open.as_ref().unwrap().plan.as_ref().unwrap().site;
        let z0 = if site[1] > land.depth / 2.0 { site[1] - 180.0 } else { site[1] + 180.0 };
        let mut shaped = land.open.as_ref().unwrap().land.clone().unwrap();
        shaped.edited = true;
        let cols = shaped.cols as usize;
        for j in 0..shaped.rows as usize {
            for i in 0..cols {
                if (j as f64 * 2.0 - z0 + 3.0 * client_base::pmath::sin(i as f64 / 4.0)).abs() >= across / 2.0 {
                    continue;
                }
                let k = j * cols + i;
                shaped.h[k] = shaped.h[k].min(-150);
                shaped.wl[k] = -40;
            }
        }
        let mut l2 = land.clone();
        l2.open.as_mut().unwrap().land = Some(shaped);
        let town = town_job(&l2, 11.0, &options, false);
        let base = town.plan.unwrap();
        check.draft(&format!("villages.{label}.base"), &base);
        let far = |z: f64| (z < z0) != (site[1] < z0);
        let mut at2: Option<[f64; 2]> = None;
        let mut dd = 140.0;
        'scan: while dd < base.depth && at2.is_none() {
            let z = if site[1] < z0 { z0 + dd } else { z0 - dd };
            if !(60.0..=base.depth - 60.0).contains(&z) {
                break;
            }
            let mut x = 100.0;
            while x < base.width - 100.0 {
                if far(z) && can_place_village(&base, t, x, z, false).is_ok() {
                    at2 = Some([x, z]);
                    break 'scan;
                }
                x += 20.0;
            }
            dd += 20.0;
        }
        check.value(&format!("villages.{label}.at"), json!(at2));
        let at2 = at2.unwrap();
        let e = place_village(&base, t, c, VillageAt { x: at2[0], z: at2[1], swap: false, seed: 3.0 });
        check.edit(&format!("villages.{label}.placed"), &e);
        let e = e.unwrap().draft;
        let v = e.open.as_ref().unwrap().areas.len() - 1;
        check.edit(&format!("villages.{label}.removed"), &remove_village(&e, t, v as i64));
    }
    let small = plan_of("country", 21.0, &PartialWorldOptions { town: Some(TownSize::Village), villages: Some(Villages::Few), size: Some(LandSize::Small), ..Default::default() });
    let (sall, sok) = sites(&small, false);
    assert!(sok.is_empty());
    check.value("villages.smallSites", whys(&sall));
    for swap in [false, true] {
        check.edit(&format!("villages.small.{swap}"), &place_village(&small, t, c, VillageAt { x: small.width / 2.0, z: small.depth / 2.0, swap, seed: 2.0 }));
    }
    check.done();
}
