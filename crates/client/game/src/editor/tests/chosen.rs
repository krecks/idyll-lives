//! `chosenBuilding.test.ts` (13 cases): what a click on a building chooses, a building of flats' card, a place's card line
//! and who is inside; the same cases and values, on the same hand-made towns (the real town's: its plots, flats and
//! households, `tests/fixtures/realTown.ts`).

use std::collections::HashMap;
use std::sync::Arc;

use client_base::content_types_b::HomePrice;
use client_base::protocol_town::{
    FlatInfo, Hours, HouseholdInfo, PlaceKind, PlotInfo, PlotKind, TownPlace,
};
use client_base::protocol_ui::SimView;
use client_base::render_types::BuildingHit;
use client_logic::game_state::{Chosen, ChosenKind};
use client_logic::place::{Lots, PlaceHousehold};
use client_ui::screens::town::places::{FLAT_FLOOR, homes_for_sale};
use client_ui::screens::town::tags::TagWorld;
use serde_json::json;

use super::super::chosen::*;

fn plot(
    id: f64,
    name: &str,
    public: bool,
    house: Option<[f64; 4]>,
    storeys: Option<f64>,
) -> PlotInfo {
    PlotInfo {
        id,
        name: name.into(),
        x: id * 20.0,
        z: 0.0,
        w: 16.0,
        d: 20.0,
        public,
        entry: None,
        house,
        roof: None,
        storeys,
        hours: None,
        kind: None,
    }
}

fn place(
    name: &str,
    kind: PlaceKind,
    x: f64,
    z: f64,
    work: &[&str],
    area: f64,
    plot: f64,
) -> TownPlace {
    TownPlace {
        name: name.into(),
        kind,
        x,
        z,
        plot,
        hours: None,
        work: Some(work.iter().map(|s| s.to_string()).collect()),
        area,
    }
}

fn hh(name: &str, plot: f64) -> PlaceHousehold {
    PlaceHousehold {
        name: name.into(),
        plot: Some(plot),
    }
}

fn places() -> Vec<TownPlace> {
    vec![
        place(
            "Bakery",
            PlaceKind::Shop,
            45.0,
            5.0,
            &["culinary"],
            0.0,
            2.0,
        ),
        place(
            "Town Offices",
            PlaceKind::Office,
            100.0,
            100.0,
            &["business"],
            0.0,
            3.0,
        ),
    ]
}

fn plots() -> Vec<PlotInfo> {
    vec![
        plot(
            0.0,
            "1 Mill Lane",
            false,
            Some([2.0, 2.0, 12.0, 14.0]),
            Some(2.0),
        ),
        plot(1.0, "2 Mill Lane", false, None, None),
        plot(2.0, "Bakery", true, None, None),
    ]
}

const BUILDING: f64 = 0.0;
const FLATS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];
const STOREY: f64 = 40.0;

/// The real town's plots, flats and households (`fixtures/realTown.ts`).
fn real_town() -> (Vec<PlotInfo>, Vec<FlatInfo>, Vec<HouseholdInfo>) {
    let flats = FLATS
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let (left, storey) = (i % 2 == 0, (i / 2) as f64);
            FlatInfo {
                id,
                of: BUILDING,
                storey,
                x: if left { 5.0 } else { 15.0 },
                z: 8.0,
                w: 7.0,
                d: 9.0,
                name: format!("Flat {id}, Mill Court"),
                door: [if left { 12.0 } else { 14.0 }, 15.0 + storey * STOREY],
            }
        })
        .collect();
    let plots = vec![PlotInfo {
        id: BUILDING,
        name: "Mill Court".into(),
        x: 4.0,
        z: 4.0,
        w: 20.0,
        d: 26.0,
        public: false,
        entry: Some([13.5, 17.5]),
        house: Some([5.0, 8.0, 22.0, 17.0]),
        roof: None,
        storeys: Some(2.0),
        hours: None,
        kind: Some(PlotKind::Flats),
    }];
    let households = [
        ("Ash", 1.0, true),
        ("Birch", 2.0, false),
        ("Cole", 3.0, false),
        ("Dale", 4.0, false),
    ]
    .iter()
    .enumerate()
    .map(|(id, (n, p, player))| HouseholdInfo {
        id: id as f64,
        name: n.to_string(),
        plot: Some(*p),
        player: *player,
    })
    .collect();
    (plots, flats, households)
}

