//! The tests of `ui/homes.ts` and `ui/newGame.ts`: `homes.test.ts` (4), `householdOffer.test.ts` (5), `moveIn.test.ts` (9).
//! The same cases and values, on the shipped content and the same worlds (`generate_world`, the same seeds).

use std::sync::{Arc, OnceLock};

use client_base::noise::mulberry32;
use client_base::protocol_town::TownArea;
use client_base::protocol_town::{TownAreaKind, TownSize, Villages};
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_worldgen::flats::{flat_name, flats_template};
use client_worldgen::household::{random_household, residents_of};
use client_worldgen::macro_::generate_world;
use client_worldgen::people::{
    FILL_CAP, FillTier, People, homes_of, households_at_most, keep_for_sale, offered,
    people_streams, populate,
};
use client_worldgen::price::flat_price;
use client_worldgen::shipped::{content, palettes, templates};
use client_worldgen::town::{AssembleOptions, EMPTY_LOT, assemble_town, flats_id_of};
use client_worldgen::town_types::{Facing, LotSize, NeighbourhoodDraft, PlotSlot, SlotKind};
use client_worldgen::world_options::PartialWorldOptions;

use crate::homes::*;
use crate::new_game::*;

fn world(seed: f64, town: TownSize, villages: Villages) -> NeighbourhoodDraft {
    generate_world(
        content(),
        templates(),
        "country",
        seed,
        None,
        &mut |_| {},
        &PartialWorldOptions {
            town: Some(town),
            villages: Some(villages),
            ..Default::default()
        },
        None,
    )
    .expect("a world")
}

/// A hamlet whose centre has flats over its shops and a building of flats.
fn hamlet() -> &'static NeighbourhoodDraft {
    static H: OnceLock<NeighbourhoodDraft> = OnceLock::new();
    H.get_or_init(|| world(4242.0, TownSize::Hamlet, Villages::None))
}

fn populated(town: &NeighbourhoodDraft, count: Option<f64>, seed: f64) -> NeighbourhoodDraft {
    populate(
        content(),
        palettes(),
        templates(),
        town,
        count,
        People::Streams(&people_streams(seed)),
    )
}

// ---- homes.test.ts ----------------------------------------------------------------------------------

fn lot(index: usize, area: f64) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: if index == 3 {
            SlotKind::Flats
        } else {
            SlotKind::House
        },
        area: Some(area),
        template: "maple".into(),
        name: format!("Lot {index}"),
        x: index as f64 * 20.0,
        z: 0.0,
        facing: Facing::North,
        lot: Some(LotSize::Small),
        w: None,
        d: None,
        garden: None,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    }
}

fn offer(
    slot: usize,
    price: f64,
    flat: Option<usize>,
    storey: Option<f64>,
    area: f64,
) -> HomeOffer {
    let home = HomeRef { slot, flat };
    HomeOffer {
        home,
        key: home_key(home),
        lot: lot(slot, area),
        name: match flat {
            None => format!("Lot {slot}"),
            Some(f) => format!("Flat {}, Lot {slot}", f + 1),
        },
        storey,
        bedrooms: 1.0,
        price,
    }
}

fn the_homes() -> Vec<HomeOffer> {
    vec![
        offer(1, 90_000.0, None, None, 0.0),
        offer(2, 40_000.0, None, None, 0.0),
        offer(3, 30_000.0, Some(2), Some(1.0), 0.0),
        offer(3, 25_000.0, Some(0), Some(0.0), 0.0),
        offer(3, 50_000.0, Some(1), Some(1.0), 0.0),
        offer(4, 10_000.0, None, None, 1.0),
        offer(5, 70_000.0, None, None, 0.0),
    ]
}

mod homes {
    use super::*;

