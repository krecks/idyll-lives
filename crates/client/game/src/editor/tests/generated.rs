//! `townEditor.test.ts`'s second half (the Problems list and picking, on a generated town: 9 cases) and
//! `townEditor.slow.test.ts` (a laid city blocks nothing, `slow-tests`): the hamlet of seed 4242 with a few villages.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use client_base::noise::mulberry32;
use client_base::protocol_town::{
    CarPark, ParkingBay, RoadEnd, RoadKind, RoadPlan, TownArea, TownPlace, TownSize, Villages,
    WorldZone,
};
use client_base::render_types::{GhostLotTone, GhostRoadTone, UseKind};
use client_worldgen::edit::ground::entries_of;
use client_worldgen::edit::lots::{LotChoice, LotWhat, add_lot, can_place, remove_lots_edit};
use client_worldgen::edit::streets::remove_road;
use client_worldgen::flats::{flats_in_id, flats_template};
use client_worldgen::household::random_household;
use client_worldgen::macro_::generate_world;
use client_worldgen::open_draft::{CentreOutline, OpenWorldDraft};
use client_worldgen::people::homes_of;
use client_worldgen::price::flat_price;
use client_worldgen::roads::{Pt, lengths};
use client_worldgen::shipped::{content, palettes, templates};
use client_worldgen::town::{AssembleOptions, assemble_town, homes_on, vacant_slots};
use client_worldgen::town_check::{
    Box4, CheckedArea, CheckedMeta, CheckedPlot, CheckedTown, town_problems,
};
use client_worldgen::town_types::{NeighbourhoodDraft, SlotKind, plot_rect};
use client_worldgen::uses::{pack_uses, use_grid};
use client_worldgen::world_options::PartialWorldOptions;
use serde_json::Value;

use super::super::ghosts::edit_ghosts;
use super::super::pick::{PickWhat, Picked, find, key_of, pick, spot_near};
use super::super::problems::{TownIssues, checked_town_of, town_issues};

fn hamlet() -> &'static NeighbourhoodDraft {
    static H: OnceLock<NeighbourhoodDraft> = OnceLock::new();
    H.get_or_init(|| {
        generate_world(
            content(),
            templates(),
            "country",
            4242.0,
            None,
            &mut |_| {},
            &PartialWorldOptions {
                town: Some(TownSize::Hamlet),
                villages: Some(Villages::Few),
                ..Default::default()
            },
            None,
        )
        .expect("a world")
    })
}

fn made(e: client_worldgen::edit::Edited) -> NeighbourhoodDraft {
    e.unwrap_or_else(|why| panic!("refused: {why}")).draft
}

fn careers() -> Vec<String> {
    content()
        .career_categories
        .iter()
        .map(|c| c.id.clone())
        .collect()
}

fn the_player() -> client_base::household_types::HouseholdDraft {
    let mut m = mulberry32(1.0);
    random_household(content(), palettes(), Some(2), &[], false, &mut || m.next())
}

fn file_of(draft: &NeighbourhoodDraft, home: usize) -> Value {
    let mut m = mulberry32(2.0);
    let text = assemble_town(
        content(),
        templates(),
        &NeighbourhoodDraft {
            households: vec![],
            ..draft.clone()
        },
        &the_player(),
        home,
        &AssembleOptions::default(),
        &mut || m.next(),
    )
    .expect("a town file");
    serde_json::from_str(&text).unwrap()
}