fn named(id: f64, kind: ChosenKind, title: &str) -> Chosen {
    let _ = id;
    Chosen {
        kind,
        title: title.into(),
        detail: String::new(),
    }
}

fn blank(kind: ChosenKind) -> Chosen {
    named(0.0, kind, "")
}

mod what_a_click_chooses {
    use super::*;

    #[test]
    fn a_neighbours_house_the_households_lot_its_icon_a_house_its_pin_over_the_house() {
        let (places, plots) = (places(), plots());
        let households = [hh("Hart", 0.0), hh("Lowe", 1.0)];
        let t = ChosenTown {
            places: &places,
            plots: &plots,
            flats: None,
            households: &households,
        };
        let c = chosen_of(&BuildingHit::Lot { plot: 1.0 }, &t).unwrap();
        assert_eq!(
            c,
            Chosen {
                kind: ChosenKind::Home { plot: 1.0 },
                title: "The Lowes".into(),
                detail: String::new()
            }
        );
        assert_eq!(chosen_icon(&c, &places), "icon.ui.home");
        let home = chosen_of(&BuildingHit::Lot { plot: 0.0 }, &t).unwrap();
        assert_eq!(
            chosen_anchor(&home, &places, &plots),
            Some(Anchor {
                x: 7.0,
                z: 8.0,
                lift: 9.0
            })
        );
    }

    #[test]
    fn a_public_lot_its_places_card_with_its_lot_to_look_inside() {
        let (places, plots) = (places(), plots());
        let households = [hh("Hart", 0.0), hh("Lowe", 1.0)];
        let t = ChosenTown {
            places: &places,
            plots: &plots,
            flats: None,
            households: &households,
        };
        assert_eq!(
            chosen_of(&BuildingHit::Lot { plot: 2.0 }, &t),
            Some(Chosen {
                kind: ChosenKind::Place {
                    place: 0.0,
                    plot: Some(2.0)
                },
                title: "Bakery".into(),
                detail: String::new()
            })
        );
    }
}

mod flats_card {
    use super::*;

    fn rates() -> HomePrice {
        serde_json::from_value(
            json!({ "perTile": 10, "perFloorTile": 100, "furniture": 0, "round": 10 }),
        )
        .unwrap()
    }

    fn taken(households: &[HouseholdInfo]) -> Vec<Option<f64>> {
        households.iter().map(|h| h.plot).collect()
    }

    #[test]
    fn the_building_its_card_its_icon_a_home_its_pin_over_its_walls() {
        let (plots, flats, hs) = real_town();
        let households: Vec<PlaceHousehold> =
            hs.iter().map(|h| hh(&h.name, h.plot.unwrap())).collect();
        let t = ChosenTown {
            places: &[],
            plots: &plots,
            flats: Some(&flats),
            households: &households,
        };
        let c = chosen_of(&BuildingHit::Lot { plot: BUILDING }, &t).unwrap();
        assert_eq!(
            c,
            Chosen {
                kind: ChosenKind::Flats { plot: BUILDING },
                title: "Mill Court".into(),
                detail: String::new()
            }
        );
        assert_eq!(chosen_icon(&c, &[]), "icon.ui.home");
        assert_eq!(
            chosen_anchor(&c, &[], &plots),
            Some(Anchor {
                x: 13.5,
                z: 12.5,
                lift: 9.0
            })
        );
    }