    #[test]
    fn the_homes_are_the_houses_and_every_flat_each_flat_named_as_the_game_names_it_on_its_storey_at_its_price()
     {
        let (c, t) = (content(), templates());
        let all = home_offers(c, t, hamlet());
        let flats: Vec<&HomeOffer> = all.iter().filter(|h| h.home.flat.is_some()).collect();
        assert!(!flats.is_empty());
        assert!(
            all.iter()
                .filter(|h| h.home.flat.is_none())
                .all(|h| h.lot.kind == SlotKind::House && h.name == h.lot.name)
        );
        assert_eq!(
            all.iter()
                .map(|h| h.key.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            all.len()
        );
        for f in &flats {
            let id = flats_id_of(&f.lot).to_string();
            let b = flats_template(t, &id, &[]).unwrap();
            let flat = f.home.flat.unwrap();
            assert!(f.lot.kind == SlotKind::Flats || f.lot.kind == SlotKind::Shop);
            assert_eq!(f.name, flat_name(&f.lot.name, flat));
            assert_eq!(f.name, format!("Flat {}, {}", flat + 1, f.lot.name));
            assert_eq!(f.storey, Some(b.units[flat].storey));
            assert!(f.storey.unwrap() >= 0.0);
            assert_eq!(f.bedrooms, b.units[flat].bedrooms);
            assert_eq!(f.price, flat_price(c, t, &id, flat));
            assert_eq!(f.key, home_key(f.home));
        }
        // (The flats over a place are upstairs, and every flat has a price.)
        assert!(
            flats
                .iter()
                .filter(|f| f.lot.kind == SlotKind::Shop)
                .all(|f| f.storey.unwrap_or(0.0) >= 1.0)
        );
        assert!(flats.iter().all(|f| f.price > 0.0));
        assert_eq!(storey_name(0.0), "Ground floor");
        assert_eq!(storey_name(2.0), "Floor 2");
    }

    #[test]
    fn a_flat_lived_in_is_not_for_sale_its_buildings_other_flats_are_a_house_lived_in_is_not() {
        let (c, t) = (content(), templates());
        let town = populated(hamlet(), None, 2026.0);
        let sale = homes_for_sale(c, t, &town);
        let keys: std::collections::BTreeSet<&str> = sale.iter().map(|h| h.key.as_str()).collect();
        for h in &town.households {
            assert!(
                !keys.contains(
                    home_key(HomeRef {
                        slot: h.slot as usize,
                        flat: h.flat.map(|f| f as usize)
                    })
                    .as_str()
                )
            );
        }
        assert!(sale.iter().all(|h| !lived_in(&town, h.home)));
        assert_eq!(
            sale.len() + town.households.len(),
            home_offers(c, t, &town).len()
        );
        // A household in one flat of a building: that flat is not for sale, the building's others are.
        let flat = home_offers(c, t, hamlet())
            .into_iter()
            .find(|h| {
                h.home.flat.is_some()
                    && flats_template(t, flats_id_of(&h.lot), &[])
                        .unwrap()
                        .units
                        .len()
                        > 1
            })
            .unwrap();
        let one = NeighbourhoodDraft {
            households: vec![client_worldgen::town_types::DraftHousehold {
                household: town.households[0].household.clone(),
                slot: flat.home.slot as f64,
                flat: flat.home.flat.map(|f| f as f64),
            }],
            ..hamlet().clone()
        };
        let left = homes_for_sale(c, t, &one);
        assert!(!left.iter().any(|h| h.key == flat.key));
        assert_eq!(
            left.iter()
                .filter(|h| h.home.slot == flat.home.slot)
                .count(),
            flats_template(t, flats_id_of(&flat.lot), &[])
                .unwrap()
                .units
                .len()
                - 1
        );
        assert!(!same_home(
            Some(flat.home),
            Some(HomeRef::house(flat.home.slot))
        ));
    }

    fn keys(rows: &[HomeOffer]) -> Vec<String> {
        rows.iter().map(|h| h.key.clone()).collect()
    }

    #[test]
    fn the_list_their_own_home_first_the_main_towns_before_a_villages_cheapest_first_a_buildings_flats_together_by_storey()
     {
        let homes = the_homes();
        assert_eq!(
            keys(&home_rows(&homes, None)),
            vec!["3:0", "3:1", "3:2", "2", "5", "1", "4"]
        );
        // Their own flat first; the building's other flats where its cheapest of them comes.
        assert_eq!(
            keys(&home_rows(&homes, Some(HomeRef::flat(3, 1)))),
            vec!["3:1", "3:0", "3:2", "2", "5", "1", "4"]
        );
        assert_eq!(
            keys(&home_rows(&homes, Some(HomeRef::flat(3, 0)))),
            vec!["3:0", "3:1", "3:2", "2", "5", "1", "4"]
        );
        assert_eq!(
            keys(&home_rows(&homes, Some(HomeRef::house(1))))
                .first()
                .map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn a_click_on_a_building_chooses_its_flat_chosen_already_else_theirs_else_the_cheapest_they_can_afford_else_the_cheapest()
     {
        let homes = the_homes();
        let dear_over = |most: f64| move |h: &HomeOffer| h.price > most;
        let key = |h: Option<&HomeOffer>| h.map(|h| h.key.clone());
        assert_eq!(
            key(home_on_lot(&homes, 3, None, None, &dear_over(1e9))).as_deref(),
            Some("3:0")
        );
        assert_eq!(
            key(home_on_lot(
                &homes,
                3,
                Some(HomeRef::flat(3, 1)),
                None,
                &dear_over(1e9)
            ))
            .as_deref(),
            Some("3:1")
        );
        assert_eq!(
            key(home_on_lot(
                &homes,
                3,
                Some(HomeRef::house(2)),
                Some(HomeRef::flat(3, 2)),
                &dear_over(1e9)
            ))
            .as_deref(),
            Some("3:2")
        );
        // (Only the dearest within reach.)
        let without: Vec<HomeOffer> = homes.iter().filter(|h| h.key != "3:0").cloned().collect();
        assert_eq!(
            key(home_on_lot(&without, 3, None, None, &dear_over(40_000.0))).as_deref(),
            Some("3:2")
        );
        assert_eq!(
            key(home_on_lot(&homes, 3, None, None, &dear_over(1.0))).as_deref(),
            Some("3:0")
        );
        assert_eq!(
            key(home_on_lot(&homes, 2, None, None, &dear_over(1e9))).as_deref(),
            Some("2")
        );
        assert!(home_on_lot(&homes, 9, None, None, &dear_over(1e9)).is_none());
    }
}

// ---- householdOffer.test.ts -------------------------------------------------------------------------

mod household_offer {
    use super::*;
    use client_worldgen::people::PeopleStreams;
    use client_worldgen::world_code::WorldKind;

    /// A village-sized world with a few villages: enough households for more than one offer.
    fn the_world() -> &'static NeighbourhoodDraft {
        static W: OnceLock<NeighbourhoodDraft> = OnceLock::new();
        W.get_or_init(|| world(5150.0, TownSize::Village, Villages::Few))
    }

    /// What step 3 makes of `code` on `town`: its households and its first offer, as the screen makes them.
    fn step3(
        town: &NeighbourhoodDraft,
        code: &Chosen,
        count: Option<f64>,
    ) -> (NeighbourhoodDraft, Vec<HomeRef>, PeopleStreams) {
        let streams = people_streams(f64::from(people_seed_of(&code.code())));
        let lived = populate(
            content(),
            palettes(),
            templates(),
            town,
            count,
            People::Streams(&streams),
        );
        let offer = offer_page(&lived, &streams, 0);
        (lived, offer, streams)
    }

    fn json<T: serde::Serialize>(v: &T) -> String {
        serde_json::to_string(v).unwrap()
    }

    #[test]
    fn the_same_code_gives_the_same_households_and_the_same_offer_new_neighbours_others() {
        let code = start_code(WorldKind::Country, 5150.0, &PartialWorldOptions::default());
        let (a, b) = (
            step3(the_world(), &code, None),
            step3(the_world(), &code, None),
        );
        assert_eq!(json(&b.0.households), json(&a.0.households));
        assert_eq!(b.1, a.1);
        assert!(a.1.len() >= 10 && a.1.len() <= 30, "{}", a.1.len());
        // (The first offer is the people's own, `offered`, which names each household by its lot.)
        let mut m = a.2.offer();
        let by_household: Vec<f64> = offered(&a.0, &mut || m.next(), None);
        assert_eq!(
            a.1.iter().map(|h| h.slot as f64).collect::<Vec<_>>(),
            by_household
        );
        // A people seed of its own (the dice), carried in the code: other households.
        let seeded = Chosen {
            people_seed: Some(77.0),
            ..code
        };
        let other = step3(the_world(), &seeded, None);
        assert_ne!(json(&other.0.households), json(&a.0.households));
        assert_eq!(step3(the_world(), &seeded, None).1, other.1);
    }

    #[test]
    fn a_code_without_a_people_seed_draws_one_from_the_towns_seed_the_lands_seed_takes_both_away() {
        let code = start_code(WorldKind::River, 1234.0, &PartialWorldOptions::default());
        assert_eq!(
            people_seed_of(&code.code()),
            people_seed_of(&Chosen { ..code }.code())
        );
        let with_town = Chosen {
            town_seed: Some(9.0),
            ..code
        };
        assert_ne!(
            people_seed_of(&with_town.code()),
            people_seed_of(&code.code())
        );
        assert_eq!(
            people_seed_of(&with_town.code()),
            people_seed_of(
                &Chosen {
                    town_seed: Some(9.0),
                    ..code
                }
                .code()
            )
        );
        assert_eq!(
            people_seed_of(
                &Chosen {
                    people_seed: Some(42.0),
                    ..code
                }
                .code()
            ),
            42
        );
        let reseeded = with_seed(
            Chosen {
                people_seed: Some(42.0),
                ..code
            },
            99.0,
        );
        assert_eq!(
            people_seed_of(&reseeded.code()),
            people_seed_of(&Chosen { seed: 99.0, ..code }.code())
        );
    }

    #[test]
    fn the_town_is_lived_in_again_only_when_the_town_or_the_people_seed_changed() {
        let code = start_code(WorldKind::River, 1234.0, &PartialWorldOptions::default());
        let town = town_key("land", &code, None);
        let key = people_key(&town, people_seed_of(&code.code()));
        assert_eq!(
            people_key(&town_key("land", &code, None), people_seed_of(&code.code())),
            key
        );
        assert_ne!(
            people_key(
                &town,
                people_seed_of(
                    &Chosen {
                        people_seed: Some(5.0),
                        ..code
                    }
                    .code()
                )
            ),
            key
        );
        assert_ne!(
            people_key(
                &town_key(
                    "land",
                    &Chosen {
                        town_seed: Some(3.0),
                        ..code
                    },
                    None
                ),
                people_seed_of(&code.code())
            ),
            key
        );
    }

    #[test]
    fn show_others_offers_households_not_shown_yet_the_same_for_the_same_presses_then_starts_again()
    {
        let code = start_code(WorldKind::Country, 5150.0, &PartialWorldOptions::default());
        let (lived, _, streams) = step3(the_world(), &code, None);
        let all = lived.households.len();
        assert!(all > 30);
        let pages: Vec<Vec<HomeRef>> = (0..6).map(|p| offer_page(&lived, &streams, p)).collect();
        assert_eq!(
            pages,
            (0..6)
                .map(|p| offer_page(&lived, &streams, p))
                .collect::<Vec<_>>()
        );
        let mut seen = std::collections::BTreeSet::new();
        let mut fresh = 0;
        for homes in &pages {
            // (A household by its home: a house's lot, or a flat of a building, whose households share its lot.)
            let page: Vec<String> = homes.iter().map(|h| home_key(*h)).collect();
            assert!(!page.is_empty() && page.len() <= 30);
            assert_eq!(
                page.iter().collect::<std::collections::BTreeSet<_>>().len(),
                page.len()
            );
            // (Each press shows only households not shown yet, until fewer than ten are left: then all again.)
            if seen.len() + 10 <= all {
                assert!(page.iter().all(|s| !seen.contains(s)));
                fresh += 1;
            } else {
                seen.clear();
            }
            for s in &page {
                seen.insert(s.clone());
            }
            for s in &page {
                assert!(lived.households.iter().any(|h| home_key(HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize)
                }) == *s));
            }
        }
        // (Checked on more than the first page: the town has households enough for that.)
        assert!(fresh > 1);
    }

