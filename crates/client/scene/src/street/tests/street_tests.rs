//! The street's smaller cases: `lightPoles`, `pullOverStreets`, `streetFacing`,
//! `neighbourGlass`, `overpass` (its overpass geometry cases), `porch` (the street's case) and `farNear` (the town's
//! paving near).

use super::fixtures::{real_town_json, street_town};
use super::golden::{no_vary, yes};
use super::world;
use crate::geometry::{Geo, LOOK, MeshOptions};
use crate::house::{HousePlanner, porch_doors};
use crate::roads::motorway::OVERPASS;
use crate::roads::street_ground::{PARKING_SIGN, StreetGround, paving_of};
use crate::street::decks::{DeckHeights, OverpassOptions, overpass, pier_stations};
use crate::street::painter::Painter;
use crate::street::panes::{concat_mesh_data, pane_data};
use crate::street::plan::{POLE_CLEAR, garage_door, plan_street};
use crate::street::{StreetPlan, StreetSource};
use client_base::chunks::chunk_at;
use client_base::protocol_world::WorldStructure;
use serde_json::json;

fn options() -> StreetSource<'static> {
    StreetSource {
        has: &yes,
        vary: &no_vary,
        lived: false,
        look: None,
        ground: false,
        fence_styles: &[],
    }
}

// ---- light poles ----

const MID: f64 = 23.0;
const WIDTH: f64 = 7.0;
const KERB: f64 = 2.15;

fn streetlights(plan: &StreetPlan) -> Vec<[f64; 2]> {
    plan.glow
        .pos()
        .chunks(3)
        .filter_map(|p| {
            let off = (p[2] - MID).abs();
            (p[0] >= 0.5 && p[0] <= 37.5 && off > KERB && off < WIDTH / 2.0).then_some([p[0], p[2]])
        })
        .collect()
}

#[test]
fn kerbside_furniture_stands_clear_of_the_poles_along_the_kerb() {
    let planner = HousePlanner::new();
    let plain = streetlights(&plan_street(
        &planner,
        &street_town(MID, WIDTH, json!({})),
        None,
        &options(),
    ));
    assert!(!plain.is_empty());
    let north: Vec<_> = plain.iter().filter(|p| p[1] < MID).collect();
    let south: Vec<_> = plain.iter().filter(|p| p[1] > MID).collect();
    let poles: Vec<[f64; 3]> = [north, south]
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| {
            [
                s[0][0],
                if s[0][1] < MID {
                    MID - KERB - 0.4
                } else {
                    MID + KERB + 0.4
                },
                0.0,
            ]
        })
        .collect();
    let lit = streetlights(&plan_street(
        &planner,
        &street_town(MID, WIDTH, json!({ "lightPoles": poles })),
        None,
        &options(),
    ));
    assert!(!lit.is_empty());
    for [px, pz, _] in poles {
        let side = (pz - MID).signum();
        assert!(
            lit.iter()
                .all(|[x, z]| (z - MID).signum() != side || (x - px).abs() >= POLE_CLEAR)
        );
    }
}

// ---- pull-over streets ----

fn reach(plan: &StreetPlan, width: f64) -> f64 {
    let (north, south) = (MID - width / 2.0, MID + width / 2.0);
    let mut most: f64 = 0.0;
    let mut at = |x: f64, z: f64| {
        if x < 1.0 || x > 37.0 || z <= north || z >= south {
            return;
        }
        most = most.max(f64::min(z - north, south - z));
    };
    for g in [&plan.props, &plan.glow] {
        for p in g.pos().chunks(3) {
            at(p[0], p[2]);
        }
    }
    for (_, items, _) in &plan.batches {
        for i in items {
            at(i.x, i.z);
        }
    }
    most
}

#[test]
fn a_6_m_lane_out_of_the_strip_the_cars_pull_into_to_pass() {
    let keep = 0.5;
    let planner = HousePlanner::new();
    let plain = plan_street(
        &planner,
        &street_town(MID, 6.0, json!({})),
        None,
        &options(),
    );
    let pulled = plan_street(
        &planner,
        &street_town(
            MID,
            6.0,
            json!({ "pullOverStreets": [{ "road": 0, "keep": keep }] }),
        ),
        None,
        &options(),
    );
    assert!(reach(&plain, 6.0) > keep);
    assert!(reach(&pulled, 6.0) > 0.0);
    assert!(reach(&pulled, 6.0) <= keep + 1e-3);
}

