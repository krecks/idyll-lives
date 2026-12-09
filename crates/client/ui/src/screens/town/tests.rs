//! The town tags' words and rules against the golden (`town_golden.json`, with the shipped content), and the tags'
//! cost rules.

use super::places::{self, OpenState};
use super::tags;
use client_base::content_index::Content;
use client_base::protocol_town::{FlatInfo, Hours, PlotInfo, WorldMeta};
use client_base::testing::{check_golden, merged_content};
use serde_json::{Value, json};

const GOLDEN: &str = "crates/client/ui/src/screens/town/town_golden.json";

fn golden() -> Value {
    serde_json::from_str(include_str!("town_golden.json")).unwrap()
}

fn time(m: f64) -> String {
    format!("{:02}:{:02}", (m / 60.0).floor(), m % 60.0)
}

/// `open_state`, `open_text`, `closed_why`: always open, a working day, past midnight, one day a week.
#[test]
fn places_open_and_close_as_recorded() {
    let days = client_logic::format::WEEKDAYS;
    let mut parts = vec![];
    for (i, case) in golden()["open"].as_array().unwrap().iter().enumerate() {
        let hours: Option<Hours> = serde_json::from_value(case["hours"].clone()).unwrap();
        let (minute, weekday) = (
            case["minute"].as_f64().unwrap(),
            case["weekday"].as_f64().unwrap(),
        );
        let state = places::open_state(hours.as_ref(), minute, weekday);
        let state_json = match state {
            OpenState::Open { until } => json!({ "open": true, "until": until }),
            OpenState::Closed { opens } => json!({
                "open": false,
                "opens": opens.map(|(in_days, minute)| json!({ "inDays": in_days, "minute": minute })),
            }),
        };
        parts.push((format!("/open/{i}/state"), state_json));
        parts.push((
            format!("/open/{i}/text"),
            json!(places::open_text(state, weekday, &time, &days)),
        ));
        parts.push((
            format!("/open/{i}/why"),
            json!(places::closed_why(
                hours.as_ref(),
                minute,
                weekday,
                &time,
                &days
            )),
        ));
    }
    check_golden(GOLDEN, parts);
}

/// `homesForSale` (prices from the shipped `economy.homePrice`), `townPlaces` (from the public lots), `nameLabels`.
#[test]
fn the_town_as_the_tags_read_it() {
    let g = golden();
    let content = Content::new(merged_content()).unwrap();
    let plots: Vec<PlotInfo> = serde_json::from_value(g["input"]["plots"].clone()).unwrap();
    let flats: Vec<FlatInfo> = serde_json::from_value(g["input"]["flats"].clone()).unwrap();
    // (A road's ends are left out of the golden: the places' words do not read them.)
    let mut meta = g["input"]["meta"].clone();
    for r in meta["roads"].as_array_mut().unwrap() {
        r["ends"] = json!(["dead", "dead"]);
    }
    let meta: WorldMeta = serde_json::from_value(meta).unwrap();
    let taken: Vec<Option<f64>> = g["input"]["taken"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::as_f64)
        .collect();
    let sale: Vec<Value> =
        places::homes_for_sale(&plots, &taken, content.economy.home_price.as_ref(), &flats)
            .iter()
            .map(|s| {
                let mut o = json!({ "plot": s.plot, "price": s.price, "floor": s.floor, "storeys": s.storeys,
                    "w": s.w, "d": s.d });
                // (The golden writes `flat` only on a flat.)
                if s.flat {
                    o["flat"] = json!(true);
                }
                o
            })
            .collect();
    let names: Vec<Value> = places::name_labels(Some(&meta))
        .iter()
        .map(|n| json!({ "key": n.key, "text": n.text, "x": n.x, "z": n.z, "area": n.area }))
        .collect();
    check_golden(
        GOLDEN,
        [
            ("/sale", json!(sale)),
            (
                "/townPlaces",
                json!(places::town_places(Some(&meta), &plots)),
            ),
            ("/names", json!(names)),
        ],
    );
}

