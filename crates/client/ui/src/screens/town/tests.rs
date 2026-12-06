//! The town tags' words and rules against the TS's (`town_golden.json`, from Bun over `web/src/ui/town/places.ts` and
//! `tags.ts` with the shipped content: `render-plan/notes/U-03/golden.ts`), and the tags' cost rules.

use super::places::{self, OpenState};
use super::tags;
use client_base::content_index::Content;
use client_base::protocol_town::{FlatInfo, Hours, PlotInfo, WorldMeta};
use client_base::testing::merged_content;
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("town_golden.json")).unwrap()
}

fn time(m: f64) -> String {
    format!("{:02}:{:02}", (m / 60.0).floor(), m % 60.0)
}

/// `openState`, `openText`, `closedWhy`: always open, a working day, past midnight, one day a week.
#[test]
fn places_open_and_close_as_the_ts_says() {
    let days = client_logic::format::WEEKDAYS;
    for case in golden()["open"].as_array().unwrap() {
        let hours: Option<Hours> = serde_json::from_value(case["hours"].clone()).unwrap();
        let (minute, weekday) = (
            case["minute"].as_f64().unwrap(),
            case["weekday"].as_f64().unwrap(),
        );
        let state = places::open_state(hours.as_ref(), minute, weekday);
        let want = &case["state"];
        let ts = if want["open"].as_bool().unwrap() {
            OpenState::Open {
                until: want["until"].as_f64(),
            }
        } else {
            OpenState::Closed {
                opens: want["opens"]
                    .as_object()
                    .map(|o| (o["inDays"].as_f64().unwrap(), o["minute"].as_f64().unwrap())),
            }
        };
        assert_eq!(state, ts, "{case}");
        assert_eq!(
            places::open_text(state, weekday, &time, &days),
            case["text"].as_str().unwrap(),
            "{case}"
        );
        assert_eq!(
            places::closed_why(hours.as_ref(), minute, weekday, &time, &days).as_deref(),
            case["why"].as_str(),
            "{case}"
        );
    }
}

/// `homesForSale` (prices from the shipped `economy.homePrice`), `townPlaces` (from the public lots), `nameLabels`.
#[test]
fn the_town_as_the_tags_read_it() {
    let g = golden();
    let content = Content::new(merged_content()).unwrap();
    let plots: Vec<PlotInfo> = serde_json::from_value(g["input"]["plots"].clone()).unwrap();
    let flats: Vec<FlatInfo> = serde_json::from_value(g["input"]["flats"].clone()).unwrap();
    // (A road's ends the TS's script leaves out: the places' words do not read them.)
    let mut meta = g["input"]["meta"].clone();
    for r in meta["roads"].as_array_mut().unwrap() {
        r["ends"] = serde_json::json!(["dead", "dead"]);
    }
    let meta: WorldMeta = serde_json::from_value(meta).unwrap();
    let taken: Vec<Option<f64>> = g["input"]["taken"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::as_f64)
        .collect();
    let sale = places::homes_for_sale(&plots, &taken, content.economy.home_price.as_ref(), &flats);
    let want = g["sale"].as_array().unwrap();
    assert_eq!(sale.len(), want.len());
    for (s, w) in sale.iter().zip(want) {
        assert_eq!(
            (s.plot, s.flat, s.price, s.floor, s.storeys, s.w, s.d),
            (
                w["plot"].as_f64().unwrap(),
                w["flat"].as_bool().unwrap_or(false),
                w["price"].as_f64().unwrap(),
                w["floor"].as_f64().unwrap(),
                w["storeys"].as_f64().unwrap(),
                w["w"].as_f64().unwrap(),
                w["d"].as_f64().unwrap()
            )
        );
    }
    let towns = places::town_places(Some(&meta), &plots);
    let want: Vec<client_base::protocol_town::TownPlace> =
        serde_json::from_value(g["townPlaces"].clone()).unwrap();
    assert_eq!(towns, want);
    let names = places::name_labels(Some(&meta));
    let want = g["names"].as_array().unwrap();
    assert_eq!(names.len(), want.len());
    for (n, w) in names.iter().zip(want) {
        assert_eq!(
            (n.key.as_str(), n.text.as_str(), n.x, n.z, n.area),
            (
                w["key"].as_str().unwrap(),
                w["text"].as_str().unwrap(),
                w["x"].as_f64().unwrap(),
                w["z"].as_f64().unwrap(),
                w["area"].as_bool().unwrap()
            )
        );
    }
}

/// `nearestFew` (ties by key), `mostPlaces`, `mostSales`.
#[test]
fn how_many_tags_are_up() {
    for case in golden()["near"].as_array().unwrap() {
        let list: Vec<(String, f64)> = [("b", 3.0), ("a", 3.0), ("c", 1.0), ("d", 9.0)]
            .iter()
            .map(|(k, f)| (k.to_string(), *f))
            .collect();
        let most = case["most"].as_u64().unwrap() as usize;
        let mut got = tags::nearest_few(&list, most);
        let mut want: Vec<String> = case["nearest"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        // (The TS gives a set: its order is the list's when all fit, the nearest first when not.)
        got.sort();
        want.sort();
        assert_eq!(got, want);
        let radius = case["radius"].as_f64().unwrap();
        assert_eq!(
            tags::most_places(radius) as u64,
            case["places"].as_u64().unwrap()
        );
        assert_eq!(
            tags::most_sales(radius) as u64,
            case["sales"].as_u64().unwrap()
        );
    }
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
        serde_json::from_value(serde_json::json!({ "id": 0, "name": "1 Elm Street", "x": 0, "z": 0, "w": 12, "d": 16, "public": false, "house": [2, 2, 10, 12], "storeys": 1 })).unwrap(),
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
    // (Once more as the TS does: the tag shown last frame keeps its place first, `held`, which the layout reads.)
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
