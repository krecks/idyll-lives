//! Floor coverings in build mode: laying them indoors on the home plot (paving outdoors), their prices, what the
//! renderer is told, and saving them by content id.

use crate::common;

use sim_core::command::{EdgeAxis, EdgeEdit, EdgeKind, FloorPaint};
use sim_core::{Command, World};

const CONTENT: &str = r#"{
    "needs":[{"id":"hunger","label":"Hunger","decayPerHour":0.02}],
    "objects":[],
    "economy":{"startingFunds":1000},
    "build":{"wall":10,"door":50,"window":40,"remove":0},
    "floorCoverings":[{"id":"wood.oak","price":4},{"id":"tile.white","price":6}]}"#;

/// One 12×10 plot and a public one beside it; Ada stands at (5, 5).
const TOWN: &str = r#"{"width":16,"depth":12,
    "plots":[{"name":"Home","x":0,"z":0,"w":12,"d":10,"entry":[6.5,9.5]},
             {"name":"Park","x":12,"z":0,"w":4,"d":10,"entry":[13.5,9.5],"public":true}],
    "households":[{"name":"Player","plot":0,"player":true}],
    "sims":[{"name":"Ada","x":5.5,"z":5.5}]}"#;

fn world() -> World {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    common::autonomy(&mut w, false);
    w
}

/// Walls around tiles x 1..4, z 1..3 (a 3×2 room, no door: nothing needs to get in).
fn room(w: &mut World) {
    let mut edits = Vec::new();
    for x in 1..4 {
        edits.push(EdgeEdit::new(EdgeAxis::H, x, 1, EdgeKind::Wall));
        edits.push(EdgeEdit::new(EdgeAxis::H, x, 3, EdgeKind::Wall));
    }
    for z in 1..3 {
        edits.push(EdgeEdit::new(EdgeAxis::V, 1, z, EdgeKind::Wall));
        edits.push(EdgeEdit::new(EdgeAxis::V, 4, z, EdgeKind::Wall));
    }
    w.build(0, &edits).unwrap();
}

fn tile(x: i32, z: i32, covering: u8) -> FloorPaint {
    FloorPaint { x, z, covering }
}

fn funds(w: &World) -> i64 {
    w.households[0].funds
}

#[test]
fn floors_go_down_indoors_and_cost_per_changed_tile() {
    let mut w = world();
    room(&mut w);
    let before = funds(&w);
    // A tile listed twice counts once.
    w.paint_floor(
        0,
        &[tile(1, 1, 1), tile(2, 1, 1), tile(2, 1, 1), tile(3, 2, 2)],
    )
    .unwrap();
    assert_eq!(funds(&w), before - 4 - 4 - 6);
    assert_eq!(w.lot.floor(1, 1), 1);
    assert_eq!(w.lot.floor(3, 2), 2);
    assert_eq!(w.lot.floor(1, 2), 0, "untouched: the automatic floor");
    // The same covering again is free; back to automatic is free too.
    let before = funds(&w);
    w.paint_floor(0, &[tile(1, 1, 1), tile(2, 1, 0)]).unwrap();
    assert_eq!(funds(&w), before);
    assert_eq!(w.lot.floor(2, 1), 0);
}

#[test]
fn floors_need_a_room_on_the_home_plot_and_the_money() {
    let mut w = world();
    room(&mut w);
    let err = w.paint_floor(0, &[tile(6, 6, 1)]).unwrap_err();
    assert!(err.to_string().contains("inside rooms"), "{err}");
    let err = w.paint_floor(0, &[tile(13, 2, 1)]).unwrap_err();
    assert!(err.to_string().contains("your own lot"), "{err}");
    let err = w.paint_floor(0, &[tile(1, 1, 3)]).unwrap_err();
    assert!(err.to_string().contains("unknown floor covering"), "{err}");
    w.households[0].funds = 5;
    let err = w
        .paint_floor(0, &[tile(1, 1, 1), tile(2, 1, 1)])
        .unwrap_err();
    assert!(err.to_string().contains("money"), "{err}");
    // A refused command changes nothing.
    assert_eq!(w.lot.floor(1, 1), 0);
    assert_eq!(funds(&w), 5);
}

#[test]
fn the_structure_lists_floor_coverings() {
    let mut w = world();
    room(&mut w);
    let version = w.structure_version();
    w.apply(Command::PaintFloor {
        household: 0,
        tiles: vec![tile(2, 2, 2)],
    })
    .unwrap();
    assert!(w.structure_version() > version, "the renderer rebuilds");
    let view: serde_json::Value =
        serde_json::from_str(&sim_core::view::structure_json(&w)).unwrap();
    assert_eq!(view["floors"], serde_json::json!([[2, 2, 2]]));
}

