//! Buildings dressed: a lot's building closed near, dressed on the box the town
//! view draws it as, its door facing its street, a café's awning, a place with flats over it; and in the street.

use super::fixtures::real_town_json;
use super::golden::{no_vary, yes};
use super::world;
use crate::geometry::Geo;
use crate::house::{HousePart, HousePlanner};
use crate::street::StreetSource;
use crate::street::building_dress::*;
use crate::street::plan::{LotDress, Mode, NO_FOCUS, StreetBase, TownStreet, lot_dresses};
use crate::street::town_buildings::*;
use client_base::chunks::chunk_at;
use client_base::protocol_town::{BuildingUse, Hours, LotLook, RoofShape};
use serde_json::json;

fn flat(_: f64, _: f64) -> f64 {
    0.0
}
const KNOB: [u8; 3] = [0xc8, 0xa6, 0x4a];
const BUILDING: f64 = 0.0;

fn building(
    u: BuildingUse,
    w: f64,
    d: f64,
    cx: f64,
    cz: f64,
    roof: RoofShape,
    storeys: f64,
) -> TownBuilding {
    lot_look_building(
        [cx - w / 2.0, cz - d / 2.0, cx + w / 2.0, cz + d / 2.0],
        &LotLook {
            use_: u,
            storeys,
            roof,
            look: 1.0,
        },
        storeys,
        0.0,
        &flat,
        None,
        false,
    )
}

fn near(c: &[u8], i: usize, rgb: [u8; 3]) -> bool {
    (0..3).all(|k| (c[i * 4 + k] as i32 - rgb[k] as i32).abs() <= 1)
}

fn coloured(g: &Geo, rgb: [u8; 3]) -> usize {
    (0..g.vertex_count())
        .filter(|&i| near(g.col(), i, rgb))
        .count()
}

/// Each vertex of `g` in a building's own frame: along it, across it, up.
fn local(g: &Geo, t: &TownBuilding) -> Vec<[f64; 3]> {
    g.pos()
        .chunks(3)
        .map(|p| {
            let (dx, dz) = (p[0] - t.cx, p[2] - t.cz);
            [dx * t.ux + dz * t.uz, -dx * t.uz + dz * t.ux, p[1]]
        })
        .collect()
}

fn knobs(trim: &Geo) -> Vec<[f64; 2]> {
    (0..trim.vertex_count())
        .filter(|&i| near(trim.col(), i, KNOB))
        .map(|i| [trim.pos()[i * 3], trim.pos()[i * 3 + 2]])
        .collect()
}

fn part<'p>(parts: &'p [HousePart], name: &str) -> Option<&'p Geo> {
    parts.iter().find(|p| p.name == name).map(|p| &p.geo)
}

fn close(a: f64, b: f64, digits: i32) {
    assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}");
}

#[test]
fn its_walls_stand_on_its_box_as_high_as_the_town_views_its_roof_as_high_as_the_boxs() {
    let t = building(
        BuildingUse::Farm,
        12.0,
        8.0,
        100.0,
        50.0,
        RoofShape::Gable,
        2.0,
    );
    let d = dress_building(&t, BuildingUse::Farm, None, None, None);
    let pts = local(part(&d.parts, "silhouetteWalls").unwrap(), &t);
    close(pts.iter().map(|q| q[0].abs()).fold(0.0, f64::max), 6.0, 1);
    close(pts.iter().map(|q| q[1].abs()).fold(0.0, f64::max), 4.0, 1);
    let ridge = local(part(&d.parts, "silhouetteRoofs").unwrap(), &t)
        .iter()
        .map(|q| q[2])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(ridge > t.top + t.rise - 0.05);
    assert!(ridge < t.top + t.rise + 0.4);
    for p in &d.parts {
        for [u, v, _] in local(&p.geo, &t) {
            assert!(u.abs() <= 6.0 + 1.0 && v.abs() <= 4.0 + 1.0);
        }
    }
}