// ---- street facing ----

fn facing_town(turn: bool) -> WorldStructure {
    let pt = |x: f64, z: f64| if turn { [-z, x] } else { [x, z] };
    let rect = |x: f64, z: f64, w: f64, d: f64| {
        if turn {
            [-(z + d), x, d, w]
        } else {
            [x, z, w, d]
        }
    };
    let boxed = |b: [f64; 4]| {
        let r = rect(b[0], b[1], b[2] - b[0], b[3] - b[1]);
        [r[0], r[1], r[0] + r[2], r[1] + r[3]]
    };
    let lots = [
        (
            [0.0, 0.0, 20.0, 20.0],
            [3.0, 5.0, 14.0, 14.0],
            8.0,
            [14.6, 9.6, 3.0, 10.4],
            2.0,
        ),
        (
            [20.0, 0.0, 18.0, 20.0],
            [24.0, 6.0, 33.0, 15.0],
            28.0,
            [33.6, 10.6, 3.0, 9.4],
            2.0,
        ),
        (
            [0.0, 26.0, 20.0, 20.0],
            [4.0, 31.0, 15.0, 40.0],
            9.0,
            [15.6, 26.0, 3.0, 10.4],
            0.0,
        ),
        (
            [20.0, 26.0, 18.0, 20.0],
            [23.0, 30.0, 32.0, 40.0],
            27.0,
            [32.6, 26.0, 3.0, 9.4],
            0.0,
        ),
    ];
    let plots: Vec<_> = lots.iter().enumerate().map(|(id, (r, house, door, _, facing))| {
        let rr = rect(r[0], r[1], r[2], r[3]);
        json!({ "id": id, "name": id.to_string(), "x": rr[0], "z": rr[1], "w": rr[2], "d": rr[3], "public": false, "entry": pt(door + 0.5, if *facing == 2.0 { 18.0 } else { 28.0 }), "house": boxed(*house) })
    }).collect();
    let paths: Vec<_> = lots
        .iter()
        .flat_map(|(_, house, door, drive, facing)| {
            let p = if *facing == 2.0 {
                rect(*door, house[3], 1.0, 20.0 - house[3])
            } else {
                rect(*door, 26.0, 1.0, house[1] - 26.0)
            };
            let d = rect(drive[0], drive[1], drive[2], drive[3]);
            [
                json!({ "x": p[0], "z": p[1], "w": p[2], "d": p[3] }),
                json!({ "x": d[0], "z": d[1], "w": d[2], "d": d[3] }),
            ]
        })
        .collect();
    let facing: Vec<f64> = lots
        .iter()
        .map(|l| {
            if turn {
                if l.4 == 2.0 { 1.0 } else { 3.0 }
            } else {
                l.4
            }
        })
        .collect();
    let (w, d) = if turn { (46, 38) } else { (38, 46) };
    world(
        &json!({ "width": w, "depth": d, "objects": [], "plots": plots, "rooms": vec![0; w * d], "meta": { "kind": "town", "name": "Test", "streets": [], "paths": paths, "facing": facing, "seed": 1, "gardenFences": true } }),
    )
}