#[test]
fn floor_coverings_survive_a_save_by_id() {
    let mut w = world();
    room(&mut w);
    w.paint_floor(0, &[tile(1, 1, 1), tile(3, 2, 2)]).unwrap();
    let json = w.save_json();
    assert!(json.contains("wood.oak") && json.contains("tile.white"));
    let loaded = World::from_save_json(CONTENT, &json).unwrap();
    assert_eq!(loaded.lot.floor(1, 1), 1);
    assert_eq!(loaded.lot.floor(3, 2), 2);
    // Content without that covering any more: the tile loads with the automatic floor.
    let fewer = CONTENT.replace(r#"{"id":"wood.oak","price":4},"#, "");
    let loaded = World::from_save_json(&fewer, &json).unwrap();
    assert_eq!(loaded.lot.floor(1, 1), 0);
    assert_eq!(
        loaded.lot.floor(3, 2),
        1,
        "tile.white is now the first covering"
    );
}

#[test]
fn a_town_file_lays_floors_by_id_and_a_save_keeps_them_as_rectangles() {
    // A 3×2 room laid in oak, one tile of it tiled, and an id the content doesn't have.
    let town = TOWN.replace(
        r#""sims":"#,
        r#""floors":[{"x":1,"z":1,"w":3,"d":2,"covering":"wood.oak"},{"x":2,"z":2,"covering":"tile.white"},
                     {"x":6,"z":6,"w":2,"d":2,"covering":"marble.gone"}],"sims":"#,
    );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    assert_eq!(w.lot.floor(1, 1), 1);
    assert_eq!(w.lot.floor(3, 1), 1);
    assert_eq!(
        w.lot.floor(2, 2),
        2,
        "a later rectangle lays over an earlier one"
    );
    assert_eq!(w.lot.floor(1, 2), 1);
    assert_eq!(
        w.lot.floor(6, 6),
        0,
        "an unknown covering leaves the floor automatic"
    );
    assert_eq!(w.lot.floor(4, 1), 0);
    let json = w.save_json();
    let saved: serde_json::Value = serde_json::from_str(&json).unwrap();
    // Row 1 is one run of oak; row 2 is oak, tile, oak: four rectangles, row 1's not joined to row 2's.
    let floors = saved["lot"]["floors"].as_array().unwrap();
    assert_eq!(floors.len(), 4, "{floors:?}");
    assert_eq!(
        floors[0],
        serde_json::json!({"x":1,"z":1,"w":3,"covering":"wood.oak"})
    );
    let loaded = World::from_save_json(CONTENT, &json).unwrap();
    for (x, z) in [(1, 1), (2, 1), (3, 1), (1, 2), (2, 2), (3, 2), (4, 1)] {
        assert_eq!(loaded.lot.floor(x, z), w.lot.floor(x, z), "{x},{z}");
    }
}

#[test]
fn a_room_of_one_covering_saves_as_one_rectangle_and_old_tile_lists_still_load() {
    let town = TOWN.replace(
        r#""sims":"#,
        r#""floors":[{"x":0,"z":0,"w":5,"d":4,"covering":"tile.white"}],"sims":"#,
    );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&w.save_json()).unwrap();
    assert_eq!(
        saved["lot"]["floors"],
        serde_json::json!([{"x":0,"z":0,"w":5,"d":4,"covering":"tile.white"}])
    );
    // A file from before rectangles lists each tile on its own.
    let mut old = saved.clone();
    old["lot"]["floors"] = serde_json::json!([{"x":1,"z":1,"covering":"wood.oak"},{"x":2,"z":1,"covering":"wood.oak"}]);
    let loaded = World::from_save_json(CONTENT, &old.to_string()).unwrap();
    assert_eq!(
        (
            loaded.lot.floor(1, 1),
            loaded.lot.floor(2, 1),
            loaded.lot.floor(3, 1)
        ),
        (1, 1, 0)
    );
}

#[test]
fn a_floor_off_the_town_is_refused() {
    let town = TOWN.replace(
        r#""sims":"#,
        r#""floors":[{"x":14,"z":0,"w":3,"covering":"wood.oak"}],"sims":"#,
    );
    assert!(World::from_json(CONTENT, &town, 1).is_err());
}