#[test]
fn its_door_faces_its_street() {
    let t = building(
        BuildingUse::Farm,
        12.0,
        8.0,
        100.0,
        50.0,
        RoofShape::Gable,
        2.0,
    );
    assert_eq!(front_side(&t, Some([100.0, 20.0])), 1);
    assert_eq!(front_side(&t, Some([100.0, 80.0])), 0);
    assert_eq!(front_side(&t, Some([140.0, 50.0])), 2);
    let d = dress_building(&t, BuildingUse::Farm, Some([100.0, 20.0]), None, None);
    let k = knobs(part(&d.parts, "silhouetteTrim").unwrap());
    assert_eq!(k.len(), 16);
    for [_, z] in k {
        assert!(z < 50.0 - 3.99);
    }
}

#[test]
fn a_cafe_has_its_awning_a_church_its_spire() {
    let cafe = building(
        BuildingUse::Cafe,
        12.0,
        9.0,
        100.0,
        50.0,
        RoofShape::Flat,
        2.0,
    );
    let d = dress_building(&cafe, BuildingUse::Cafe, Some([100.0, 80.0]), None, None);
    assert!(
        coloured(
            part(&d.parts, "silhouetteTrim").unwrap(),
            [0xf2, 0xee, 0xe6]
        ) > 8
    );
    let church = building(
        BuildingUse::Church,
        18.0,
        10.0,
        100.0,
        50.0,
        RoofShape::Gable,
        3.0,
    );
    let d = dress_building(&church, BuildingUse::Church, None, None, None);
    let top = local(part(&d.parts, "silhouetteRoofs").unwrap(), &church)
        .iter()
        .map(|q| q[2])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(top > church.top + church.rise + 3.0);
}

#[test]
fn flats_and_offices_in_render_or_brick_every_windows_glass_in_a_set_lit_by_the_share_of_the_town_view()
 {
    let t = building(
        BuildingUse::Flats,
        16.0,
        11.0,
        100.0,
        50.0,
        RoofShape::Flat,
        MOST_STOREYS,
    );
    let out = dress_building(&t, BuildingUse::Flats, None, None, None);
    assert!(
        out.parts
            .iter()
            .any(|p| p.name == "buildingRender" || p.name == "silhouetteBrick")
    );
    assert_eq!(out.panes.len(), PANE_SETS);
    let quads: usize = out.panes.iter().map(|g| g.vertex_count() / 4).sum();
    assert!(quads > 3 * 8);
    let lit = |share: f64| (0..PANE_SETS).filter(|&k| pane_set_lit(k, share)).count();
    assert_eq!([0.0, 0.2, 0.5, 0.8, 1.0].map(lit), [0, 1, 2, 3, 4]);
}

const BOX: [f64; 4] = [90.0, 45.0, 110.0, 55.0];
fn shop_look(u: BuildingUse) -> LotLook {
    LotLook {
        use_: u,
        storeys: 2.0,
        roof: RoofShape::Flat,
        look: 1.0,
    }
}
fn glass(d: &BuildingDress) -> usize {
    d.panes.iter().map(|g| g.vertex_count() / 4).sum()
}

#[test]
fn a_shop_with_flats_over_it_the_flats_own_street_door_beside_the_shopfront_and_flats_windows_over_it()
 {
    let shop = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Shop),
        2.0,
        0.0,
        &flat,
        None,
        true,
    );
    assert!(shop.flats);
    let alone = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Shop),
        2.0,
        0.0,
        &flat,
        None,
        false,
    );
    let mixed = dress_building(
        &shop,
        BuildingUse::Shop,
        Some([100.0, 80.0]),
        Some([100.0, 55.0]),
        Some([93.0, 55.0]),
    );
    let k = knobs(part(&mixed.parts, "silhouetteTrim").unwrap());
    assert_eq!(k.len(), 32);
    assert_eq!(k.iter().filter(|[x, _]| (x - 93.0).abs() < 1.0).count(), 16);
    let a = dress_building(
        &alone,
        BuildingUse::Shop,
        Some([100.0, 80.0]),
        Some([100.0, 55.0]),
        None,
    );
    assert_eq!(knobs(part(&a.parts, "silhouetteTrim").unwrap()).len(), 16);
    assert_ne!(glass(&mixed), glass(&a));
}

