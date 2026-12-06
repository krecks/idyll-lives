//! web/tests/realTown.test.ts: the real town's contracts (`core/protocol.ts`): a household's plot may be a flat, past the
//! ground lots; `flat_of` and `lot_of` take it to its flat and its building's lot, and a ground lot to itself.

use super::fixtures::real_town_json;
use super::world;
use client_base::protocol_town::{LotsAndFlats, flat_of, lot_of};

const BUILDING: f64 = 0.0;
const FLATS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];
const STOREY: f64 = 40.0;

#[test]
fn a_home_in_a_flat_goes_to_its_flat_and_its_building() {
    let t = world(&real_town_json());
    let flats = t.flats.clone().unwrap();
    let w = LotsAndFlats {
        plots: &t.plots,
        flats: Some(&flats),
    };
    for h in &t.households {
        let plot = h.plot.unwrap();
        assert_eq!(flat_of(&w, plot).map(|f| f.id), Some(plot));
        assert_eq!(lot_of(&w, plot), BUILDING);
    }
    assert!(flat_of(&w, BUILDING).is_none());
    assert_eq!(lot_of(&w, BUILDING), BUILDING);
    // (Flats out of order are found by id too; an id past them is no flat and its own lot.)
    let shuffled: Vec<_> = flats.iter().rev().cloned().collect();
    assert_eq!(
        flat_of(
            &LotsAndFlats {
                plots: &t.plots,
                flats: Some(&shuffled)
            },
            2.0
        )
        .map(|f| f.storey),
        Some(0.0)
    );
    assert!(flat_of(&w, 9.0).is_none());
    assert_eq!(lot_of(&w, 9.0), 9.0);
}

#[test]
fn its_flats_follow_the_ground_lots_a_door_on_each_ones_own_storey() {
    let t = world(&real_town_json());
    let flats = t.flats.clone().unwrap();
    assert_eq!(flats.iter().map(|f| f.id).collect::<Vec<_>>(), FLATS);
    assert_eq!(
        FLATS.iter().cloned().fold(f64::INFINITY, f64::min),
        t.plots.len() as f64
    );
    for f in &flats {
        assert_eq!((f.door[1] / STOREY).floor(), f.storey);
    }
    assert!(t.parking.unwrap().iter().all(|b| b.park == Some(0.0)));
}