/// A town file as the checks read it (`CheckedTown`: the TS hands `townProblems` the parsed file itself).
fn checked_of_file(f: &Value) -> CheckedTown<'static> {
    let of = |v: &Value| -> Option<Vec<f64>> {
        v.as_array()
            .map(|a| a.iter().map(|x| x.as_f64().unwrap()).collect())
    };
    let de = |v: &Value| v.clone();
    CheckedTown {
        width: f["width"].as_f64().unwrap(),
        depth: f["depth"].as_f64().unwrap(),
        plots: f["plots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| CheckedPlot {
                x: p["x"].as_f64().unwrap(),
                z: p["z"].as_f64().unwrap(),
                w: p["w"].as_f64().unwrap(),
                d: p["d"].as_f64().unwrap(),
                public: p["public"].as_bool().unwrap(),
                area: p["area"].as_f64(),
                kind: p["kind"].as_str().map(String::from),
            })
            .collect(),
        walls: f["walls"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|w| [0, 1, 2, 3].map(|i| w[i].as_f64().unwrap()))
                .collect()
        }),
        exits: f["exits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                if e.is_array() {
                    [e[0].as_f64().unwrap(), e[1].as_f64().unwrap()]
                } else {
                    [e["x"].as_f64().unwrap(), e["z"].as_f64().unwrap()]
                }
            })
            .collect(),
        sims: f["sims"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["household"].as_f64().unwrap())
            .collect(),
        households: f["households"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["player"].as_bool().unwrap())
            .collect(),
        roads: serde_json::from_value::<Option<Vec<RoadPlan>>>(de(&f["roads"])).unwrap(),
        areas: serde_json::from_value::<Option<Vec<TownArea>>>(de(&f["areas"]))
            .unwrap()
            .map(|a| {
                a.into_iter()
                    .map(|a| CheckedArea {
                        name: a.name,
                        x: a.x,
                        z: a.z,
                        w: a.w,
                        d: a.d,
                    })
                    .collect()
            }),
        water: of(&f["terrain"]["water"]),
        land_wet: None,
        meta: CheckedMeta {
            roads: serde_json::from_value(de(&f["meta"]["roads"])).unwrap(),
            paths: f["meta"]["paths"].as_array().map(|a| {
                a.iter()
                    .map(|r| Box4 {
                        x: r["x"].as_f64().unwrap(),
                        z: r["z"].as_f64().unwrap(),
                        w: r["w"].as_f64().unwrap(),
                        d: r["d"].as_f64().unwrap(),
                    })
                    .collect()
            }),
            facing: of(&f["meta"]["facing"]),
            zones: serde_json::from_value::<Option<Vec<WorldZone>>>(de(&f["meta"]["zones"]))
                .unwrap()
                .map(|z| z.into_iter().map(|z| (z.kind, z.poly)).collect()),
            greens: serde_json::from_value(de(&f["meta"]["greens"])).unwrap(),
            places: serde_json::from_value::<Option<Vec<TownPlace>>>(de(&f["meta"]["places"]))
                .unwrap(),
            centre: serde_json::from_value::<Option<Vec<CentreOutline>>>(de(&f["meta"]["centre"]))
                .unwrap(),
            lot_looks: f["meta"]["lotLooks"]
                .as_object()
                .map(|m| m.keys().map(|k| k.parse().unwrap()).collect()),
        },
        parking: serde_json::from_value::<Option<Vec<ParkingBay>>>(de(&f["parking"])).unwrap(),
        car_parks: serde_json::from_value::<Option<Vec<CarPark>>>(de(&f["carParks"])).unwrap(),
    }
}

fn texts(v: &[super::super::problems::Issue]) -> Vec<String> {
    v.iter().map(|i| i.text.clone()).collect()
}

#[test]
fn a_drafts_checks_are_the_whole_town_files_nobody_living_there_yet() {
    let t = templates();
    let home = vacant_slots(hamlet())[0].index as usize;
    let file = file_of(hamlet(), home);
    let whole = town_problems(&checked_of_file(&file), None, false, &careers(), true);
    let quick = town_problems(&checked_town_of(hamlet(), t), None, false, &careers(), true);
    assert_eq!(quick, whole);
}

#[test]
fn a_drafts_painted_uses_never_go_into_its_town_file() {
    let (cols, rows) = use_grid(hamlet().width, hamlet().depth);
    let codes: Vec<f64> = (0..(cols * rows) as usize)
        .map(|k| (k % 6) as f64)
        .collect();
    let painted = pack_uses(&codes, cols, rows);
    let home = vacant_slots(hamlet())[0].index as usize;
    let with = NeighbourhoodDraft {
        open: Some(OpenWorldDraft {
            uses: Some(painted),
            ..hamlet().open.clone().unwrap()
        }),
        ..hamlet().clone()
    };
    assert_eq!(file_of(&with, home), file_of(hamlet(), home));
}