/// `CONTENT` with brick paving (covering 3, outdoor) and a storey above.
fn paved_world() -> World {
    let content = CONTENT
        .replace(r#""remove":0}"#, r#""remove":0,"storeys":2}"#)
        .replace(
            r#"{"id":"tile.white","price":6}"#,
            r#"{"id":"tile.white","price":6},{"id":"paving.brick","price":3,"outdoor":true}"#,
        );
    let mut w = World::from_json(&content, TOWN, 1).unwrap();
    common::autonomy(&mut w, false);
    w
}

#[test]
fn paving_goes_down_in_the_garden_of_the_home_lot_and_costs_per_tile() {
    let mut w = paved_world();
    room(&mut w);
    let before = funds(&w);
    w.apply(Command::PaintFloor {
        household: 0,
        tiles: vec![tile(6, 6, 3), tile(7, 6, 3)],
    })
    .unwrap();
    assert_eq!(funds(&w), before - 3 - 3);
    assert_eq!((w.lot.floor(6, 6), w.lot.floor(7, 6)), (3, 3));
    // Paving isn't a room: the tile is still the garden's, the rooms as they were.
    assert!(w.room_at_tile(6, 6).is_some_and(|r| r.garden));
    assert_eq!(
        w.rooms().iter().filter(|r| !r.garden).count(),
        1,
        "the one room"
    );
    // 0 outdoors takes the paving up: the lawn again, for nothing.
    let before = funds(&w);
    w.paint_floor(0, &[tile(6, 6, 0)]).unwrap();
    assert_eq!((w.lot.floor(6, 6), funds(&w)), (0, before));
    // A wall built round the paving later keeps it as the room's floor.
    let mut edits = Vec::new();
    for x in 7..8 {
        edits.push(EdgeEdit::new(EdgeAxis::H, x, 6, EdgeKind::Wall));
        edits.push(EdgeEdit::new(EdgeAxis::H, x, 7, EdgeKind::Wall));
    }
    edits.push(EdgeEdit::new(EdgeAxis::V, 7, 6, EdgeKind::Wall));
    edits.push(EdgeEdit::new(EdgeAxis::V, 8, 6, EdgeKind::Wall));
    w.build(0, &edits).unwrap();
    assert_ne!(w.lot.room_at(7, 6), sim_core::lot::OUTDOORS);
    assert_eq!(w.lot.floor(7, 6), 3);
}

#[test]
fn paving_stays_outdoors_floors_indoors_and_neither_off_the_ground_or_the_lot() {
    let mut w = paved_world();
    room(&mut w);
    let err = w.paint_floor(0, &[tile(1, 1, 3)]).unwrap_err();
    assert!(err.to_string().contains("paving goes outdoors"), "{err}");
    let err = w.paint_floor(0, &[tile(6, 6, 1)]).unwrap_err();
    assert!(err.to_string().contains("outdoors takes paving"), "{err}");
    let err = w.paint_floor(0, &[tile(13, 2, 3)]).unwrap_err();
    assert!(err.to_string().contains("your own lot"), "{err}");
    // Upstairs, outside the rooms, is nobody's garden: no paving, no floor, not even 0.
    let up = w.storey_row(1);
    for covering in [3, 1, 0] {
        let err = w.paint_floor(0, &[tile(6, up + 6, covering)]).unwrap_err();
        assert!(
            err.to_string().contains("only a garden on the ground"),
            "{err}"
        );
    }
    assert_eq!(w.lot.floor(1, 1), 0);
    // Saved by id, as indoors.
    w.paint_floor(0, &[tile(6, 6, 3)]).unwrap();
    assert!(w.save_json().contains("paving.brick"));
}

#[test]
fn a_rooms_floor_left_outdoors_is_kept_but_not_shown_as_paving() {
    let mut w = paved_world();
    room(&mut w);
    w.paint_floor(0, &[tile(2, 2, 1), tile(6, 6, 3)]).unwrap();
    let floors = |w: &World| {
        let view: serde_json::Value =
            serde_json::from_str(&sim_core::view::structure_json(w)).unwrap();
        view["floors"].clone()
    };
    assert_eq!(floors(&w), serde_json::json!([[2, 2, 1], [6, 6, 3]]));
    // The room's walls taken down: its oak stays on the lot, but the renderer is told only of the paving.
    let walls = |kind: EdgeKind| {
        let mut edits = Vec::new();
        for x in 1..4 {
            edits.push(EdgeEdit::new(EdgeAxis::H, x, 1, kind));
            edits.push(EdgeEdit::new(EdgeAxis::H, x, 3, kind));
        }
        for z in 1..3 {
            edits.push(EdgeEdit::new(EdgeAxis::V, 1, z, kind));
            edits.push(EdgeEdit::new(EdgeAxis::V, 4, z, kind));
        }
        edits
    };
    w.build(0, &walls(EdgeKind::Open)).unwrap();
    assert_eq!(w.lot.room_at(2, 2), sim_core::lot::OUTDOORS);
    assert_eq!(w.lot.floor(2, 2), 1);
    assert_eq!(floors(&w), serde_json::json!([[6, 6, 3]]));
    // Built again, the room has its oak back.
    w.build(0, &walls(EdgeKind::Wall)).unwrap();
    assert_eq!(floors(&w), serde_json::json!([[2, 2, 1], [6, 6, 3]]));
}