    #[test]
    fn the_neighbours_slider_ends_where_the_first_wave_stops() {
        let homes = homes_of(content(), templates(), the_world()).len() as f64;
        let most = households_at_most(homes);
        assert_eq!(most, homes - 6f64.max((homes / 4.0).ceil()));
        let code = start_code(WorldKind::Country, 5150.0, &PartialWorldOptions::default());
        // (A count past it moves in no more.)
        assert!(
            step3(the_world(), &code, Some(most + 5.0))
                .0
                .households
                .len() as f64
                <= most
        );
        assert_eq!(households_at_most(4.0), 0.0);
        assert_eq!(households_at_most(0.0), 0.0);
    }
}

// ---- moveIn.test.ts ---------------------------------------------------------------------------------

mod move_in {
    use super::*;
    use client_base::household_types::HouseholdDraft;

    const SEED: f64 = 2026.0;

    /// A main town of `size` shipped houses on a grid and a village of twelve 400 m off (nothing the generator makes).
    fn grid_town(size: usize) -> NeighbourhoodDraft {
        let kinds = [
            ("maple", LotSize::Small),
            ("willow", LotSize::Medium),
            ("oakridge", LotSize::Large),
        ];
        let mut slots: Vec<PlotSlot> = Vec::new();
        let mut add = |x: f64, z: f64, area: f64| {
            let (template, lot) = kinds[slots.len() % kinds.len()];
            let n = slots.len();
            slots.push(PlotSlot {
                index: n as f64,
                kind: SlotKind::House,
                area: Some(area),
                template: template.into(),
                name: format!("{} Grid Road", n + 1),
                x,
                z,
                facing: Facing::North,
                lot: Some(lot),
                w: None,
                d: None,
                garden: None,
                anchor: None,
                farm: None,
                dress: None,
                upper: None,
            });
        };
        for i in 0..size {
            add(
                40.0 + (i % 10) as f64 * 30.0,
                40.0 + (i / 10) as f64 * 40.0,
                0.0,
            );
        }
        for i in 0..12 {
            add(
                640.0 + (i % 4) as f64 * 30.0,
                80.0 + (i / 4) as f64 * 40.0,
                1.0,
            );
        }
        let areas = vec![
            TownArea {
                name: "Grid".into(),
                kind: TownAreaKind::Hamlet,
                x: 0.0,
                z: 0.0,
                w: 320.0,
                d: 600.0,
            },
            TownArea {
                name: "Outlying".into(),
                kind: TownAreaKind::Hamlet,
                x: 600.0,
                z: 40.0,
                w: 160.0,
                d: 160.0,
            },
        ];
        let open = client_worldgen::open_draft::OpenWorldDraft {
            areas,
            ..hamlet()
                .open
                .clone()
                .map(|o| client_worldgen::open_draft::OpenWorldDraft {
                    areas: vec![],
                    zones: vec![],
                    water: vec![],
                    parking: vec![],
                    car_parks: None,
                    places: None,
                    centre: None,
                    ..o
                })
                .unwrap()
        };
        NeighbourhoodDraft {
            name: "Grid".into(),
            size: None,
            width: 800.0,
            depth: 640.0,
            slots,
            roads: vec![],
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: None,
            open: Some(open),
            diagnostics: None,
        }
    }