#[test]
fn step_2s_layout_no_lots_its_homes_zones_isnt_blocked_for_want_of_homes_a_town_with_none_is() {
    let (c, t) = (content(), templates());
    let (cols, rows) = use_grid(hamlet().width, hamlet().depth);
    let open = hamlet().open.clone().unwrap();
    let bare = NeighbourhoodDraft {
        slots: vec![],
        open: Some(OpenWorldDraft {
            pads: Default::default(),
            places: Some(vec![]),
            parking: vec![],
            car_parks: Some(vec![]),
            ..open
        }),
        ..hamlet().clone()
    };
    let layout = NeighbourhoodDraft {
        open: Some(OpenWorldDraft {
            uses: Some(pack_uses(&vec![0.0; (cols * rows) as usize], cols, rows)),
            ..bare.open.clone().unwrap()
        }),
        ..bare.clone()
    };
    let fewer = |i: &TownIssues| {
        texts(&i.blocking)
            .iter()
            .any(|x| x.to_lowercase().contains("fewer than two homes"))
    };
    assert!(!fewer(&town_issues(&layout, t, c, None)));
    assert!(fewer(&town_issues(&bare, t, c, None)));
    // (Nor does it list what only lots can mend: its villages' lots, the workplaces.)
    let all = |i: &TownIssues| {
        texts(&i.blocking)
            .into_iter()
            .chain(texts(&i.warnings))
            .collect::<Vec<_>>()
    };
    assert!(hamlet().open.as_ref().unwrap().areas.len() > 1);
    assert!(
        all(&town_issues(&bare, t, c, None))
            .iter()
            .any(|x| x.contains("has 0 lots"))
    );
    assert!(
        !all(&town_issues(&layout, t, c, None))
            .iter()
            .any(|x| x.ends_with(" lots") || x.contains("workers work"))
    );
}

#[test]
fn a_street_made_one_way_that_leaves_its_homes_unreachable_blocks_the_way_on_with_how_many() {
    let (c, t) = (content(), templates());
    let h = hamlet();
    let spots = entries_of(h, t);
    // (A street with homes on it and a dead end: one-way, nobody gets back out of it.)
    let road = h
        .roads
        .iter()
        .enumerate()
        .position(|(i, r)| {
            r.kind != Some(RoadKind::Trail)
                && r.ends.contains(&RoadEnd::Dead)
                && spots.iter().any(|s| s.road == i as i64)
        })
        .expect("a street with homes and a dead end");
    let homes: f64 = h
        .slots
        .iter()
        .enumerate()
        .filter(|(i, _)| spots[*i].road == road as i64)
        .map(|(_, s)| homes_on(s, true))
        .sum();
    let one_way = NeighbourhoodDraft {
        roads: h
            .roads
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if i == road {
                    RoadPlan {
                        oneway: Some(1),
                        ..r.clone()
                    }
                } else {
                    r.clone()
                }
            })
            .collect(),
        ..h.clone()
    };
    let blocking = texts(&town_issues(&one_way, t, c, None).blocking);
    let line = blocking
        .iter()
        .find(|b| {
            b.starts_with("One-way streets leave ")
                && (b.ends_with(" homes unreachable") || b.ends_with(" home unreachable"))
        })
        .unwrap_or_else(|| panic!("{blocking:?}"));
    let n: f64 = line["One-way streets leave ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(n >= homes);
}

#[test]
fn the_laid_town_blocks_nothing_a_lot_moved_onto_a_road_blocks_the_way_on_named_with_where_it_is() {
    let (c, t) = (content(), templates());
    let h = hamlet();
    let base = town_issues(h, t, c, None);
    assert!(base.blocking.is_empty(), "{:?}", base.blocking);
    // A home put down across the middle of a road.
    let road = h
        .roads
        .iter()
        .position(|r| r.kind != Some(RoadKind::Trail) && r.area == Some(0.0))
        .unwrap();
    let [x, z] = h.roads[road].points[h.roads[road].points.len() / 2];
    let slot = h
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House)
        .unwrap();
    let r = plot_rect(t, &h.slots[slot]);
    let mut moved = h.clone();
    moved.slots[slot].x += client_base::js::round(x - r.x - r.w / 2.0);
    moved.slots[slot].z += client_base::js::round(z - r.z - r.d / 2.0);
    let found = town_issues(&moved, t, c, Some(&base));
    let on_road = found
        .blocking
        .iter()
        .find(|i| i.text.contains("stands on a road") || i.text.ends_with("on a road"))
        .expect("a lot on a road");
    assert_eq!(on_road.text, format!("{} on a road", h.slots[slot].name));
    assert_eq!(on_road.lot, Some(slot));
    assert!(on_road.at.is_some());
}