    #[test]
    fn its_flats_by_storey_each_with_who_lives_there_or_for_sale_and_its_price() {
        let (plots, flats, hs) = real_town();
        let left: Vec<HouseholdInfo> = hs
            .iter()
            .filter(|h| h.plot != Some(FLATS[3]))
            .cloned()
            .collect();
        let sale = homes_for_sale(&plots, &taken(&left), Some(&rates()), &flats);
        assert_eq!(
            sale.iter().map(|h| h.plot).collect::<Vec<_>>(),
            vec![FLATS[3]]
        );
        let households: Vec<PlaceHousehold> =
            left.iter().map(|h| hh(&h.name, h.plot.unwrap())).collect();
        let t = ChosenTown {
            places: &[],
            plots: &plots,
            flats: Some(&flats),
            households: &households,
        };
        let rows = flat_rows(BUILDING, &t, &sale);
        let got: Vec<(f64, &str, f64, Option<&str>)> = rows
            .iter()
            .map(|r| (r.plot, r.name.as_str(), r.storey, r.who.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                (1.0, "Flat 1", 0.0, Some("The Ashs")),
                (2.0, "Flat 2", 0.0, Some("The Birchs")),
                (3.0, "Flat 3", 1.0, Some("The Coles")),
                (4.0, "Flat 4", 1.0, None),
            ]
        );
        // (The lot of 520 m² shared by four flats, and its own 63 m² at a flat's rate.)
        assert_eq!(
            rows[3].price,
            Some(client_base::js::round((10.0 * 130.0 + FLAT_FLOOR * 100.0 * 63.0) / 10.0) * 10.0)
        );
        assert!(rows[..3].iter().all(|r| r.price.is_none()));
        assert_eq!(flats_detail(&rows), "4 flats · 1 for sale");
        assert_eq!(flats_detail(&rows[..3]), "3 flats");
    }

    #[test]
    fn a_place_with_flats_over_it_is_the_places_card_its_flats_listed_alike() {
        let (plots, flats, hs) = real_town();
        let shop = place(
            "Corner Shop",
            PlaceKind::Shop,
            13.0,
            30.0,
            &["retail"],
            0.0,
            BUILDING,
        );
        let mixed_plots = vec![PlotInfo {
            public: true,
            kind: Some(PlotKind::Shop),
            ..plots[0].clone()
        }];
        let households: Vec<PlaceHousehold> =
            hs.iter().map(|h| hh(&h.name, h.plot.unwrap())).collect();
        let shops = [shop];
        let t = ChosenTown {
            places: &shops,
            plots: &mixed_plots,
            flats: Some(&flats),
            households: &households,
        };
        assert_eq!(
            chosen_of(&BuildingHit::Lot { plot: BUILDING }, &t),
            Some(Chosen {
                kind: ChosenKind::Place {
                    place: 0.0,
                    plot: Some(BUILDING)
                },
                title: "Corner Shop".into(),
                detail: String::new()
            })
        );
        assert_eq!(flat_rows(BUILDING, &t, &[]).len(), 4);
        // (Over a place the land is shared with the place too: five shares of the 520 m².)
        let left: Vec<HouseholdInfo> = hs
            .iter()
            .filter(|h| h.plot != Some(FLATS[3]))
            .cloned()
            .collect();
        let sale = homes_for_sale(&mixed_plots, &taken(&left), Some(&rates()), &flats);
        assert_eq!(
            sale.iter().map(|h| (h.plot, h.price)).collect::<Vec<_>>(),
            vec![(
                FLATS[3],
                client_base::js::round((10.0 * 104.0 + FLAT_FLOOR * 100.0 * 63.0) / 10.0) * 10.0
            )]
        );
    }