    /// Every home (houses' lots and flats), and those for sale but `but` (the player's).
    fn homes(town: &NeighbourhoodDraft) -> usize {
        homes_of(content(), templates(), town).len()
    }
    fn for_sale(town: &NeighbourhoodDraft, but: Option<HomeRef>) -> Vec<HomeOffer> {
        homes_for_sale(content(), templates(), town)
            .into_iter()
            .filter(|h| !same_home(Some(h.home), but))
            .collect()
    }
    fn house(town: &NeighbourhoodDraft) -> HomeRef {
        for_sale(town, None)
            .iter()
            .find(|h| h.home.flat.is_none())
            .unwrap()
            .home
    }
    fn flat(town: &NeighbourhoodDraft) -> HomeRef {
        for_sale(town, None)
            .iter()
            .find(|h| h.home.flat.is_some())
            .unwrap()
            .home
    }
    fn residents(town: &NeighbourhoodDraft, but: Option<f64>) -> usize {
        town.households
            .iter()
            .filter(|h| Some(h.slot) != but)
            .map(|h| h.household.members.len())
            .sum()
    }
    fn player() -> HouseholdDraft {
        random_household(content(), palettes(), Some(2), &[], false, &mut {
            let mut m = mulberry32(1.0);
            move || m.next()
        })
    }
    fn first_wave(town: &NeighbourhoodDraft) -> Arc<NeighbourhoodDraft> {
        Arc::new(populated(town, None, SEED))
    }
    fn home_of(h: &client_worldgen::town_types::DraftHousehold) -> HomeRef {
        HomeRef {
            slot: h.slot as usize,
            flat: h.flat.map(|f| f as usize),
        }
    }
    fn request(
        town: &Arc<NeighbourhoodDraft>,
        home: HomeRef,
        household: &HouseholdDraft,
        from: Option<HomeRef>,
        empty_lot: bool,
    ) -> NewGameRequest {
        move_in_request(&MoveIn {
            town: town.clone(),
            home,
            household: household.clone(),
            from,
            empty_lot,
            mode: GameKind::Living,
            lifespan: Lifespan::Normal,
            people_seed: Some(SEED as u32),
        })
    }
    fn fill(r: &NewGameRequest, tier: FillTier) -> Arc<NeighbourhoodDraft> {
        town_on_move_in(
            content(),
            palettes(),
            templates(),
            r,
            &mut || panic!("Math.random was called"),
            tier,
        )
    }

    #[test]
    fn a_household_made_in_creation_moves_into_the_home_chosen_as_it_stands_or_on_an_empty_lot() {
        let town = first_wave(hamlet());
        let home = house(&town);
        let household = player();
        let r = request(&town, home, &household, None, false);
        assert_eq!(
            (r.home, r.household.clone(), r.fill, r.people_seed),
            (home, household.clone(), true, Some(SEED as u32))
        );
        assert!(!r.existing);
        assert!(r.home.flat.is_none());
        assert!(Arc::ptr_eq(&r.town, &town));
        let empty = request(&town, home, &household, None, true);
        assert_eq!(empty.town.slots[home.slot].template, EMPTY_LOT);
    }

    #[test]
    fn a_household_made_in_creation_moves_into_a_flat_its_building_and_its_flat_there_never_an_empty_lot()
     {
        let town = first_wave(hamlet());
        let home = flat(&town);
        let household = player();
        let r = request(&town, home, &household, None, true);
        assert_eq!((r.home, r.fill), (home, true));
        assert!(Arc::ptr_eq(&r.town, &town));
        // The rest are filled round them; their flat is theirs (nobody else moves in), the building's others are filled or for sale.
        let filled = fill(&r, FillTier::Full);
        assert!(
            !filled
                .households
                .iter()
                .any(|h| same_home(Some(home_of(h)), Some(home)))
        );
        assert_eq!(
            for_sale(&filled, Some(home)).len() as f64,
            keep_for_sale(homes(hamlet()) as f64)
        );
        assert!(
            !filled
                .shells
                .clone()
                .unwrap_or_default()
                .iter()
                .any(|s| s.slot as usize == home.slot && s.flat.map(|f| f as usize) == home.flat)
        );
    }

    #[test]
    fn one_of_the_towns_households_stays_in_its_home_taken_over_or_moves_and_leaves_its_home_for_sale()
     {
        let town = first_wave(hamlet());
        let own = town
            .households
            .iter()
            .find(|h| h.flat.is_none())
            .unwrap()
            .clone();
        let stay = request(
            &town,
            home_of(&own),
            &own.household,
            Some(home_of(&own)),
            true,
        );
        assert!(
            stay.existing
                && stay.fill
                && stay.household == own.household
                && stay.home.slot == own.slot as usize
        );
        assert!(Arc::ptr_eq(&stay.town, &town));
        let elsewhere = house(&town);
        let moved = request(&town, elsewhere, &own.household, Some(home_of(&own)), false);
        assert!(!moved.existing);
        assert!(!moved.town.households.iter().any(|h| h.slot == own.slot));
        assert_eq!(moved.town.households.len(), town.households.len() - 1);
        assert!(
            for_sale(&moved.town, None)
                .iter()
                .any(|h| h.key == home_key(home_of(&own)))
        );
        // Their old home is filled with the rest (it isn't among the few cheapest kept here, or it is for sale).
        let filled = fill(&moved, FillTier::Full);
        assert!(
            !filled
                .households
                .iter()
                .any(|h| h.household == own.household)
        );
        // (No newcomer takes their family name.)
        assert!(
            filled
                .households
                .iter()
                .all(|h| h.household.name != own.household.name)
        );
    }

