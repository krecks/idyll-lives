//! The HUD without a browser: the story's words against the golden (`story_golden.json`, with the shipped
//! content), the job board's career rules, and the HUD built headless (what
//! it shows in the mirror, what a press asks of the game, the quiet HUD).

use super::*;
use crate::a11y::Kind;
use crate::kit::{Canvas, Ui};
use client_base::protocol_build::{FormerResident, SeededLook, SimInfo, SimLook};
use client_base::protocol_town::HouseholdInfo;
use client_base::protocol_ui::{Catalog, SocialEvent};
use client_base::testing::merged_content;
use client_logic::game_state::{Game, TownHud, TownMap};
use serde_json::{Value, json};
use std::rc::Rc;

fn content() -> Content {
    Content::new(merged_content()).expect("the shipped content")
}

fn resident(id: f64, name: &str, household: f64) -> SimInfo {
    SimInfo {
        id,
        name: name.into(),
        household,
        gender: "male".into(),
        attracted_to: Vec::new(),
        appearance: SimLook::Seeded(SeededLook {
            seed: Some(id),
            parents: None,
            voice: None,
        }),
        traits: Vec::new(),
        perks: Vec::new(),
        gone: None,
        generation: None,
        stage: None,
        outfit: None,
    }
}

/// The town of `story_golden.json`'s script: three residents, a former one, two households, one career.
fn story_game() -> Game {
    let mut game = Game::default();
    let people = &mut *game.people;
    people.everyone = Rc::new(vec![
        resident(0.0, "Finn Novak", 0.0),
        resident(1.0, "Zoe Novak", 0.0),
        resident(2.0, "Mateo Ruiz", 1.0),
    ]);
    people.former = Rc::new(vec![FormerResident {
        name: "Old Tom".into(),
        household: "Tom".into(),
    }]);
    people.households = Rc::new(vec![
        HouseholdInfo {
            id: 0.0,
            name: "Novak".into(),
            plot: Some(3.0),
            player: true,
        },
        HouseholdInfo {
            id: 1.0,
            name: "Ruiz".into(),
            plot: Some(5.0),
            player: false,
        },
    ]);
    let level = |title: &str| json!({ "title": title, "pay": 100, "start": 9, "hours": 8, "days": [0, 1, 2, 3, 4], "requires": [] });
    let catalog: Catalog = serde_json::from_value(json!({
        "grades": [], "categories": ["finance"], "workweek": [], "probationLevels": 1, "maxSkill": 10,
        "careers": [{ "id": "c", "label": "Investment Banking", "category": "finance", "skills": [],
            "levels": [level("Summer Analyst"), level("Investment Analyst")] }],
        "objectRules": { "maxQuality": 1, "qualityBonus": 0, "upgradeCost": 0, "resale": 0.5 },
        "build": { "wall": 1, "door": 1, "window": 1, "remove": 0 }
    }))
    .expect("a catalog");
    game.place.catalog = Some(Rc::new(catalog));
    game
}

/// `story_text`, `story_icon`, `story_tone` and `about_us` say what the golden says, event by event.
#[test]
fn the_story_reads_as_recorded() {
    let g: Value = serde_json::from_str(include_str!("story_golden.json")).unwrap();
    let content = content();
    let game = story_game();
    let mut parts = vec![];
    for (i, case) in g["story"].as_array().unwrap().iter().enumerate() {
        let e: SocialEvent = serde_json::from_value(case["event"].clone()).unwrap();
        parts.push((
            format!("/story/{i}/text"),
            story_text(&game, &content, &e).into(),
        ));
        parts.push((format!("/story/{i}/icon"), story_icon(&content, &e).into()));
        parts.push((format!("/story/{i}/tone"), feed::story_tone(&e.kind).into()));
        parts.push((
            format!("/story/{i}/aboutUs"),
            feed::about_us(&game, &e).into(),
        ));
    }
    client_base::testing::check_golden(
        "crates/client/ui/src/screens/live/story_golden.json",
        parts,
    );
}

/// `adjust_days` (the job board's mirror of the career rules): days after the last, the latest dropped, one kept.
#[test]
fn the_workweek_moves_as_the_sims() {
    use job_board::adjust_days;
    assert_eq!(
        adjust_days(&[0.0, 1.0, 2.0, 3.0, 4.0], 1.0),
        [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]
    );
    assert_eq!(
        adjust_days(&[0.0, 1.0, 2.0, 3.0, 4.0], -2.0),
        [0.0, 1.0, 2.0]
    );
    assert_eq!(adjust_days(&[5.0, 6.0], 1.0), [0.0, 5.0, 6.0]);
    assert_eq!(adjust_days(&[3.0], -2.0), [3.0]);
}