#[test]
fn fewer_than_two_homes_blocks_the_way_on() {
    let (c, t) = (content(), templates());
    let h = hamlet();
    let homes: Vec<usize> = h
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::House)
        .map(|s| s.index as usize)
        .collect();
    // (Every other home a park: a building of flats too, and no flats over a place.)
    let few = NeighbourhoodDraft {
        slots: h
            .slots
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.upper = None;
                if (s.kind == SlotKind::House || s.kind == SlotKind::Flats)
                    && s.index as usize != homes[0]
                {
                    s.kind = SlotKind::Park;
                }
                s
            })
            .collect(),
        ..h.clone()
    };
    assert!(
        texts(&town_issues(&few, t, c, None).blocking)
            .iter()
            .any(|x| x.starts_with("Fewer than two homes"))
    );
}

#[test]
fn what_is_under_a_point_is_found_on_the_plan_and_found_again_after_an_edit_moved_the_indices() {
    let t = templates();
    let h = hamlet();
    let slot = h
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House)
        .unwrap();
    let r = plot_rect(t, &h.slots[slot]);
    assert_eq!(
        pick(h, t, r.x + r.w / 2.0, r.z + r.d / 2.0, PickWhat::ALL),
        Some(Picked::Lot(slot))
    );
    let road = h
        .roads
        .iter()
        .position(|q| q.kind == Some(RoadKind::Street))
        .unwrap();
    let [x, z] = h.roads[road].points[1];
    assert_eq!(
        pick(
            h,
            t,
            x,
            z,
            PickWhat {
                roads: true,
                ..Default::default()
            }
        ),
        Some(Picked::Road(road))
    );
    assert_eq!(spot_near(h, x + 3.0, z).map(|s| s.road), Some(road as i64));
    let village = &h.open.as_ref().unwrap().areas[1];
    assert_eq!(
        pick(
            h,
            t,
            village.x + 1.0,
            village.z + 1.0,
            PickWhat {
                areas: true,
                ..Default::default()
            }
        ),
        Some(Picked::Village(1))
    );
    // A lot before it removed: the same lot, one index down.
    let last = h
        .slots
        .iter()
        .rposition(|s| s.kind == SlotKind::House)
        .unwrap();
    let key = key_of(h, Picked::Lot(last)).unwrap();
    let fewer = made(remove_lots_edit(h, &BTreeSet::from([slot])));
    assert_eq!(find(&fewer, &key), Some(Picked::Lot(last - 1)));
    assert_eq!(find(&fewer, &key_of(h, Picked::Lot(slot)).unwrap()), None);
}

#[test]
fn an_edits_ghosts_what_goes_grey_a_road_gone_red_nothing_for_a_rename() {
    let t = templates();
    let h = hamlet();
    let slot = h
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House)
        .unwrap();
    let fewer = made(remove_lots_edit(h, &BTreeSet::from([slot])));
    let g = edit_ghosts(h, &fewer, t).unwrap();
    assert_eq!(g.lots.len(), 1);
    let b = plot_rect(t, &h.slots[slot]);
    assert_eq!(
        (
            g.lots[0].x,
            g.lots[0].z,
            g.lots[0].w,
            g.lots[0].d,
            g.lots[0].tone
        ),
        (b.x, b.z, b.w, b.d, GhostLotTone::Gone)
    );
    assert!(g.roads.is_empty());
    // A road removed with what stands on it.
    let road = h
        .roads
        .iter()
        .enumerate()
        .position(|(i, r)| r.kind == Some(RoadKind::Lane) && remove_road(h, t, i as i64).is_ok())
        .expect("a lane that may go");
    let without = made(remove_road(h, t, road as i64));
    assert!(
        edit_ghosts(h, &without, t)
            .unwrap()
            .roads
            .iter()
            .any(|q| q.tone == GhostRoadTone::Bad)
    );
    assert!(
        edit_ghosts(
            h,
            &NeighbourhoodDraft {
                name: "Elsewhere".into(),
                ..h.clone()
            },
            t
        )
        .is_none()
    );
    // A road drawn shows as the road it will be at once (laid), its deck as a bridge.
    let drawn = RoadPlan {
        points: vec![[10.0, 10.0], [60.0, 10.0]],
        width: 7.0,
        ends: [RoadEnd::Join, RoadEnd::Dead],
        name: None,
        lots: None,
        island: None,
        kind: Some(RoadKind::Street),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    };
    let mut roads = h.roads.clone();
    roads.push(drawn.clone());
    roads.push(RoadPlan {
        points: vec![[60.0, 10.0], [90.0, 10.0]],
        bridge: Some([0.0, 30.0]),
        ..drawn
    });
    let added = edit_ghosts(h, &NeighbourhoodDraft { roads, ..h.clone() }, t).unwrap();
    assert_eq!(
        added.roads.iter().map(|r| r.tone).collect::<Vec<_>>(),
        vec![GhostRoadTone::Laid, GhostRoadTone::Bridge]
    );
}