    #[test]
    fn one_of_the_towns_households_in_a_flat_stays_in_it_taken_over_or_moves_and_leaves_only_its_flat_for_sale()
     {
        let town = first_wave(hamlet());
        let own = town
            .households
            .iter()
            .find(|h| h.flat.is_some())
            .unwrap()
            .clone();
        let stay = request(
            &town,
            home_of(&own),
            &own.household,
            Some(home_of(&own)),
            true,
        );
        assert!(stay.existing && stay.home == home_of(&own) && stay.household == own.household);
        assert!(Arc::ptr_eq(&stay.town, &town));
        let moved = request(
            &town,
            house(&town),
            &own.household,
            Some(home_of(&own)),
            false,
        );
        assert!(!moved.existing);
        assert!(moved.home.flat.is_none());
        // (Only their flat: the building's other households stay.)
        assert_eq!(moved.town.households.len(), town.households.len() - 1);
        assert_eq!(
            moved
                .town
                .households
                .iter()
                .filter(|h| h.slot == own.slot)
                .count(),
            town.households
                .iter()
                .filter(|h| h.slot == own.slot)
                .count()
                - 1
        );
        assert!(
            for_sale(&moved.town, None)
                .iter()
                .any(|h| h.key == home_key(home_of(&own)))
        );
    }

    #[test]
    fn move_in_fills_every_home_but_the_few_kept_for_sale_the_same_people_twice() {
        let town = first_wave(hamlet());
        let home = house(&town);
        let r = request(&town, home, &player(), None, false);
        let filled = fill(&r, FillTier::Full);
        // (The player's home is not among the town's households: the game moves them in.)
        assert_eq!(
            for_sale(&filled, Some(home)).len() as f64,
            keep_for_sale(homes(hamlet()) as f64)
        );
        assert_eq!(
            &filled.households[..town.households.len()],
            &town.households[..]
        );
        // The newcomers take no household's family name as the player's (the first wave was drawn before the player was made).
        assert!(
            filled.households[town.households.len()..]
                .iter()
                .all(|h| h.household.name != r.household.name)
        );
        assert_eq!(
            serde_json::to_string(&fill(&r, FillTier::Full).households).unwrap(),
            serde_json::to_string(&filled.households).unwrap()
        );
        // Another people seed: other newcomers.
        let other = fill(
            &NewGameRequest {
                people_seed: Some(SEED as u32 + 1),
                ..r.clone()
            },
            FillTier::Full,
        );
        assert_ne!(
            serde_json::to_string(&other.households).unwrap(),
            serde_json::to_string(&filled.households).unwrap()
        );
        // A household taking over its own home: the town is filled round it too.
        let own = town.households[0].clone();
        let stayed = fill(
            &request(
                &town,
                home_of(&own),
                &own.household,
                Some(home_of(&own)),
                false,
            ),
            FillTier::Full,
        );
        assert_eq!(
            for_sale(&stayed, None).len() as f64,
            keep_for_sale(homes(hamlet()) as f64)
        );
    }