fn points(pos: &[f64], turn: bool) -> Vec<String> {
    let mut out: Vec<String> = pos
        .chunks(3)
        .map(|p| {
            let q = if turn {
                [p[2], p[1], -p[0]]
            } else {
                [p[0], p[1], p[2]]
            };
            q.iter()
                .map(|v| {
                    client_base::js::to_fixed(client_base::js::round(v * 100.0) / 100.0 + 0.0, 2)
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    out.sort();
    out
}

fn places(plan: &StreetPlan, turn: bool) -> Vec<(String, Vec<String>)> {
    plan.batches
        .iter()
        .map(|(k, items, _)| {
            let mut l: Vec<String> = items
                .iter()
                .map(|i| {
                    let q = if turn { [i.z, -i.x] } else { [i.x, i.z] };
                    q.iter()
                        .map(|v| {
                            client_base::js::to_fixed(
                                client_base::js::round(v * 100.0) / 100.0 + 0.0,
                                2,
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect();
            l.sort();
            (k.clone(), l)
        })
        .collect()
}

#[test]
fn a_street_turned_a_quarter_is_dressed_the_same_turned() {
    let planner = HousePlanner::new();
    let (a, b) = (
        plan_street(&planner, &facing_town(false), None, &options()),
        plan_street(&planner, &facing_town(true), None, &options()),
    );
    assert_eq!(a.specs.len(), 4);
    assert_eq!(b.specs.len(), 4);
    for (s, t) in a.specs.iter().zip(&b.specs) {
        assert_eq!(t.front, [-s.front[1] + 0.0, s.front[0] + 0.0]);
        assert_eq!(t.door, s.door);
        assert_eq!(t.garage.is_some(), s.garage.is_some());
        if let (Some(sg), Some(tg)) = (s.garage, t.garage) {
            assert_eq!([tg.x0, tg.z0, tg.x1, tg.z1], [-sg.z1, sg.x0, -sg.z0, sg.x1]);
        }
    }
    assert!(a.specs.iter().any(|s| s.garage.is_some()));
    assert_eq!(points(b.props.pos(), true), points(a.props.pos(), false));
    assert_eq!(
        points(b.shadows.pos(), true),
        points(a.shadows.pos(), false)
    );
    assert_eq!(places(&b, true), places(&a, false));
    assert!(!a.props.pos().is_empty());
}

// ---- neighbours' glass ----

#[test]
fn the_neighbours_glass_from_each_sets_arrays_is_one_geometrys_mesh_of_them() {
    let mut sets: Vec<Geo> = (0..3)
        .map(|k| {
            let mut g = Geo::new();
            g.color(if k > 0 { "#336699" } else { "#ffffff" }, 1.0);
            for i in 0..=k {
                let (i, k) = (i as f64, k as f64);
                g.poly(
                    &[
                        [i, 0.0, k],
                        [i + 1.0, 0.0, k],
                        [i + 1.0, 1.0, k],
                        [i, 1.0, k],
                    ],
                    [0.0, 0.0, 1.0],
                    None,
                    None,
                    None,
                );
            }
            g
        })
        .collect();
    sets.push(Geo::new());
    let mut all = Geo::new();
    for g in &sets {
        all.append(g);
    }
    let whole = all.mesh_data(MeshOptions {
        colors: true,
        cut: true,
    });
    let joined = concat_mesh_data(&sets.iter().map(pane_data).collect::<Vec<_>>()).unwrap();
    assert_eq!(joined, whole);
    // (Made from the set alone: the same arrays each time it is asked.)
    assert_eq!(pane_data(&sets[1]), pane_data(&sets[1]));
}

// ---- an overpass ----

fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}

fn draw(long: f64, width: f64, y: f64, options: &OverpassOptions) -> Vec<[f64; 3]> {
    let mut p = Painter::new(Geo::new());
    let deck = move |_: f64| y;
    let ground = |_: f64, _: f64| 0.0;
    overpass(
        &line(0.0, 0.0, long, 0.0, long.ceil() as usize),
        width,
        &mut p,
        Some(&DeckHeights {
            deck: &deck,
            ground: &ground,
            stops: Vec::new(),
        }),
        options,
    );
    p.geo.pos().chunks(3).map(|q| [q[0], q[1], q[2]]).collect()
}
fn close(a: f64, b: f64, digits: i32) {
    assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}");
}
fn max(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::NEG_INFINITY, f64::max)
}
fn min(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::INFINITY, f64::min)
}

#[test]
fn its_slab_under_the_road_its_parapets_over_it_its_piers_and_abutments_down_into_the_ground() {
    let ps = draw(60.0, 9.0, 6.4, &OverpassOptions::default());
    close(max(ps.iter().map(|p| p[1])), 6.4 + OVERPASS.parapet, 6);
    close(min(ps.iter().map(|p| p[1])), -OVERPASS.sink, 6);
    let feet: Vec<_> = ps.iter().filter(|p| p[1] < 0.0).collect();
    let xs: std::collections::BTreeSet<i64> = feet
        .iter()
        .map(|p| (client_base::js::round(p[0] / 5.0) * 5.0) as i64)
        .collect();
    assert!(xs.contains(&20) && xs.contains(&40));
    assert_eq!(
        feet.iter()
            .map(|p| p[2].signum() as i64)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );
    assert!(feet.iter().any(|p| p[0] < 2.0));
    assert!(feet.iter().any(|p| p[0] > 58.0));
}

#[test]
fn one_column_under_a_narrow_deck() {
    let feet: Vec<_> = draw(45.0, 5.0, 6.4, &OverpassOptions::default())
        .into_iter()
        .filter(|p| p[1] < 0.0 && p[0] > 2.0 && p[0] < 43.0)
        .collect();
    assert!(!feet.is_empty());
    for [_, _, z] in feet {
        assert!(z.abs() <= OVERPASS.column / 2.0 + 1e-6);
    }
}

#[test]
fn on_the_ground_nothing_stands_under_it() {
    let ps = draw(60.0, 9.0, 0.5, &OverpassOptions::default());
    assert!(min(ps.iter().map(|p| p[1])) >= 0.5 - OVERPASS.slab - 1e-6);
}

#[test]
fn no_parapet_on_its_inside_its_slab_reaching_half_the_verge_there() {
    let ps = draw(
        30.0,
        9.0,
        6.4,
        &OverpassOptions {
            inner: Some(-1.0),
            inner_apron: Some(0.0),
            ..Default::default()
        },
    );
    assert!(ps.iter().filter(|p| p[1] > 6.4 + 0.5).all(|p| p[2] < 0.0));
    close(max(ps.iter().filter(|p| p[1] > 4.0).map(|p| p[2])), 4.5, 6);
}

#[test]
fn over_a_road_no_pier_on_it_one_each_side_of_it_instead() {
    let clear = vec![[6.7, 24.3]];
    assert_eq!(pier_stations(31.0, 2.0, &clear), vec![6.7, 24.3]);
    let feet: Vec<_> = draw(
        31.0,
        9.0,
        6.4,
        &OverpassOptions {
            clear,
            ..Default::default()
        },
    )
    .into_iter()
    .filter(|p| p[1] < 0.0 && p[0] > 2.0 && p[0] < 29.0)
    .collect();
    let xs: Vec<f64> = feet.iter().map(|p| client_base::js::round(p[0])).collect();
    assert!(xs.iter().any(|x| (x - 6.7).abs() < 1.2));
    assert!(xs.iter().any(|x| (x - 24.3).abs() < 1.2));
    for [x, _, _] in feet {
        assert!(x < 6.7 + OVERPASS.cap || x > 24.3 - OVERPASS.cap);
    }
}

#[test]
fn its_piers_evenly_where_nothing_passes_under_none_at_its_ends_or_too_near_them() {
    assert_eq!(pier_stations(60.0, 3.0, &[]), vec![20.0, 40.0]);
    assert_eq!(pier_stations(18.0, 1.0, &[[5.0, 13.0]]), Vec::<f64>::new());
    assert_eq!(pier_stations(40.0, 2.0, &[[1.0, 21.0]]), vec![21.0]);
    assert_eq!(pier_stations(40.0, 2.0, &[[17.0, 25.0]]), vec![17.0, 25.0]);
    assert_eq!(
        pier_stations(60.0, 3.0, &[[12.0, 21.0], [21.0, 30.0]]),
        vec![12.0, 21.0, 40.0]
    );
}

#[test]
fn its_slab_closed_under_the_road_for_its_shadow() {
    let mut p = Painter::new(Geo::new());
    let deck = |_: f64| 6.4;
    let ground = |_: f64, _: f64| 0.0;
    overpass(
        &line(0.0, 0.0, 30.0, 0.0, 30),
        9.0,
        &mut p,
        Some(&DeckHeights {
            deck: &deck,
            ground: &ground,
            stops: Vec::new(),
        }),
        &OverpassOptions::default(),
    );
    let g = &p.geo;
    let lid: Vec<[f64; 2]> = (0..g.vertex_count())
        .filter(|&k| {
            g.nor()[k * 3 + 1] > 0.99
                && g.pos()[k * 3 + 1] < 6.4
                && g.pos()[k * 3 + 1] > 6.4 - OVERPASS.slab
        })
        .map(|k| [g.pos()[k * 3], g.pos()[k * 3 + 2]])
        .collect();
    close(min(lid.iter().map(|q| q[0])), 0.0, 6);
    close(max(lid.iter().map(|q| q[0])), 30.0, 6);
    close(
        max(lid.iter().map(|q| q[1])) - min(lid.iter().map(|q| q[1])),
        9.0 + 2.0 * OVERPASS.apron,
        6,
    );
}

#[test]
fn a_solid_ramp_walls_down_its_sides_no_piers_no_slab_under_it() {
    let under: Vec<_> = draw(
        40.0,
        9.0,
        3.0,
        &OverpassOptions {
            solid: true,
            ..Default::default()
        },
    )
    .into_iter()
    .filter(|p| p[1] < 3.0 - 0.5)
    .collect();
    assert!(!under.is_empty());
    for [_, _, z] in under {
        assert!(z.abs() > 4.5 + OVERPASS.apron - OVERPASS.foot - 1e-6);
    }
}

// ---- porch: the street's case ----

fn porch_town(taken: bool) -> serde_json::Value {
    let lots = [
        ([0.0, 0.0, 20.0, 20.0], [3.0, 5.0, 14.0, 14.0], 8.0),
        ([20.0, 0.0, 18.0, 20.0], [24.0, 6.0, 33.0, 15.0], 28.0),
    ];
    let plots: Vec<_> = lots.iter().enumerate().map(|(id, (r, house, door))| json!({ "id": id, "name": id.to_string(), "x": r[0], "z": r[1], "w": r[2], "d": r[3], "public": false, "entry": [door + 0.5, 18], "house": house })).collect();
    let paths: Vec<_> = lots
        .iter()
        .map(|(_, house, door)| json!({ "x": door, "z": house[3], "w": 1, "d": 20.0 - house[3] }))
        .collect();
    let (mut walls, mut openings) = (Vec::new(), Vec::new());
    for (_, [x0, z0, x1, z1], door) in &lots {
        let mut x = *x0;
        while x < *x1 {
            walls.push(json!({ "axis": "h", "x": x, "z": z0 }));
            walls.push(json!({ "axis": "h", "x": x, "z": z1 }));
            x += 1.0;
        }
        let mut z = *z0;
        while z < *z1 {
            walls.push(json!({ "axis": "v", "x": x0, "z": z }));
            walls.push(json!({ "axis": "v", "x": x1, "z": z }));
            z += 1.0;
        }
        openings.push(json!({ "axis": "h", "x": door, "z": z1, "kind": "door" }));
    }
    let porches: Vec<_> = lots.iter().enumerate().filter(|(i, _)| !(taken && *i == 0)).map(|(i, (_, house, door))| json!({ "plot": i, "axis": "h", "x": door, "z": house[3], "out": 1 })).collect();
    json!({ "width": 38, "depth": 26, "objects": [], "plots": plots, "rooms": vec![0; 38 * 26], "openings": openings, "walls": walls, "porches": porches, "meta": { "kind": "town", "name": "Test", "streets": [], "paths": paths, "facing": [2, 2], "seed": 1, "home": 0 } })
}

fn view(w: &WorldStructure, i: usize) -> Option<[f64; 4]> {
    let p = &w.plots[i];
    Some([p.x, p.z, p.w, p.d])
}

#[test]
fn the_street_gives_the_viewed_lot_its_houses_porch_and_the_players_house_in_the_menus_town_too() {
    let planner = HousePlanner::new();
    let opts = options();
    let w = world(&porch_town(false));
    let game = plan_street(&planner, &w, view(&w, 0), &opts);
    let lot = game.lot.as_ref().unwrap();
    assert_eq!(
        lot.porches.iter().map(|p| p.look).collect::<Vec<_>>(),
        vec![LOOK::NegZ]
    );
    assert!(!lot.porches[0].glow.empty());
    assert!(!lot.silhouettes.part("silhouetteRoofs").empty());
    let viewed = game.specs.iter().find(|s| s.lot[0] == 0.0).unwrap();
    assert!(viewed.dressing_only);
    let next = plan_street(&planner, &w, view(&w, 1), &opts);
    let seen = next.specs.iter().find(|s| s.lot[0] == 0.0).unwrap();
    assert!(!seen.dressing_only);
    assert_eq!(porch_doors(seen), porch_doors(viewed));
    assert_eq!(porch_doors(seen).len(), 1);
    let menus = plan_street(&planner, &w, None, &opts);
    let home = menus.specs.iter().find(|s| s.lot[0] == 0.0).unwrap();
    assert!(home.home);
    assert_eq!(porch_doors(home).len(), 1);
    let taken = world(&porch_town(true));
    let gone = plan_street(&planner, &taken, view(&taken, 0), &opts);
    assert!(gone.lot.as_ref().is_none_or(|l| l.porches.is_empty()));
    assert!(
        gone.lot
            .as_ref()
            .is_none_or(|l| l.silhouettes.parts.iter().all(|p| p.geo.empty()))
    );
    let far = plan_street(&planner, &taken, view(&taken, 1), &opts);
    assert!(porch_doors(far.specs.iter().find(|s| s.lot[0] == 0.0).unwrap()).is_empty());
    let mut built = porch_town(false);
    built["porchPieces"] =
        json!([{ "plot": 0, "kind": "canopy", "x": 15, "z": 15, "w": 2, "d": 3, "rot": 0 }]);
    let built = world(&built);
    let with_pieces = plan_street(&planner, &built, view(&built, 0), &opts);
    let roofs = |p: &StreetPlan| {
        p.lot
            .as_ref()
            .unwrap()
            .silhouettes
            .part("silhouetteRoofs")
            .vertex_count()
    };
    assert!(roofs(&with_pieces) > roofs(&game));
    let wl = with_pieces.lot.as_ref().unwrap();
    assert!(!wl.glow.empty());
    assert_eq!(
        wl.porches.iter().map(|p| p.look).collect::<Vec<_>>(),
        vec![LOOK::NegZ]
    );
    let mut backed = porch_town(false);
    backed["porchPieces"] =
        json!([{ "plot": 0, "kind": "canopy", "x": 4, "z": 14, "w": 2, "d": 2, "rot": 0 }]);
    let backed = world(&backed);
    let against = plan_street(&planner, &backed, view(&backed, 0), &opts);
    let al = against.lot.as_ref().unwrap();
    assert!(al.glow.empty());
    assert_eq!(
        al.porches.iter().map(|p| p.look).collect::<Vec<_>>(),
        vec![LOOK::NegZ]
    );
    assert!(!al.porches[0].pools.empty());
}

// ---- the town's paving far and near (the near half) ----

#[test]
fn the_town_paving_near_covers_the_tiles_the_lawn_reads_as_paved() {
    let mut t = real_town_json();
    let turn = |x: f64, z: f64| {
        [
            30.0 + (x - 30.0) * 0.3f64.cos() - (z - 27.0) * 0.3f64.sin(),
            27.0 + (x - 30.0) * 0.3f64.sin() + (z - 27.0) * 0.3f64.cos(),
        ]
    };
    t["carParks"] = json!([{ "area": 0, "poly": [turn(26.1, 24.6), turn(26.1, 30.4), turn(37.9, 30.4), turn(37.9, 24.6)], "sign": [25.5, 30.5, 0] }]);
    t["meta"]["paving"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "kind": "yard", "poly": [[0, 0], [0, 4], [3, 4], [3, 0]] }));
    t["meta"]["paving"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "kind": "centre", "poly": [[26, 2], [39, 2], [39, 15], [30, 15], [26, 8]] }));
    let w = world(&t);
    let (wd, sd) = (w.width as usize, w.storey_depth.unwrap() as usize);
    let paving = paving_of(&w);
    let ground = StreetGround::new(&paving);
    let adds = ground.plan(&w, chunk_at(0.0, 0.0), None, None, true);
    let layers: Vec<_> = adds
        .ground
        .iter()
        .filter(|l| l.name != "bayLines")
        .collect();
    let mut names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["carParks", "townPaving", "townYards"]);
    let inside = |poly: &[[f64; 2]], x: f64, z: f64| {
        let mut n = 0;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
            if (zi > z) != (zj > z) && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi {
                n += 1;
            }
            j = i;
        }
        n % 2 == 1
    };
    let mut near = vec![0u8; wd * sd];
    for l in &layers {
        let (p, idx) = (l.geo.pos(), l.geo.idx());
        for t in idx.chunks(3) {
            let poly: Vec<[f64; 2]> = t
                .iter()
                .map(|&i| [p[i as usize * 3], p[i as usize * 3 + 2]])
                .collect();
            for z in 0..sd {
                for x in 0..wd {
                    if inside(&poly, x as f64 + 0.5, z as f64 + 0.5) {
                        near[z * wd + x] = 1;
                    }
                }
            }
        }
    }
    assert!(near.iter().any(|v| *v != 0));
    // (The near is held to the mask the lawn reads.)
    assert_eq!(&near[..], &paving.mask(wd, sd, false)[..]);
    let signs: Vec<Vec<f64>> = adds.signs.clone();
    assert_eq!(signs, vec![vec![25.5, 30.5, 1.0, 1.0, 0.0]]);
    assert_eq!(PARKING_SIGN, "model.street.parkingSign");
}

#[test]
fn garage_door_faces_outward_and_wraps() {
    assert_eq!(garage_door(0.0), [0.0, 1.0]);
    assert_eq!(garage_door(1.0), [1.0, 0.0]);
    assert_eq!(garage_door(-1.0), [-1.0, 0.0]);
    assert_eq!(garage_door(6.0), [0.0, -1.0]);
}