#[test]
fn a_cafe_with_flats_over_it_its_awning_stops_short_of_the_flats_door_which_has_a_canopy_of_its_own()
 {
    let cafe = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Cafe),
        2.0,
        0.0,
        &flat,
        None,
        true,
    );
    let alone = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Cafe),
        2.0,
        0.0,
        &flat,
        None,
        false,
    );
    let cloth = |t: &TownBuilding, flats_door: Option<[f64; 2]>| {
        let d = dress_building(
            t,
            BuildingUse::Cafe,
            Some([100.0, 80.0]),
            Some([100.0, 55.0]),
            flats_door,
        );
        let trim = part(&d.parts, "silhouetteTrim").unwrap();
        (0..trim.vertex_count())
            .filter(|&i| near(trim.col(), i, [0xf2, 0xee, 0xe6]))
            .map(|i| trim.pos()[i * 3])
            .collect::<Vec<_>>()
    };
    let mixed = cloth(&cafe, Some([93.0, 55.0]));
    assert!(mixed.len() > 8);
    assert!(
        !mixed
            .iter()
            .any(|&x| x > 93.0 - 0.55 - 0.55 + 0.01 && x < 93.0 + 0.55 + 0.55 - 0.01)
    );
    assert!(cloth(&alone, None).iter().any(|&x| (x - 93.0).abs() < 0.5));
    let d = dress_building(
        &cafe,
        BuildingUse::Cafe,
        Some([100.0, 80.0]),
        Some([100.0, 55.0]),
        Some([93.0, 55.0]),
    );
    let top = 2.1 + 0.42;
    let canopy: Vec<[f64; 3]> = local(part(&d.parts, "silhouetteTrim").unwrap(), &cafe)
        .into_iter()
        .filter(|&[_, v, y]| y > top - 0.12 - 1e-6 && y < top + 1e-6 && v > 5.5)
        .collect();
    assert!(!canopy.is_empty());
    close(
        canopy
            .iter()
            .map(|q| q[0] + 100.0)
            .fold(f64::INFINITY, f64::min),
        93.0 - 0.55 - 0.35,
        5,
    );
    close(
        canopy
            .iter()
            .map(|q| q[0] + 100.0)
            .fold(f64::NEG_INFINITY, f64::max),
        93.0 + 0.55 + 0.35,
        5,
    );
}

#[test]
fn a_place_with_flats_over_it_its_flats_glass_in_sets_of_their_own_lit_as_homes() {
    let hours = Hours {
        open: 540.0,
        close: 1080.0,
        days: 127.0,
    };
    let shop = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Shop),
        2.0,
        0.0,
        &flat,
        Some(&hours),
        true,
    );
    let mixed = dress_building(
        &shop,
        BuildingUse::Shop,
        Some([100.0, 80.0]),
        Some([100.0, 55.0]),
        Some([93.0, 55.0]),
    );
    assert_eq!(mixed.panes.len(), 2 * PANE_SETS);
    let ys = |gs: &[Geo]| {
        gs.iter()
            .flat_map(|g| local(g, &shop).into_iter().map(|q| q[2]))
            .collect::<Vec<_>>()
    };
    assert!(
        ys(&mixed.panes[PANE_SETS..])
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            > 3.0
    );
    assert!(
        ys(&mixed.panes[..PANE_SETS])
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            < 3.0
    );
    assert_eq!(
        lit_at(&shop, 12.0 * 60.0, 0.0, Some(LitPart::Place)),
        shop.lit
    );
    assert!(
        lit_at(&shop, 3.0 * 60.0, 0.0, Some(LitPart::Flats))
            < lit_at(&shop, 21.0 * 60.0, 0.0, Some(LitPart::Flats))
    );
    assert!(lit_at(&shop, 21.0 * 60.0, 0.0, Some(LitPart::Place)) < 0.1);
    assert_eq!(
        lit_at(&shop, 21.0 * 60.0, 0.0, Some(LitPart::Flats)),
        style(BuildingUse::Flats).1
    );
    let alone = lot_look_building(
        BOX,
        &shop_look(BuildingUse::Shop),
        2.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert_eq!(
        dress_building(&alone, BuildingUse::Shop, Some([100.0, 80.0]), None, None)
            .panes
            .len(),
        PANE_SETS
    );
}

// ---- a lot with a look closed in the street ----