    #[test]
    fn a_big_town_is_filled_up_to_the_cap_and_no_further_every_home_but_the_kept_lived_in() {
        let big = grid_town(480);
        let town = first_wave(&big);
        let home = for_sale(&town, None)
            .iter()
            .find(|h| h.lot.area.unwrap_or(0.0) == 0.0)
            .unwrap()
            .home
            .slot;
        let r = request(&town, HomeRef::house(home), &player(), None, false);
        let filled = fill(&r, FillTier::Full);
        assert!(residents(&filled, None) as f64 <= FILL_CAP);
        assert!(residents(&filled, None) as f64 > FILL_CAP - 4.0);
        assert_eq!(
            for_sale(&filled, Some(HomeRef::house(home))).len() as f64,
            keep_for_sale(homes(&big) as f64)
        );
        // A family name to every household: the names outlast a town filled to the cap.
        assert_eq!(
            filled
                .households
                .iter()
                .map(|h| h.household.name.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            filled.households.len()
        );
        // The village has its households.
        assert!(
            filled
                .households
                .iter()
                .any(|h| filled.slots[h.slot as usize].area.unwrap_or(0.0) == 1.0)
        );
        // A smaller tier: fewer homes.
        assert!(fill(&r, FillTier::Near).households.len() < filled.households.len());
    }

    #[test]
    fn the_houses_furnished_ahead_in_step_4_are_for_the_households_move_in_moves_into_them() {
        let town = first_wave(&grid_town(180));
        let household = player();
        let ahead: std::collections::BTreeMap<String, HouseholdDraft> = households_ahead(
            content(),
            palettes(),
            templates(),
            &town,
            SEED as u32,
            &household,
            FillTier::Full,
        )
        .into_iter()
        .map(|h| (home_key(home_of(&h)), h.household))
        .collect();
        let home = for_sale(&town, None)
            .iter()
            .find(|h| h.lot.area.unwrap_or(0.0) == 0.0)
            .unwrap()
            .home
            .slot;
        let filled = fill(
            &request(&town, HomeRef::house(home), &household, None, false),
            FillTier::Full,
        );
        // (A house is furnished for who lives in it: the same residents, the same furniture.)
        let same = filled
            .households
            .iter()
            .filter(|h| {
                ahead.get(&home_key(home_of(h))).is_some_and(|a| {
                    format!("{:?}", residents_of(content(), a))
                        == format!("{:?}", residents_of(content(), &h.household))
                })
            })
            .count();
        assert!(
            same as f64 > filled.households.len() as f64 * 0.95,
            "{same} of {}",
            filled.households.len()
        );
    }

    #[test]
    fn a_request_without_the_fill_or_with_no_people_seed_then_a_seed_of_its_own_starts_as_it_is() {
        let town = first_wave(hamlet());
        let home = house(&town);
        let r = request(&town, home, &player(), None, false);
        let unfilled = town_on_move_in(
            content(),
            palettes(),
            templates(),
            &NewGameRequest {
                fill: false,
                ..r.clone()
            },
            &mut || 0.0,
            FillTier::Full,
        );
        assert!(Arc::ptr_eq(&unfilled, &town));
        let mut m = mulberry32(9.0);
        let filled = town_on_move_in(
            content(),
            palettes(),
            templates(),
            &NewGameRequest {
                people_seed: None,
                ..r
            },
            &mut || m.next(),
            FillTier::Full,
        );
        assert_eq!(
            for_sale(&filled, Some(home)).len() as f64,
            keep_for_sale(homes(hamlet()) as f64)
        );
    }

    #[test]
    fn the_game_starts_with_the_household_at_home_in_its_flat_the_one_it_chose() {
        let town = first_wave(hamlet());
        let home = flat(&town);
        let household = player();
        let r = request(&town, home, &household, None, false);
        let filled = fill(&r, FillTier::Full);
        // As the session hands it to the town job: the flat in the options.
        let mut m = mulberry32(3.0);
        let file: serde_json::Value = serde_json::from_str(
            &assemble_town(
                content(),
                templates(),
                &filled,
                &household,
                r.home.slot,
                &AssembleOptions {
                    flat: r.home.flat.map(|f| f as f64),
                    mode: "living".into(),
                    ..Default::default()
                },
                &mut || m.next(),
            )
            .unwrap(),
        )
        .unwrap();
        let hs = file["households"].as_array().unwrap();
        let mine = hs.iter().position(|h| h["player"] == true).unwrap();
        assert_eq!(hs[mine]["name"], household.name);
        let plot = &file["plots"][hs[mine]["plot"].as_u64().unwrap() as usize];
        assert_eq!(
            (plot["kind"].as_str(), plot["of"].as_u64()),
            (Some("flat"), Some(home.slot as u64))
        );
        // (At home behind its own door: on its storey's rows, inside its rectangle.)
        let sims: Vec<&serde_json::Value> = file["sims"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["household"].as_u64() == Some(mine as u64))
            .collect();
        assert_eq!(sims.len(), household.members.len());
        let f = |v: &serde_json::Value| v.as_f64().unwrap();
        let lift = plot["storey"].as_f64().unwrap_or(0.0) * f(&file["depth"]);
        for s in sims {
            assert!(f(&s["x"]) >= f(&plot["x"]) && f(&s["x"]) <= f(&plot["x"]) + f(&plot["w"]));
            assert!(
                f(&s["z"]) - lift >= f(&plot["z"])
                    && f(&s["z"]) - lift <= f(&plot["z"]) + f(&plot["d"])
            );
        }
        // One of the town's households taking over its flat: the same flat is the player's.
        let own = town
            .households
            .iter()
            .find(|h| h.flat.is_some())
            .unwrap()
            .clone();
        let stay = request(
            &town,
            home_of(&own),
            &own.household,
            Some(home_of(&own)),
            false,
        );
        let mut m = mulberry32(3.0);
        let theirs: serde_json::Value = serde_json::from_str(
            &assemble_town(
                content(),
                templates(),
                &fill(&stay, FillTier::Full),
                &own.household,
                stay.home.slot,
                &AssembleOptions {
                    existing: true,
                    flat: stay.home.flat.map(|f| f as f64),
                    ..Default::default()
                },
                &mut || m.next(),
            )
            .unwrap(),
        )
        .unwrap();
        let p2 = theirs["households"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["player"] == true)
            .unwrap();
        assert_eq!(p2["name"].as_str().unwrap(), own.household.name.trim());
        let plot2 = &theirs["plots"][p2["plot"].as_u64().unwrap() as usize];
        assert_eq!(
            (plot2["kind"].as_str(), plot2["of"].as_u64()),
            (Some("flat"), Some(own.slot as u64))
        );
    }
}

// ---- landPlan.test.ts -------------------------------------------------------------------------------

/// A place's land before its town (step 1: `plan_land`, `land_draft`): the same place, options and seed make the same
/// land, byte for byte; it has no town on it; the town and the villages chosen change none of it (its size, hills and
/// woods do); its town's site stands on dry land, by the shore where the place has water on a side.
mod land_plan {
    use super::*;
    use client_base::protocol_town::{Hills, LandSize, ZoneKind};
    use client_worldgen::land::{LAND_CELL, land_hash, wet_at};
    use client_worldgen::macro_::{land_draft, plan_land, spec_for};
    use client_worldgen::open_draft::LandSide;
    use client_worldgen::world::land_size;
    use client_worldgen::world_code::WORLD_KINDS;

    fn land(kind: &str, options: PartialWorldOptions, seed: f64) -> NeighbourhoodDraft {
        land_draft(content(), kind, &options, seed)
    }

    fn json<T: serde::Serialize>(v: &T) -> String {
        serde_json::to_string(v).unwrap()
    }

    fn hash_of(d: &NeighbourhoodDraft) -> String {
        land_hash(d.open.as_ref().and_then(|o| o.land.as_ref()))
    }

    #[test]
    fn the_same_place_options_and_seed_make_the_same_land() {
        let options = PartialWorldOptions {
            size: Some(LandSize::Small),
            hills: Some(Hills::Hilly),
            ..Default::default()
        };
        let (a, b) = (
            land("river", options, 4242.0),
            land("river", options, 4242.0),
        );
        assert_eq!(hash_of(&a), hash_of(&b));
        assert_eq!(
            json(&a.open.as_ref().unwrap().plan),
            json(&b.open.as_ref().unwrap().plan)
        );
        assert_eq!(
            json(&a.open.as_ref().unwrap().zones),
            json(&b.open.as_ref().unwrap().zones)
        );
        assert_eq!(a.name, b.name);
        // (Another seed, another land.)
        assert_ne!(hash_of(&land("river", options, 4243.0)), hash_of(&a));
        // Its plan is the place's own (`plan_land`).
        assert_eq!(
            json(&Some(plan_land(&spec_for("river", &options), 4242.0))),
            json(&a.open.as_ref().unwrap().plan)
        );
    }