/// The HUD built headless over a game: the selectors the tools read are in the mirror (`.hud-root`,
/// `.speeds button[aria-pressed]`), and a quiet HUD builds nothing inside its root.
#[test]
fn the_hud_shows_in_the_mirror() {
    let content = content();
    let mut game = story_game();
    game.people.household = "Novak".into();
    let (town_hud, town_map, settings) = (
        TownHud::default(),
        TownMap::default(),
        client_base::settings::Settings {
            hide_hud_while_watching: true,
            ..client_base::settings::DEFAULT_SETTINGS
        },
    );
    let none = |_: f64, _: f64, _: f64| None;
    let nobody = |_: f64| None;
    let flat = |_: f64, _: f64| 0.0;
    let picture = Picture {
        target: [0.0, 0.0],
        radius: 30.0,
        blend: 0.0,
        project: &none,
        spot: &nobody,
        ground: &flat,
        portrait: &|_| None,
        scale: 1.0,
        canvas: [1280.0, 720.0],
    };
    let mut ui = Ui::new(crate::text::tests::text());
    let mut hud = Hud::default();
    let canvas = Canvas {
        width: 1280.0,
        height: 720.0,
        ratio: 1.0,
    };
    let frame = |ui: &mut Ui, h: &mut Hud, game: &Game, now: f64| {
        let view = View {
            game,
            content: &content,
            town_hud: &town_hud,
            town_map: &town_map,
            settings: &settings,
            picture: &picture,
            filters: [true; 5],
        };
        ui.invalidate();
        ui.frame(now, canvas, || 0.0, &mut |b| super::hud(b, h, &view));
        ui.tree.nodes(1.0)
    };
    let nodes = frame(&mut ui, &mut hud, &game, 0.0);
    let class = |n: &crate::a11y::Node| {
        n.attrs
            .iter()
            .find(|a| a.0 == "class")
            .map(|a| a.1.clone())
            .unwrap_or_default()
    };
    let root = nodes
        .iter()
        .find(|n| class(n) == "hud-root")
        .expect(".hud-root");
    let speeds = nodes
        .iter()
        .find(|n| class(n) == "segmented speeds")
        .expect(".speeds");
    let buttons: Vec<(String, String)> = nodes
        .iter()
        .filter(|n| n.parent == speeds.id && matches!(n.kind, Kind::Button))
        .map(|n| {
            (
                n.name.clone(),
                n.attrs
                    .iter()
                    .find(|a| a.0 == "aria-label")
                    .or(n.attrs.iter().find(|a| a.0 == "aria-pressed"))
                    .map(|a| a.1.clone())
                    .unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(buttons.len(), 5, "{buttons:?}");
    let pressed: Vec<String> = nodes
        .iter()
        .filter(|n| n.parent == speeds.id)
        .map(|n| {
            n.attrs
                .iter()
                .find(|a| a.0 == "aria-pressed")
                .map_or(String::new(), |a| a.1.clone())
        })
        .collect();
    // (The game's speed is 1: the second button is down, the others up.)
    assert_eq!(pressed, ["false", "true", "false", "false", "false"]);
    assert!(
        nodes
            .iter()
            .any(|n| n.parent != root.id || class(n) == "bar live")
    );
    // Quiet: watching, the setting on, the mouse still: the root holds nothing.
    game.live.watching = true;
    let nodes = frame(&mut ui, &mut hud, &game, 100.0);
    assert_eq!(hud.counts.quiet_builds, 1);
    let root = nodes
        .iter()
        .find(|n| class(n) == "hud-root quiet")
        .expect(".hud-root.quiet");
    assert!(!nodes.iter().any(|n| n.parent == root.id));
}

#[test]
fn town_map_filters_and_centers_on_home() {
    let content = content();
    let mut game = story_game();
    game.people.home = 0.0;
    let mut plots = Vec::new();
    for i in 0..=5 {
        plots.push(client_base::protocol_town::PlotInfo {
            id: i as f64,
            name: if i == 3 {
                "3 Mill Lane".into()
            } else if i == 5 {
                "5 Oak Road".into()
            } else {
                format!("{i} Lane")
            },
            x: (i * 25) as f64,
            z: 10.0,
            w: 20.0,
            d: 20.0,
            public: false,
            entry: None,
            house: None,
            roof: None,
            storeys: None,
            hours: None,
            kind: None,
        });
    }
    game.place.plots = Rc::new(plots);
    game.live.town_open = true;
    let (town_hud, town_map, settings) = (
        TownHud::default(),
        TownMap::default(),
        client_base::settings::DEFAULT_SETTINGS,
    );
    let none = |_: f64, _: f64, _: f64| None;
    let nobody = |_: f64| None;
    let flat = |_: f64, _: f64| 0.0;
    let picture = Picture {
        target: [0.0, 0.0],
        radius: 30.0,
        blend: 0.0,
        project: &none,
        spot: &nobody,
        ground: &flat,
        portrait: &|_| None,
        scale: 1.0,
        canvas: [1280.0, 800.0],
    };
    let mut ui = Ui::new(crate::text::tests::text());
    let mut hud = Hud::default();
    hud.map.query = "Ruiz".into();
    let canvas = Canvas {
        width: 1280.0,
        height: 800.0,
        ratio: 1.0,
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
    ui.invalidate();
    ui.frame(0.0, canvas, || 0.0, &mut |b| super::hud(b, &mut hud, &view));
    let nodes = ui.tree.nodes(1.0);
    assert!(nodes.iter().any(|n| n.name == "The Ruizs"));
    assert!(nodes.iter().any(|n| n.name == "My home"));
}