    #[test]
    fn inside_those_in_its_flats_its_hall_and_its_yard() {
        let (plots, flats, hs) = real_town();
        let sim = |id: f64, plot: Option<f64>| -> Arc<SimView> {
            Arc::new(sim_view(id, 9.0, plot, None, false))
        };
        let sims = [
            sim(1.0, Some(FLATS[0])),
            sim(2.0, Some(BUILDING)),
            sim(3.0, Some(FLATS[2])),
            sim(4.0, None),
        ];
        let w = world(&sims, &hs, &plots, Some(&flats), &[]);
        let yours = HashMap::from([(3u64, "Cara".to_string())]);
        assert_eq!(
            who_is_in(&blank(ChosenKind::Flats { plot: BUILDING }), &w, &yours),
            Some(Inside {
                names: vec!["Cara".into()],
                others: 2
            })
        );
        assert_eq!(
            who_is_in(
                &blank(ChosenKind::Home { plot: FLATS[0] }),
                &w,
                &HashMap::new()
            ),
            Some(Inside {
                names: vec![],
                others: 1
            })
        );
    }
}

/// A resident as `chosenBuilding.test.ts` makes one.
fn sim_view(
    id: f64,
    household: f64,
    plot: Option<f64>,
    away_until: Option<f64>,
    job: bool,
) -> SimView {
    serde_json::from_value(json!({
        "id": id, "detail": false, "name": format!("S{id}"), "household": household, "traits": [], "perks": [],
        "plot": plot, "awayUntil": away_until, "visiting": null,
        "job": if job { json!({ "index": 0, "career": "", "careerLabel": "", "category": "business", "title": "", "level": 0, "levels": 1,
            "grade": null, "gradeLabel": null, "performance": 0, "shiftPerformance": 0, "shiftsToFullBar": null, "shiftMood": 0, "pay": 0,
            "payPerHour": 0, "weeklyPay": 0, "days": [0, 1, 2, 3, 4], "standardDays": [0, 1, 2, 3, 4], "workweek": null, "fit": 0, "requires": [], "next": null, "nextTitle": null, "startHour": 9, "hours": 8 }) } else { json!(null) },
        "needs": [], "mood": 0, "emotion": null, "feelings": [], "actions": [], "skills": []
    }))
    .expect("a resident")
}

fn world<'a>(
    sims: &'a [Arc<SimView>],
    households: &'a [HouseholdInfo],
    plots: &'a [PlotInfo],
    flats: Option<&'a [FlatInfo]>,
    places: &'a [TownPlace],
) -> TagWorld<'a> {
    static TIME: fn(f64) -> String = |m| format!("{m}");
    static GONE: fn(f64) -> Option<bool> = |_| Some(false);
    static GENDER: fn(f64) -> Option<String> = |_| Some("female".into());
    static PUPIL: fn(Option<&str>) -> bool = |_| false;
    TagWorld {
        sims: sims.iter().collect(),
        roster_gone: &GONE,
        gender: &GENDER,
        households,
        lots: Lots { plots, flats },
        relationships: &[],
        places,
        minute: 600.0,
        weekday: 0.0,
        time: &TIME,
        days: &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        pupil: &PUPIL,
        areas: &[],
    }
}

mod place_line {
    use super::*;

    fn t(m: f64) -> String {
        format!("{:02}:{:02}", (m / 60.0).floor(), m % 60.0)
    }
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

    fn fire() -> TownPlace {
        place(
            "Ashby Fire Station",
            PlaceKind::Workshop,
            0.0,
            0.0,
            &["firefighter"],
            0.0,
            4.0,
        )
    }
    fn hall() -> TownPlace {
        place(
            "Millbrook Village Hall",
            PlaceKind::Office,
            0.0,
            0.0,
            &["politics"],
            1.0,
            5.0,
        )
    }
    fn school() -> TownPlace {
        place(
            "Ashby School",
            PlaceKind::School,
            0.0,
            0.0,
            &["education"],
            0.0,
            6.0,
        )
    }