    #[test]
    fn no_town_on_it() {
        let d = land(
            "farm",
            PartialWorldOptions {
                size: Some(LandSize::Medium),
                ..Default::default()
            },
            77.0,
        );
        assert!(
            d.slots.is_empty()
                && d.roads.is_empty()
                && d.greens.is_empty()
                && d.households.is_empty()
        );
        let open = d.open.as_ref().unwrap();
        assert!(open.areas.is_empty() && open.parking.is_empty());
        assert!(open.places.clone().unwrap_or_default().is_empty());
        // (No farmland or orchards: they come with a town's farms.)
        assert!(
            !open
                .zones
                .iter()
                .any(|z| z.kind == ZoneKind::Fields || z.kind == ZoneKind::Orchard)
        );
        // Its land, as big as its size, the town's to follow (`seeded` 'follow'), not shaped by anyone.
        assert_eq!(d.width, land_size(LandSize::Medium));
        let l = open.land.as_ref().unwrap();
        assert_eq!(l.cols * LAND_CELL, land_size(LandSize::Medium));
        assert_eq!(l.seeded, "follow");
        assert!(!l.edited);
        assert_eq!(open.plan.as_ref().unwrap().size, LandSize::Medium);
    }

    #[test]
    fn the_town_and_the_villages_change_none_of_it() {
        for kind in ["country", "lakeside", "river"] {
            let large = |town: TownSize, villages: Villages| PartialWorldOptions {
                size: Some(LandSize::Large),
                town: Some(town),
                villages: Some(villages),
                ..Default::default()
            };
            let base = land(kind, large(TownSize::Hamlet, Villages::None), 909.0);
            for other in [
                (TownSize::City, Villages::Many),
                (TownSize::Village, Villages::Few),
            ] {
                let d = land(kind, large(other.0, other.1), 909.0);
                assert_eq!(hash_of(&d), hash_of(&base), "{kind} {:?}", other.0);
                assert_eq!(
                    json(&d.open.as_ref().unwrap().plan),
                    json(&base.open.as_ref().unwrap().plan)
                );
            }
            // (Its size, its hills and its woods do.)
            let medium = PartialWorldOptions {
                size: Some(LandSize::Medium),
                ..large(TownSize::Hamlet, Villages::None)
            };
            assert_ne!(hash_of(&land(kind, medium, 909.0)), hash_of(&base));
            let flat = PartialWorldOptions {
                hills: Some(Hills::Flat),
                ..large(TownSize::Hamlet, Villages::None)
            };
            assert_ne!(hash_of(&land(kind, flat, 909.0)), hash_of(&base));
        }
    }

    #[test]
    fn its_towns_site_is_on_dry_land_by_the_shore_where_its_water_is_on_a_side() {
        for kind in WORLD_KINDS {
            for seed in [11.0, 4242.0] {
                let d = land(kind.as_str(), PartialWorldOptions::default(), seed);
                let open = d.open.as_ref().unwrap();
                let (plan, field) = (open.plan.as_ref().unwrap(), open.land.as_ref().unwrap());
                let [sx, sz] = plan.site;
                let tag = format!("{} {seed}", kind.as_str());
                // Dry for 40 m round it.
                let mut z = sz - 40.0;
                while z <= sz + 40.0 {
                    let mut x = sx - 40.0;
                    while x <= sx + 40.0 {
                        assert!(
                            !wet_at(
                                field,
                                client_base::js::round(x / LAND_CELL),
                                client_base::js::round(z / LAND_CELL)
                            ),
                            "{tag}: wet at {x}, {z}"
                        );
                        x += LAND_CELL;
                    }
                    z += LAND_CELL;
                }
                // By the water on its side (the sea, the lake, the river, the island's coast): within 200 m of the site.
                if ["seaside", "lakeside", "river", "island"].contains(&kind.as_str()) {
                    let dir = if plan.side == LandSide::Zmax {
                        1.0
                    } else {
                        -1.0
                    };
                    let mut found = -1.0;
                    let mut dist = 0.0;
                    while dist <= 200.0 && found < 0.0 {
                        if wet_at(
                            field,
                            client_base::js::round(sx / LAND_CELL),
                            client_base::js::round((sz + dir * dist) / LAND_CELL),
                        ) {
                            found = dist;
                        }
                        dist += LAND_CELL;
                    }
                    assert!(
                        found > 40.0,
                        "{tag}: no water within 200 m on its {:?} side",
                        plan.side
                    );
                }
                // Within the land, the level it is built at its 0.
                assert!(sx > 0.0);
                assert!(sz < d.depth);
                let at = (client_base::js::round(sz / LAND_CELL) * field.cols
                    + client_base::js::round(sx / LAND_CELL)) as usize;
                assert!((f64::from(field.h[at]) / 100.0).abs() < 25.0);
            }
        }
    }
}

// ---- newGameReport.test.ts --------------------------------------------------------------------------

/// New game's state in a debug report: packed and read back it is the same state (the land's height field, the keys), so
/// `?debugReport=` opens New game again with nothing made again; later steps open at the streets, step 1 with its land as on
/// screen. (The graph packer's typed arrays, shared objects, `Map`s and `Set`s are JS's: the lands are the blocks, each once.)
mod report {
    use super::*;
    use crate::new_game_report::*;
    use client_worldgen::land::{LAND_CELL, NONE, blank_land, land_hash};
    use client_worldgen::world_code::{WorldKind, write_code};
    use serde_json::json;

    fn shaped(w: f64, d: f64) -> client_worldgen::land::Land {
        let mut land = blank_land(w, d, "drawn");
        land.h[5] = 1234;
        land.wl[7] = 300;
        land.cover[2] = 3;
        land.edited = true;
        land
    }

    #[test]
    fn a_height_field_comes_back_as_it_was_the_same_land_met_twice_is_written_once() {
        let land = shaped(64.0, 48.0);
        let mut blobs = Blobs::default();
        let (a, again) = (pack_land(&land, &mut blobs), pack_land(&land, &mut blobs));
        assert_eq!(a, again);
        assert_eq!(blobs.0.len(), 1);
        // (Through JSON, as a report is.)
        let blobs: Blobs = serde_json::from_str(&serde_json::to_string(&blobs).unwrap()).unwrap();
        let back = unpack_land(&a, &blobs).unwrap();
        assert_eq!(land_hash(Some(&back)), land_hash(Some(&land)));
        assert!(back.edited);
        assert_eq!(back.seeded, land.seeded);
        assert_eq!(back.h, land.h);
        assert_eq!(back.wl, land.wl);
        assert_eq!(back.cover, land.cover);
    }