fn options() -> StreetSource<'static> {
    StreetSource {
        has: &yes,
        vary: &no_vary,
        lived: true,
        look: None,
        ground: true,
        fence_styles: &[],
    }
}
const MX: f64 = 13.5;
const MZ: f64 = 12.5;
fn at(t: &TownBuilding) -> bool {
    (t.cx - MX).abs() < 0.01
}

#[test]
fn a_flats_building_drawn_as_its_look_says_its_real_storeys_lit_as_homes_open_the_games_own() {
    let w = world(&real_town_json());
    let (planner, base, opts) = (HousePlanner::new(), StreetBase::new(&w), options());
    let mut street = TownStreet::new(&planner, &w, &base, &opts, Mode::Game, None);
    let id = chunk_at(MX, MZ);
    let plan = street.chunk(id, NO_FOCUS);
    let mine: Vec<&TownBuilding> = plan
        .buildings
        .iter()
        .map(|(t, _)| t)
        .filter(|t| at(t))
        .collect();
    assert_eq!(mine.len(), 1);
    let t = mine[0];
    close(t.w, 17.14, 2);
    close(t.d, 9.14, 2);
    close(t.top - t.floor, 6.0, 6);
    assert_eq!(
        (t.roof, t.style, t.home),
        (RoofKind::Flat, style(BuildingUse::Flats).0, true)
    );
    assert!(
        plan.silhouettes
            .parts
            .iter()
            .any(|p| p.name == "buildingRender" || p.name == "silhouetteBrick")
    );
    let k: Vec<[f64; 2]> = knobs(plan.silhouettes.part("silhouetteTrim"))
        .into_iter()
        .filter(|[_, z]| *z > 17.0)
        .collect();
    assert_eq!(k.len(), 16);
    for [x, _] in k {
        assert!((x - 13.5).abs() < 1.0);
    }
    assert!(
        !street
            .chunk(id, BUILDING)
            .buildings
            .iter()
            .any(|(t, _)| at(t))
    );
    let far = street
        .town_houses(NO_FOCUS)
        .into_iter()
        .find(|h| h.1.id == BUILDING)
        .unwrap();
    assert_eq!(
        far.4,
        Some(LotDress {
            look: LotLook {
                use_: BuildingUse::Flats,
                storeys: 2.0,
                roof: RoofShape::Flat,
                look: 3.0
            },
            hours: None,
            flats: true
        })
    );
    let (_, geo) = street.far_chunk(id, NO_FOCUS).unwrap();
    let mut top = f64::NEG_INFINITY;
    for p in geo.pos().chunks(3) {
        if p[0] > 4.5 && p[0] < 22.5 {
            top = top.max(p[1]);
        }
    }
    close(top, 6.0 + 0.7, 2);
}

#[test]
fn a_homes_lot_has_no_look_a_look_taller_than_the_building_comes_down_to_its_real_storeys() {
    let mut home = real_town_json();
    home["plots"][0]["kind"] = json!("home");
    assert!(lot_dresses(&world(&home)).is_empty());
    let mut tall = real_town_json();
    tall["meta"]["lotLooks"] =
        json!({ "0": { "use": "flats", "storeys": 3, "roof": "flat", "look": 3 } });
    let w = world(&tall);
    let (planner, base, opts) = (HousePlanner::new(), StreetBase::new(&w), options());
    let mut street = TownStreet::new(&planner, &w, &base, &opts, Mode::Game, None);
    let plan = street.chunk(chunk_at(MX, MZ), NO_FOCUS);
    let t = &plan.buildings.iter().find(|(t, _)| at(t)).unwrap().0;
    close(t.top - t.floor, 6.0, 6);
}