    #[test]
    fn a_civic_place_says_what_it_is_a_villages_hall_its_village_hall_a_shop_or_an_office_its_name_alone()
     {
        assert_eq!(place_label(Some(&fire())), "Fire station");
        assert_eq!(place_label(Some(&hall())), "Village hall");
        let town_hall = TownPlace {
            name: "Ashby Town Hall".into(),
            area: 0.0,
            ..hall()
        };
        assert_eq!(place_label(Some(&town_hall)), "Town hall");
        let ps = places();
        assert_eq!(place_label(Some(&ps[0])), "");
        assert_eq!(place_label(Some(&ps[1])), "");
        assert_eq!(place_label(None), "");
    }

    #[test]
    fn then_whether_it_is_open_and_till_when_or_when_it_opens() {
        let shift = Hours {
            open: 7.0 * 60.0,
            close: 17.0 * 60.0,
            days: 127.0,
        };
        assert_eq!(
            place_detail(Some(&fire()), Some(&shift), 10.0 * 60.0, 0.0, &t, &DAYS),
            "Fire station · open till 17:00"
        );
        let term = Hours {
            open: 8.0 * 60.0,
            close: 16.0 * 60.0,
            days: 31.0,
        };
        assert_eq!(
            place_detail(Some(&school()), Some(&term), 12.0 * 60.0, 5.0, &t, &DAYS),
            "School · closed · opens Mon 08:00"
        );
        let ps = places();
        let day = Hours {
            open: 9.0 * 60.0,
            close: 18.0 * 60.0,
            days: 127.0,
        };
        assert_eq!(
            place_detail(Some(&ps[0]), Some(&day), 10.0 * 60.0, 0.0, &t, &DAYS),
            "open till 18:00"
        );
        assert_eq!(
            place_detail(Some(&ps[0]), None, 10.0 * 60.0, 0.0, &t, &DAYS),
            ""
        );
    }

    #[test]
    fn a_place_lot_is_a_place_visit_and_look_inside_go_to_its_lot() {
        let mut ps = places();
        ps.push(school());
        let mut pl = plots();
        pl.extend([
            plot(3.0, "x", false, None, None),
            plot(4.0, "x", false, None, None),
            plot(5.0, "x", false, None, None),
            plot(6.0, "Ashby School", true, None, None),
        ]);
        let households = [hh("Hart", 0.0), hh("Lowe", 1.0)];
        let t2 = ChosenTown {
            places: &ps,
            plots: &pl,
            flats: None,
            households: &households,
        };
        let c = chosen_of(&BuildingHit::Lot { plot: 6.0 }, &t2).unwrap();
        assert_eq!(
            c,
            Chosen {
                kind: ChosenKind::Place {
                    place: 2.0,
                    plot: Some(6.0)
                },
                title: "Ashby School".into(),
                detail: String::new()
            }
        );
        assert_eq!(chosen_icon(&c, &ps), "icon.career.education");
    }
}

mod inside {
    use super::*;