/// `nearestFew` (ties by key), `mostPlaces`, `mostSales`.
#[test]
fn how_many_tags_are_up() {
    let mut parts = vec![];
    for (i, case) in golden()["near"].as_array().unwrap().iter().enumerate() {
        let list: Vec<(String, f64)> = [("b", 3.0), ("a", 3.0), ("c", 1.0), ("d", 9.0)]
            .iter()
            .map(|(k, f)| (k.to_string(), *f))
            .collect();
        let most = case["most"].as_u64().unwrap() as usize;
        let radius = case["radius"].as_f64().unwrap();
        parts.push((
            format!("/near/{i}/nearest"),
            json!(tags::nearest_few(&list, most)),
        ));
        parts.push((
            format!("/near/{i}/places"),
            json!(tags::most_places(radius)),
        ));
        parts.push((format!("/near/{i}/sales"), json!(tags::most_sales(radius))));
    }
    check_golden(GOLDEN, parts);
}

/// The tags' cost rules: laid out when what they read changed, else the last layout kept; their words measured
/// when they change, not each frame.
#[test]
fn tags_lay_out_only_when_something_moved() {
    use crate::screens::live::{Counts, Picture, View};
    use client_base::protocol_town::HouseholdInfo;
    use client_logic::game_state::{Game, TownHud, TownMap};
    use std::rc::Rc;
    let content = Content::new(merged_content()).unwrap();
    let mut game = Game::default();
    game.place.plots = Rc::new(vec![
        serde_json::from_value(json!({ "id": 0, "name": "1 Elm Street", "x": 0, "z": 0, "w": 12, "d": 16, "public": false, "house": [2, 2, 10, 12], "storeys": 1 })).unwrap(),
    ]);
    game.people.households = Rc::new(vec![HouseholdInfo {
        id: 0.0,
        name: "Novak".into(),
        plot: Some(0.0),
        player: true,
    }]);
    let (town_hud, town_map) = (TownHud::default(), TownMap::default());
    let settings = client_base::settings::DEFAULT_SETTINGS;
    let mut at = [640.0, 360.0];
    let mut tags = super::Tags::default();
    let mut counts = Counts::default();
    let mut measured = 0;
    let mut run = |at: [f64; 2], tags: &mut super::Tags, counts: &mut Counts| {
        let project = move |_: f64, _: f64, _: f64| Some(at);
        let nobody = |_: f64| None;
        let flat = |_: f64, _: f64| 0.0;
        let picture = Picture {
            target: [6.0, 8.0],
            radius: 300.0,
            blend: 0.5,
            project: &project,
            spot: &nobody,
            ground: &flat,
            portrait: &|_| None,
            scale: 1.0,
            canvas: [1280.0, 720.0],
        };
        let view = View {
            game: &game,
            content: &content,
            town_hud: &town_hud,
            town_map: &town_map,
            settings: &settings,
            picture: &picture,
            filters: [true; 5],
        };
        tags.frame(&view, counts, [true; 5], &mut |_, _, _| {
            measured += 1;
            40.0
        })
    };
    assert!(run(at, &mut tags, &mut counts));
    assert_eq!(tags.shown(), (1, 1), "the home's tag, nobody in");
    assert_eq!(
        (counts.tag_layouts, counts.tag_skips, counts.tag_measures),
        (1, 0, 1)
    );
    // (Once more: the tag shown last frame keeps its place first, `held`, which the layout reads.)
    run(at, &mut tags, &mut counts);
    assert_eq!(
        (counts.tag_layouts, counts.tag_skips, counts.tag_measures),
        (2, 0, 1)
    );
    // The same picture: the last layout stands, nothing measured.
    assert!(!run(at, &mut tags, &mut counts));
    assert!(!run(at, &mut tags, &mut counts));
    assert_eq!(
        (counts.tag_layouts, counts.tag_skips, counts.tag_measures),
        (2, 2, 1)
    );
    // The camera moved: laid out again, its words not measured again.
    at[0] += 30.0;
    assert!(run(at, &mut tags, &mut counts));
    assert_eq!(
        (counts.tag_layouts, counts.tag_skips, counts.tag_measures),
        (3, 2, 1)
    );
    let _ = &mut measured;
}