#[test]
fn the_lot_tools_building_of_flats_drawn_as_the_generator_draws_one_where_it_goes_named_by_its_template_its_flats_homes_priced_as_flats_blocking_nothing()
 {
    let (c, t) = (content(), templates());
    let h = hamlet();
    let choice = LotChoice::Flats;
    let mut spots = Vec::new();
    for (road, r) in h.roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let l = *lengths(&r.points).last().unwrap();
        for k in 0..(l / 3.0).floor() as usize {
            for side in [1i8, -1] {
                spots.push(client_worldgen::edit::ground::RoadSpot {
                    road: road as i64,
                    s: k as f64 * 3.0,
                    side,
                });
            }
        }
    }
    let at = spots
        .into_iter()
        .find(|p| can_place(h, t, *p, &LotWhat::New(choice.clone()), 11.0).is_ok())
        .expect("a place for flats");
    let fit = can_place(h, t, at, &LotWhat::New(choice.clone()), 11.0).unwrap();
    let town = made(add_lot(h, t, c, at, &choice, 11.0));
    let s = town.slots.last().unwrap();
    let b = flats_template(t, &s.template, &[]).unwrap();
    assert_eq!(s.kind, SlotKind::Flats);
    let rect = plot_rect(t, s);
    assert_eq!(
        (rect.x, rect.z, rect.w, rect.d),
        (fit.x, fit.z, fit.w, fit.d)
    );
    assert_eq!(s.name, b.name);
    assert_eq!(fit.about.as_deref(), Some(b.description.as_str()));
    // Every flat a home of its own, at a flat's price; the building no place.
    let flats: Vec<_> = homes_of(c, t, &town)
        .into_iter()
        .filter(|x| x.slot == s.index as usize)
        .collect();
    assert_eq!(flats.len(), b.units.len());
    assert_eq!(flats.len() as f64, flats_in_id(&s.template));
    assert!(
        flats
            .iter()
            .enumerate()
            .all(|(k, x)| x.flat == Some(k as f64)
                && x.price == flat_price(c, t, &s.template, k)
                && x.price > 0.0)
    );
    assert!(
        !town
            .open
            .as_ref()
            .unwrap()
            .places
            .as_ref()
            .unwrap()
            .iter()
            .any(|p| p.plot == s.index)
    );
    // (The same seed, the same building.)
    assert_eq!(
        made(add_lot(h, t, c, at, &choice, 11.0))
            .slots
            .last()
            .unwrap()
            .template,
        s.template
    );
    assert!(town_issues(&town, t, c, None).blocking.is_empty());
    let _ = (UseKind::Homes, Arc::new(()), Pt::default());
}

/// `townEditor.slow.test.ts`: a laid city blocks nothing (a city's checks take seconds: printed to keep an eye on).
#[cfg(feature = "slow-tests")]
#[test]
fn a_laid_city_blocks_nothing() {
    let city = generate_world(
        content(),
        templates(),
        "country",
        77.0,
        None,
        &mut |_| {},
        &PartialWorldOptions {
            town: Some(TownSize::City),
            villages: Some(Villages::Many),
            ..Default::default()
        },
        None,
    )
    .expect("a city");
    let t0 = std::time::Instant::now();
    let found = town_issues(&city, templates(), content(), None);
    println!(
        "townIssues on a city with many villages ({} lots, {} car parks): {} ms",
        city.slots.len(),
        city.open
            .as_ref()
            .and_then(|o| o.car_parks.as_ref())
            .map_or(0, Vec::len),
        t0.elapsed().as_millis()
    );
    assert!(found.blocking.is_empty());
}