    #[test]
    fn a_block_met_in_two_objects_is_written_once() {
        let a = blank_land(200.0, 200.0, "drawn");
        let b = client_worldgen::land::Land {
            h: a.h.clone(),
            wl: a.wl.clone(),
            cover: a.cover.clone(),
            ..a.clone()
        };
        let mut blobs = Blobs::default();
        let (pa, pb) = (pack_land(&a, &mut blobs), pack_land(&b, &mut blobs));
        assert_eq!(blobs.0.len(), 1);
        // (Two objects then, two now.)
        let (ba, bb) = (
            unpack_land(&pa, &blobs).unwrap(),
            unpack_land(&pb, &blobs).unwrap(),
        );
        assert_eq!(land_hash(Some(&bb)), land_hash(Some(&a)));
        assert_eq!(land_hash(Some(&ba)), land_hash(Some(&a)));
    }

    fn state(blobs: &mut Blobs) -> (NewGameState, Chosen) {
        let code = Chosen {
            town_seed: Some(77.0),
            ..start_code(
                WorldKind::River,
                4242.0,
                &PartialWorldOptions {
                    size: Some(client_base::protocol_town::LandSize::Large),
                    villages: Some(Villages::Few),
                    ..Default::default()
                },
            )
        };
        let mut land = shaped(960.0, 960.0);
        for j in 200..260 {
            for i in 100..380 {
                let k = j * land.cols as usize + i;
                land.wl[k] = land.h[k] + 50;
            }
        }
        let key = land_key(&code.code(), Some(&land));
        let site = [400.0, 520.0];
        let layout_key = town_key(&key, &code, Some(site));
        let s = NewGameState {
            screen: Screen::Streets,
            code: Some(code),
            land: Some(Part {
                key,
                value: pack_land(&land, blobs),
            }),
            site: Some(site),
            town_name: Some("Testbury".into()),
            build_seed: 5.0,
            layout: Some(Part {
                key: layout_key,
                value: json!({ "edited": false }),
            }),
        };
        (s, code)
    }

    #[test]
    fn read_back_it_is_the_state_it_was_with_the_same_keys() {
        let mut blobs = Blobs::default();
        let (s, code) = state(&mut blobs);
        let text = new_game_report(&s, blobs.clone(), None).unwrap();
        let (back, blobs) = read_new_game_report(&text).unwrap();
        assert_eq!(back.step, Screen::Streets);
        assert_eq!(back.code, Some(code));
        assert_eq!(back.site, s.site);
        assert_eq!(back.town_name.as_deref(), Some("Testbury"));
        assert_eq!(back.build_seed, 5.0);
        assert_eq!(back.land, s.land);
        assert_eq!(back.layout, s.layout);
        // The steps' own keys, worked out again from what came back, still match: nothing is made again.
        let land = unpack_land(&back.land.as_ref().unwrap().value, &blobs).unwrap();
        assert_eq!(
            land_key(&back.code.unwrap().code(), Some(&land)),
            s.land.as_ref().unwrap().key
        );
        assert_eq!(
            town_key(
                &back.land.as_ref().unwrap().key,
                &back.code.unwrap(),
                back.site
            ),
            s.layout.as_ref().unwrap().key
        );
        // The code as the player would copy it rides along.
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["code"],
            write_code(&code.code())
        );
        assert!(write_code(&code.code()).starts_with("river-"));
        // (A sane size for a large land and its layout.)
        assert!(text.len() < 8_000_000, "{}", text.len());
    }

    #[test]
    fn a_later_step_opens_at_the_streets_off_new_game_there_is_no_part() {
        let mut blobs = Blobs::default();
        let (s, _) = state(&mut blobs);
        for screen in [
            Screen::Town,
            Screen::Household,
            Screen::Create,
            Screen::Home,
        ] {
            let text = new_game_report(
                &NewGameState {
                    screen,
                    ..s.clone()
                },
                blobs.clone(),
                None,
            )
            .unwrap();
            assert_eq!(read_new_game_report(&text).unwrap().0.step, Screen::Streets);
        }
        assert_eq!(
            new_game_report(
                &NewGameState {
                    screen: Screen::Menu,
                    ..s.clone()
                },
                blobs.clone(),
                None
            ),
            None
        );
        assert_eq!(
            new_game_report(
                &NewGameState {
                    screen: Screen::Game,
                    ..s
                },
                blobs,
                None
            ),
            None
        );
    }

    #[test]
    fn step_1s_land_as_on_screen_is_what_opens_its_towns_site_going_with_the_land_taken_on_before()
    {
        let mut blobs = Blobs::default();
        let (s, code) = state(&mut blobs);
        let mut more = unpack_land(&s.land.as_ref().unwrap().value, &blobs).unwrap();
        more.h[0] += 300;
        more.wl[1] = NONE;
        let on_screen = Part {
            key: land_key(&code.code(), Some(&more)),
            value: pack_land(&more, &mut blobs),
        };
        let at_land = NewGameState {
            screen: Screen::Land,
            ..s.clone()
        };
        let text = new_game_report(&at_land, blobs.clone(), Some(on_screen.clone())).unwrap();
        let (back, blobs) = read_new_game_report(&text).unwrap();
        assert_eq!(back.step, Screen::Land);
        assert_eq!(back.land.as_ref().unwrap().key, on_screen.key);
        assert_eq!(
            land_hash(Some(
                &unpack_land(&back.land.unwrap().value, &blobs).unwrap()
            )),
            land_hash(Some(&more))
        );
        assert_eq!(back.site, None);
        // The same land as taken on: nothing extra, the site kept.
        let text = new_game_report(&at_land, blobs.clone(), s.land.clone()).unwrap();
        let (kept, _) = read_new_game_report(&text).unwrap();
        assert_eq!(
            kept.land.as_ref().unwrap().key,
            s.land.as_ref().unwrap().key
        );
        assert_eq!(kept.site, s.site);
        let _ = LAND_CELL;
    }
}