    fn the_world<'a>(
        sims: &'a [Arc<SimView>],
        hs: &'a [HouseholdInfo],
        pl: &'a [PlotInfo],
        ps: &'a [TownPlace],
        flats: Option<&'a [FlatInfo]>,
    ) -> TagWorld<'a> {
        world(sims, hs, pl, flats, ps)
    }

    fn households() -> Vec<HouseholdInfo> {
        vec![
            HouseholdInfo {
                id: 0.0,
                name: "Hart".into(),
                plot: Some(0.0),
                player: true,
            },
            HouseholdInfo {
                id: 1.0,
                name: "Lowe".into(),
                plot: Some(1.0),
                player: false,
            },
        ]
    }

    fn s(id: f64, plot: Option<f64>) -> SimView {
        sim_view(id, 1.0, plot, None, false)
    }

    #[test]
    fn in_a_house_those_on_its_lot_yours_by_name_not_those_away_at_work() {
        let sims: Vec<Arc<SimView>> = vec![
            Arc::new(s(1.0, Some(1.0))),
            Arc::new(s(2.0, Some(1.0))),
            Arc::new(SimView {
                household: 0.0,
                name: "Mika".into(),
                ..s(3.0, Some(1.0))
            }),
            Arc::new(sim_view(4.0, 1.0, None, Some(1000.0), true)),
        ];
        let (hs, pl, ps) = (households(), plots(), places());
        let w = the_world(&sims, &hs, &pl, &ps, None);
        let inside = who_is_in(
            &blank(ChosenKind::Home { plot: 1.0 }),
            &w,
            &HashMap::from([(3u64, "Mika".to_string())]),
        )
        .unwrap();
        assert_eq!(
            inside,
            Inside {
                names: vec!["Mika".into()],
                others: 2
            }
        );
        assert_eq!(inside_text(&inside), "Mika and 2 others inside");
    }

    #[test]
    fn at_an_office_those_working_there_as_the_place_tags_count_them() {
        let sims: Vec<Arc<SimView>> = vec![
            Arc::new(sim_view(4.0, 1.0, None, Some(1000.0), true)),
            Arc::new(s(5.0, None)),
        ];
        let (hs, pl, ps) = (households(), plots(), places());
        let w = the_world(&sims, &hs, &pl, &ps, None);
        let inside = who_is_in(
            &blank(ChosenKind::Place {
                place: 1.0,
                plot: None,
            }),
            &w,
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            inside,
            Inside {
                names: vec![],
                others: 1
            }
        );
        assert_eq!(inside_text(&inside), "1 person inside");
    }

    #[test]
    fn at_a_shop_with_flats_over_it_those_in_the_shop_and_those_at_home_in_its_flats() {
        let flat = |id: f64| FlatInfo {
            id,
            of: 2.0,
            storey: 1.0,
            x: 40.0,
            z: 0.0,
            w: 8.0,
            d: 10.0,
            name: format!("Flat {}, Bakery", id - 2.0),
            door: [44.0, 30.0],
        };
        let flats = [flat(3.0), flat(4.0)];
        let sims: Vec<Arc<SimView>> = vec![
            Arc::new(s(1.0, Some(2.0))),
            Arc::new(SimView {
                household: 2.0,
                ..s(2.0, Some(3.0))
            }),
            Arc::new(SimView {
                household: 0.0,
                name: "Mika".into(),
                ..s(3.0, Some(4.0))
            }),
            Arc::new(SimView {
                household: 2.0,
                ..sim_view(4.0, 2.0, Some(3.0), Some(900.0), true)
            }),
            Arc::new(s(5.0, Some(1.0))),
        ];
        let mut hs = households();
        hs.push(HouseholdInfo {
            id: 2.0,
            name: "Upton".into(),
            plot: Some(3.0),
            player: false,
        });
        let (pl, ps) = (plots(), places());
        let w = the_world(&sims, &hs, &pl, &ps, Some(&flats));
        let inside = who_is_in(
            &blank(ChosenKind::Place {
                place: 0.0,
                plot: Some(2.0),
            }),
            &w,
            &HashMap::from([(3u64, "Mika".to_string())]),
        )
        .unwrap();
        assert_eq!(
            inside,
            Inside {
                names: vec!["Mika".into()],
                others: 2
            }
        );
    }

    #[test]
    fn a_person_says_nothing_an_empty_building_nobody() {
        let (hs, pl, ps) = (households(), plots(), places());
        let w = the_world(&[], &hs, &pl, &ps, None);
        assert_eq!(
            who_is_in(
                &blank(ChosenKind::Person {
                    sim: 1.0,
                    plot: None
                }),
                &w,
                &HashMap::new()
            ),
            None
        );
        assert_eq!(
            inside_text(&Inside {
                names: vec![],
                others: 0
            }),
            "Nobody inside now"
        );
        assert_eq!(
            inside_text(&Inside {
                names: vec!["Mika".into(), "Ines".into()],
                others: 0
            }),
            "Mika and Ines inside"
        );
    }
}
