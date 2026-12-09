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
type Sites = (Vec<([f64; 2], Option<String>)>, Vec<[f64; 2]>);

fn sites(d: &NeighbourhoodDraft, swap: bool) -> Sites {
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
        Ok(g) => {
            json!({ "roads": g.roads, "others": g.others, "lots": g.lots, "parking": g.parking })
        }
        Err(e) => json!({ "refused": e }),
    }
}

#[test]
fn village_edits_match_the_goldens() {
    let (c, t) = ct();
    let mut check = Check::new();
    let big = plan_of(
        "country",
        11.0,
        &PartialWorldOptions {
            town: Some(TownSize::Village),
            villages: Some(Villages::None),
            size: Some(LandSize::Large),
            ..Default::default()
        },
    );
    check.draft("villages.big", &big);
    assert_eq!(big.width, 960.0);
    let t0 = std::time::Instant::now();
    let (all, ok) = sites(&big, false);
    let each = t0.elapsed().as_secs_f64() * 1000.0 / all.len() as f64;
    println!(
        "can_place_village: {each:.3} ms a site ({} sites)",
        all.len()
    );
    // (The ghost's test is cheap enough for every pointer move; the land's cells are kept per thread.)
    assert!(each < 5.0, "{each} ms");
    check.value("villages.sites", whys(&all));
    let at = ok[0];
    let placed = place_village(
        &big,
        t,
        c,
        VillageAt {
            x: at[0],
            z: at[1],
            swap: false,
            seed: 5.0,
        },
    );
    check.edit("villages.placed", &placed);
    assert_eq!(
        place_village(
            &big,
            t,
            c,
            VillageAt {
                x: at[0],
                z: at[1],
                swap: false,
                seed: 5.0
            }
        ),
        placed
    );
    check.edit(
        "villages.other",
        &place_village(
            &big,
            t,
            c,
            VillageAt {
                x: at[0],
                z: at[1],
                swap: false,
                seed: 6.0,
            },
        ),
    );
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
        for (ux, uz) in [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
            (1.0, -1.0),
            (-1.0, -1.0),
        ] {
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
    let ms = edit_settle(
        &moved.as_ref().unwrap().draft,
        None,
        Some(&[d0.clone(), moved.as_ref().unwrap().draft.clone()]),
    );
    check.value("villages.movedRefused", refused_json(&ms.refused));
    // A home on the village's road.
    let road = d0
        .roads
        .iter()
        .position(|r| {
            r.kind == Some(RoadKind::Country)
                && r.name
                    .as_ref()
                    .is_some_and(|n| n.starts_with(&format!("{name} ")))
        })
        .unwrap();
    let ls = crate::roads::lengths(&d0.roads[road].points);
    let mut home_at = -1.0;
    let mut s = 20.0;
    while s < ls[ls.len() - 1] - 20.0 && home_at < 0.0 {
        for side in [1i8, -1] {
            let e = add_lot(
                &d0,
                t,
                c,
                super::super::ground::RoadSpot {
                    road: road as i64,
                    s,
                    side,
                },
                &LotChoice::House {
                    size: LotSize::Medium,
                    garden: None,
                },
                9.0,
            );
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
    let coast = plan_of(
        "coast",
        5.0,
        &PartialWorldOptions {
            town: Some(TownSize::Village),
            villages: Some(Villages::Few),
            size: Some(LandSize::Large),
            ..Default::default()
        },
    );
    check.draft("villages.coast", &coast);
    let n = coast.open.as_ref().unwrap().areas.len();
    check.value(
        "villages.coastGoes",
        Value::Array(
            (0..n)
                .map(|i| {
                    if i == 0 {
                        Value::Null
                    } else {
                        goes_json(&village_goes(&coast, t, i as i64))
                    }
                })
                .collect(),
        ),
    );
    let order: Vec<usize> = (1..n - 1).chain(std::iter::once(n - 1)).collect();
    let k = *order
        .iter()
        .find(|&&i| village_goes(&coast, t, i as i64).is_ok())
        .unwrap();
    check.value("villages.coastK", json!(k));
    check.edit(
        "villages.coastRemoved",
        &remove_village(&coast, t, k as i64),
    );
    let (call, _) = sites(&coast, false);
    check.value("villages.coastSites", whys(&call));
    let first = coast.open.as_ref().unwrap().areas[0].name.clone();
    let near = call
        .iter()
        .find(|s| {
            s.1.as_ref().is_some_and(|w| {
                w.contains(&format!("of {first}")) || w.contains(&format!("{first}'s"))
            })
        })
        .unwrap();
    let wet = all
        .iter()
        .find(|s| s.1.as_ref().is_some_and(|w| w.contains("water")))
        .unwrap();
    let np = place_village(
        &coast,
        t,
        c,
        VillageAt {
            x: near.0[0],
            z: near.0[1],
            swap: false,
            seed: 1.0,
        },
    );
    assert_eq!(np.as_ref().err(), near.1.as_ref());
    check.edit("villages.nearPlaced", &np);
    check.edit(
        "villages.wetPlaced",
        &place_village(
            &big,
            t,
            c,
            VillageAt {
                x: wet.0[0],
                z: wet.0[1],
                swap: false,
                seed: 1.0,
            },
        ),
    );
    // Across a painted river.
    for (across, label) in [(30.0, "river30"), (50.0, "river50")] {
        let options = PartialWorldOptions {
            town: Some(TownSize::Village),
            villages: Some(Villages::None),
            size: Some(LandSize::Large),
            ..Default::default()
        };
        let land = land_job("country", 11.0, &options);
        let site = land.open.as_ref().unwrap().plan.as_ref().unwrap().site;
        let z0 = if site[1] > land.depth / 2.0 {
            site[1] - 180.0
        } else {
            site[1] + 180.0
        };
        let mut shaped = land.open.as_ref().unwrap().land.clone().unwrap();
        shaped.edited = true;
        let cols = shaped.cols as usize;
        for j in 0..shaped.rows as usize {
            for i in 0..cols {
                if (j as f64 * 2.0 - z0 + 3.0 * client_base::pmath::sin(i as f64 / 4.0)).abs()
                    >= across / 2.0
                {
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
        let e = place_village(
            &base,
            t,
            c,
            VillageAt {
                x: at2[0],
                z: at2[1],
                swap: false,
                seed: 3.0,
            },
        );
        check.edit(&format!("villages.{label}.placed"), &e);
        let e = e.unwrap().draft;
        let v = e.open.as_ref().unwrap().areas.len() - 1;
        check.edit(
            &format!("villages.{label}.removed"),
            &remove_village(&e, t, v as i64),
        );
    }
    let small = plan_of(
        "country",
        21.0,
        &PartialWorldOptions {
            town: Some(TownSize::Village),
            villages: Some(Villages::Few),
            size: Some(LandSize::Small),
            ..Default::default()
        },
    );
    let (sall, sok) = sites(&small, false);
    assert!(sok.is_empty());
    check.value("villages.smallSites", whys(&sall));
    for swap in [false, true] {
        check.edit(
            &format!("villages.small.{swap}"),
            &place_village(
                &small,
                t,
                c,
                VillageAt {
                    x: small.width / 2.0,
                    z: small.depth / 2.0,
                    swap,
                    seed: 2.0,
                },
            ),
        );
    }
    check.done();
}

// ---- the long lane (see the TS's `longLane`) ----

use super::super::ground::{entries_of, entry_of};
use super::super::lots::remove_lots;
use crate::roads::{COURT, Pt, RoadIndex, evenly, left_of, lengths, nearest, point_at};
use crate::town_types::{PlotSlot, plot_rect};
use client_base::protocol_town::{RoadEnd, RoadPlan};
use std::collections::BTreeSet;

struct Lane {
    coast: NeighbourhoodDraft,
    k: usize,
    d0: NeighbourhoodDraft,
    home: PlotSlot,
}

fn coast3() -> &'static NeighbourhoodDraft {
    static C: OnceLock<NeighbourhoodDraft> = OnceLock::new();
    C.get_or_init(|| {
        plan_of(
            "coast",
            3.0,
            &PartialWorldOptions {
                town: Some(TownSize::Village),
                villages: Some(Villages::Few),
                size: Some(LandSize::Large),
                ..Default::default()
            },
        )
    })
}

fn long_lane(k: usize) -> Lane {
    let t = templates();
    let coast = coast3().clone();
    let rects: Vec<crate::town_types::Rect> = coast.slots.iter().map(|s| plot_rect(t, s)).collect();
    let index = RoadIndex::new(&coast.roads);
    let bounds = |poly: &[Pt]| {
        let f = |i: usize, m: fn(f64, f64) -> f64, z: f64| poly.iter().fold(z, |a, p| m(a, p[i]));
        [
            f(0, f64::min, f64::INFINITY),
            f(1, f64::min, f64::INFINITY),
            f(0, f64::max, f64::NEG_INFINITY),
            f(1, f64::max, f64::NEG_INFINITY),
        ]
    };
    let buildings: Vec<[f64; 4]> = coast
        .open
        .as_ref()
        .unwrap()
        .car_parks
        .iter()
        .flatten()
        .map(|p| bounds(&p.poly))
        .collect();
    let free = |a: Pt, b: Pt| {
        evenly(&[a, b], 2.0).iter().all(|&[x, z]| {
            let d = (x - a[0]).hypot(z - a[1]);
            let m = if d < 20.0 { 2.0 } else { 6.0 };
            if rects
                .iter()
                .any(|r| x > r.x - m && x < r.x + r.w + m && z > r.z - m && z < r.z + r.d + m)
            {
                return false;
            }
            if buildings
                .iter()
                .any(|&[x0, z0, x1, z1]| x > x0 - m && x < x1 + m && z > z0 - m && z < z1 + m)
            {
                return false;
            }
            if d > 10.0 && index.nearest(x, z, Some(10.0)).is_some() {
                return false;
            }
            x > 30.0 && z > 30.0 && x < coast.width - 30.0 && z < coast.depth - 30.0
        })
    };
    let before = entries_of(&coast, t);
    let mut found: Option<(f64, Pt, Pt, NeighbourhoodDraft)> = None;
    'roads: for r in &coast.roads {
        let Some(area) = r.area else { continue };
        if area == k as f64 || matches!(r.kind, Some(RoadKind::Trail) | Some(RoadKind::Country)) {
            continue;
        }
        let ls = lengths(&r.points);
        let mut s = 30.0;
        while s < ls[ls.len() - 1] - 30.0 {
            let pa = point_at(&r.points, s, &ls);
            let n = left_of(pa.t);
            for side in [1.0, -1.0] {
                let m = [pa.p[0] + n[0] * side * 70.0, pa.p[1] + n[1] * side * 70.0];
                if !free(pa.p, m) {
                    continue;
                }
                let (mut to, mut best) = ([0.0, 0.0], f64::INFINITY);
                for o in coast
                    .roads
                    .iter()
                    .filter(|q| q.area == Some(k as f64) && q.kind != Some(RoadKind::Trail))
                {
                    let at = nearest(&o.points, m[0], m[1], None);
                    if at.dist < best {
                        to = point_at(&o.points, at.s, &lengths(&o.points)).p;
                        best = at.dist;
                    }
                }
                let blank = super::super::streets::blank_road();
                let lane = RoadPlan {
                    points: evenly(&[pa.p, m], 4.0),
                    width: 7.0,
                    ends: [RoadEnd::Join, RoadEnd::Join],
                    kind: Some(RoadKind::Lane),
                    name: Some("Test Lane".into()),
                    area: Some(area),
                    ..blank.clone()
                };
                let road = RoadPlan {
                    points: evenly(&[m, to], 4.0),
                    width: 7.0,
                    ends: [RoadEnd::Join, RoadEnd::Join],
                    kind: Some(RoadKind::Country),
                    name: Some("Test Road".into()),
                    ..blank
                };
                let mut laid = coast.clone();
                laid.roads.push(lane);
                laid.roads.push(road);
                let moved: BTreeSet<usize> = entries_of(&laid, t)
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| e.road != before[*i].road)
                    .map(|(i, _)| i)
                    .collect();
                found = Some((area, pa.p, m, remove_lots(&laid, &moved)));
                break 'roads;
            }
            s += 6.0;
        }
    }
    let (area, a, m, d0) = found.expect("no open land beside a street of another area");
    let u = [(m[0] - a[0]) / 70.0, (m[1] - a[1]) / 70.0];
    let n = left_of(u);
    let house = coast
        .slots
        .iter()
        .find(|s| s.kind == crate::town_types::SlotKind::House)
        .unwrap();
    let lanes = d0.roads.len() as i64 - 2;
    let mut home: Option<PlotSlot> = None;
    for side in [1.0, -1.0] {
        for facing in [0u8, 1, 2, 3] {
            if home.is_some() {
                break;
            }
            let f = crate::town_types::Facing::try_from(facing).unwrap();
            let r0 = plot_rect(
                t,
                &PlotSlot {
                    facing: f,
                    ..house.clone()
                },
            );
            let off = 8.0 + r0.w.max(r0.d) / 2.0;
            let c = [
                a[0] + u[0] * 62.0 + n[0] * side * off,
                a[1] + u[1] * 62.0 + n[1] * side * off,
            ];
            let s1 = PlotSlot {
                facing: f,
                x: client_base::js::round(house.x + c[0] - (r0.x + r0.w / 2.0)),
                z: client_base::js::round(house.z + c[1] - (r0.z + r0.d / 2.0)),
                ..house.clone()
            };
            if entry_of(&d0, t, &s1).road == lanes {
                home = Some(PlotSlot {
                    index: d0.slots.len() as f64,
                    name: "Test House".into(),
                    area: Some(area),
                    ..s1
                });
            }
        }
    }
    Lane {
        coast,
        k,
        d0,
        home: home.expect("no home fits on the lane"),
    }
}

/// How far road `r` reaches past the last other road of `roads` meeting it, at its dead end (0: none).
fn stub_of(roads: &[RoadPlan], r: &RoadPlan) -> f64 {
    let Some(e) = r.ends.iter().position(|&x| x == RoadEnd::Dead) else {
        return 0.0;
    };
    let ls = lengths(&r.points);
    let l = ls[ls.len() - 1];
    let mut last = if r.ends[1 - e] == RoadEnd::Join {
        0.0
    } else {
        f64::NEG_INFINITY
    };
    for o in roads {
        if o == r {
            continue;
        }
        for [x, z] in [o.points[0], o.points[o.points.len() - 1]] {
            let at = nearest(&r.points, x, z, Some(&ls));
            if at.dist <= o.width.max(r.width) / 2.0 + 1.0 {
                last = last.max(if e == 1 { at.s } else { l - at.s });
            }
        }
    }
    l - last.max(0.0)
}

fn going(d: &NeighbourhoodDraft) -> usize {
    let n = d.open.as_ref().unwrap().areas.len();
    (1..n - 1)
        .chain(std::iter::once(n - 1))
        .find(|&i| village_goes(d, templates(), i as i64).is_ok())
        .expect("no village may go")
}

fn hard_new(d: &NeighbourhoodDraft, base: &NeighbourhoodDraft) -> Vec<String> {
    let (c, t) = ct();
    let had: BTreeSet<String> = super::super::checked::edited_problems(base, t, c)
        .hard
        .into_iter()
        .collect();
    super::super::checked::edited_problems(d, t, c)
        .hard
        .into_iter()
        .filter(|h| !had.contains(h))
        .collect()
}

#[test]
fn a_village_removed_another_villages_street_left_a_long_dead_end_is_cut_back_to_a_court() {
    let t = templates();
    let Lane { coast, k, d0, home } = long_lane(going(coast3()));
    let e = remove_village(&d0, t, k as i64).unwrap();
    let left = e
        .draft
        .roads
        .iter()
        .find(|r| r.name.as_deref() == Some("Test Lane"))
        .unwrap();
    assert!(
        !e.draft
            .roads
            .iter()
            .any(|r| r.name.as_deref() == Some("Test Road"))
    );
    assert_eq!(left.ends, [RoadEnd::Join, RoadEnd::Dead]);
    assert!(*lengths(&left.points).last().unwrap() <= COURT + 0.5);
    let name = &coast.open.as_ref().unwrap().areas[k].name;
    assert!(e.notes.unwrap_or_default().contains(&format!(
        "Test Lane is cut back to a dead end where {name} was"
    )));
    assert_eq!(hard_new(&e.draft, &d0), Vec::<String>::new());
    let mut with = d0.clone();
    with.slots.push(home);
    assert_eq!(
        remove_village(&with, t, k as i64).err(),
        Some(format!(
            "without {name}, Test Lane would end 70 m past the last road it meets, with homes on it past a dead end's {} m",
            client_base::js::number_to_string(COURT)
        ))
    );
}

#[test]
fn a_village_moved_another_villages_street_left_a_long_dead_end_is_cut_back_to_a_court() {
    let t = templates();
    let mut found = None;
    let n = coast3().open.as_ref().unwrap().areas.len();
    'all: for k in 1..n {
        let raw = long_lane(k);
        let spots = entries_of(&raw.d0, t);
        let gone: BTreeSet<usize> = raw
            .d0
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                s.area.unwrap_or(0.0) == k as f64
                    && spots[*i].road >= 0
                    && raw.d0.roads[spots[*i].road as usize].kind == Some(RoadKind::Country)
            })
            .map(|(_, s)| s.index as usize)
            .collect();
        let d0 = remove_lots(&raw.d0, &gone);
        let home = PlotSlot {
            index: d0.slots.len() as f64,
            ..raw.home.clone()
        };
        let lane = Lane {
            coast: raw.coast,
            k,
            d0,
            home,
        };
        for step in [6.0, 8.0, 10.0, 12.0, 14.0] {
            for (ux, uz) in [
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (1.0, -1.0),
                (-1.0, -1.0),
            ] {
                let shift = (ux * step * 10.0, uz * step * 10.0);
                if can_move_village(&lane.d0, t, k as i64, shift.0, shift.1).is_err() {
                    continue;
                }
                if let Ok(e) = move_village(&lane.d0, t, k as i64, shift.0, shift.1) {
                    found = Some((lane, shift, e));
                    break 'all;
                }
            }
        }
    }
    let (Lane { coast, k, d0, home }, shift, e) = found.expect("no village moves");
    let name = &coast.open.as_ref().unwrap().areas[k].name;
    assert!(
        !e.draft
            .roads
            .iter()
            .any(|r| r.name.as_deref() == Some("Test Road"))
    );
    let lane = e
        .draft
        .roads
        .iter()
        .find(|r| r.name.as_deref() == Some("Test Lane"))
        .unwrap();
    assert!(stub_of(&e.draft.roads, lane) <= COURT + 0.5);
    assert!(
        lane.ends[1] == RoadEnd::Join
            || e.notes.clone().unwrap_or_default().contains(&format!(
                "Test Lane is cut back to a dead end where {name} was"
            ))
    );
    assert_eq!(
        hard_new(&e.draft, &d0)
            .into_iter()
            .filter(|h| h.contains("Test Lane"))
            .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
    if lane.ends[1] == RoadEnd::Dead {
        let mut with = d0.clone();
        with.slots.push(home);
        assert_eq!(
            move_village(&with, t, k as i64, shift.0, shift.1).err(),
            Some(format!(
                "with {name} moved, Test Lane would end 70 m past the last road it meets, with homes on it past a dead end's {} m",
                client_base::js::number_to_string(COURT)
            ))
        );
    }
}