#[test]
fn a_shop_with_flats_over_it_its_own_door_and_the_flats_beside_it_lit_by_its_hours_and_its_flats() {
    let mut v = real_town_json();
    v["plots"][0]["public"] = json!(true);
    v["plots"][0]["kind"] = json!("shop");
    v["openings"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "axis": "h", "x": 7, "z": 17, "kind": "door" }));
    v["meta"]["lotLooks"] =
        json!({ "0": { "use": "shop", "storeys": 2, "roof": "flat", "look": 3 } });
    v["meta"]["places"] = json!([{ "name": "Mill Stores", "kind": "shop", "x": 13.5, "z": 17.5, "plot": 0, "hours": { "open": 540, "close": 1080, "days": 127 }, "area": 0 }]);
    let w = world(&v);
    let hours = Hours {
        open: 540.0,
        close: 1080.0,
        days: 127.0,
    };
    assert_eq!(
        lot_dresses(&w)
            .into_iter()
            .find(|(p, _)| *p == BUILDING)
            .map(|(_, d)| d),
        Some(LotDress {
            look: LotLook {
                use_: BuildingUse::Shop,
                storeys: 2.0,
                roof: RoofShape::Flat,
                look: 3.0
            },
            hours: Some(hours),
            flats: true
        })
    );
    let (planner, base, opts) = (HousePlanner::new(), StreetBase::new(&w), options());
    let mut street = TownStreet::new(&planner, &w, &base, &opts, Mode::Game, None);
    let plan = street.chunk(chunk_at(MX, MZ), NO_FOCUS);
    let t = &plan.buildings.iter().find(|(t, _)| at(t)).unwrap().0;
    assert_eq!(
        (t.flats, t.hours.as_ref().map(|h| h.open)),
        (true, Some(540.0))
    );
    let k: Vec<[f64; 2]> = knobs(plan.silhouettes.part("silhouetteTrim"))
        .into_iter()
        .filter(|[_, z]| *z > 17.0)
        .collect();
    assert_eq!(k.len(), 32);
    assert_eq!(k.iter().filter(|[x, _]| (x - 7.5).abs() < 1.0).count(), 16);
}

#[test]
fn its_look_changed_plans_only_its_chunk_again() {
    let w = world(&real_town_json());
    let mut next = real_town_json();
    next["meta"]["lotLooks"] =
        json!({ "0": { "use": "flats", "storeys": 2, "roof": "hip", "look": 3 } });
    let next = world(&next);
    let (planner, base, opts) = (HousePlanner::new(), StreetBase::new(&w), options());
    let mut street = TownStreet::new(&planner, &w, &base, &opts, Mode::Game, None);
    let ids = street.chunk_ids();
    let before: Vec<String> = ids.iter().map(|&c| street.chunk_key(c, NO_FOCUS)).collect();
    street.set_world(&next);
    let changed: Vec<f64> = ids
        .iter()
        .zip(&before)
        .filter(|(c, k)| street.chunk_key(**c, NO_FOCUS) != **k)
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(changed, vec![chunk_at(MX, MZ)]);
}

#[test]
fn a_church_tower_stands_at_the_same_end_far_off_as_near() {
    // Rotate the building so its front faces -x (side 3) or +x (side 2): near puts the tower over
    // the door; far (`tower_of` / `far_chunk` / `church_tower_end`) must choose the same end.
    for (door_x, facing) in [(5, 1.0), (22, 3.0)] {
        let mut town = real_town_json();
        town["openings"] = json!([{ "axis": "v", "x": door_x, "z": 12, "kind": "door" }]);
        town["meta"]["facing"] = json!([facing]);
        // Pick a look index whose seed would put the tower at the opposite end if ignored.
        for look_ix in 0..8 {
            town["meta"]["lotLooks"] =
                json!({ "0": { "use": "church", "storeys": 1, "roof": "gable", "look": look_ix } });
            let w = world(&town);
            let (planner, base, opts) = (HousePlanner::new(), StreetBase::new(&w), options());
            let mut street = TownStreet::new(&planner, &w, &base, &opts, Mode::Game, None);
            let id = chunk_at(MX, MZ);
            let plan = street.chunk(id, NO_FOCUS);
            let near_t = &plan.buildings.iter().find(|(t, _)| at(t)).unwrap().0;
            let near_tower = tower_of(near_t);
            let houses = street.town_houses(NO_FOCUS);
            let (_, plot, _, _, dress) = houses.iter().find(|h| h.1.id == BUILDING).unwrap();
            let end = street.church_tower_end(plot.id, dress.as_ref());
            assert_eq!(end, near_t.tower_end);
            let expected_sign = if door_x == 5 { -1.0 } else { 1.0 };
            assert!((near_tower.cx - near_t.cx) * expected_sign > 0.0);
        }
    }
}
