//! The wire types against what the simulation really sends: the village save's messages, read by client-base's
//! types and written back, must say what they said.

use client_base::protocol_build::ItemPlacement;
use client_base::protocol_ui::{Catalog, SocialEvent, SocialOption, UiUpdate};
use client_base::protocol_world::WorldUpdate;
use serde_json::Value;
use sim_worker::game::Game;
use std::io::Read;

fn public(path: &str) -> Vec<u8> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/public")
        .join(path);
    std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn content() -> String {
    let text = |p: &str| String::from_utf8(public(&format!("content/{p}"))).unwrap();
    let base = text("base.json");
    let v: Value = serde_json::from_str(&base).unwrap();
    let parts: Vec<String> = v["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| text(n.as_str().unwrap()))
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    sim_core::merge_content(&base, &parts).unwrap()
}

fn village() -> Game {
    let mut save = String::new();
    flate2::read::GzDecoder::new(&public("bench/village.json.gz")[..])
        .read_to_string(&mut save)
        .unwrap();
    Game::from_save(&content(), &save).unwrap_or_else(|e| panic!("{}", e.message))
}

/// Numbers as f64 (JSON has one number type; serde_json keeps 1 and 1.0 apart), nulls dropped from objects (an
/// `Option` without a null of its own writes none back: the same to a reader that takes either).
fn plain(v: Value) -> Value {
    match v {
        Value::Number(n) => serde_json::json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(plain).collect()),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, plain(v)))
                .collect(),
        ),
        v => v,
    }
}

/// Where `a` and `b` differ, as paths (at most a few).
fn diff(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if out.len() > 12 {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => diff(&format!("{path}.{k}"), v, w, out),
                    None => out.push(format!("{path}.{k}: dropped")),
                }
            }
            for k in y.keys().filter(|k| !x.contains_key(*k)) {
                out.push(format!("{path}.{k}: added"));
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                diff(&format!("{path}[{i}]"), v, w, out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} became {b}")),
        _ => {}
    }
}

/// `json` read as `T` and written back says the same.
fn same<T: serde::de::DeserializeOwned + serde::Serialize>(what: &str, json: &str) -> T {
    let read: T = serde_json::from_str(json).unwrap_or_else(|e| {
        let at = e.column().saturating_sub(1).min(json.len());
        let from = json.floor_char_boundary(at.saturating_sub(300));
        panic!(
            "{what}: {e}\n…{}",
            &json[from..json.floor_char_boundary(at + 40)]
        )
    });
    let (a, b) = (
        plain(serde_json::from_str(json).unwrap()),
        plain(serde_json::to_value(&read).unwrap()),
    );
    let mut out = Vec::new();
    diff(what, &a, &b, &mut out);
    assert!(out.is_empty(), "{}", out.join("\n"));
    read
}

#[test]
fn the_village_saves_messages_read_whole() {
    let mut g = village();
    let layout = client_base::snapshot_layout::read_layout(&g.snapshot_layout()).unwrap();
    assert_eq!(layout.capacity as usize, sim_core::snapshot::CAPACITY);
    assert_eq!(
        layout.ticks_per_second,
        f64::from(sim_core::TICKS_PER_SECOND)
    );
    same::<client_base::snapshot_layout::SnapshotLayout>("layout", &g.snapshot_layout());
    let catalog: Catalog = same("catalog", &g.catalog());
    assert!(!catalog.careers.is_empty());
    let world: WorldUpdate = same("world", &g.structure_update(true));
    assert!(
        world.objects.as_ref().is_some_and(|o| o.len() > 100),
        "things"
    );
    assert!(world.walls.as_ref().is_some_and(|w| !w.is_empty()), "walls");
    let ui: UiUpdate = same("ui", &g.ui_update());
    assert!(ui.full, "the first UI update is whole");
    same::<Vec<ItemPlacement>>("items", &g.items());
    let events: Vec<SocialEvent> = same("events", &g.events());
    assert!(!events.is_empty());
    same::<Vec<SocialOption>>("socialOptions", &g.social_options(0, 1));
    same::<Vec<f64>>("lamps", &g.lamps_off());
    same::<Vec<f64>>("curtains", &g.curtains_shut());
    let water: Value = serde_json::from_str(&g.water_mask()).unwrap();
    same::<client_base::protocol_town::Rle>("water", &water["water"].to_string());
    // 40 game minutes at speed 3, then what changed: things by index, changed residents, a UI diff.
    g.command(r#"{"type":"setSpeed","speed":3}"#).unwrap();
    for _ in 0..40 * sim_core::TICKS_PER_MINUTE / u64::from(sim_core::clock::TICKS_PER_STEP[3]) {
        g.start_step();
        g.end_step();
    }
    let later: WorldUpdate = same("world later", &g.structure_update(false));
    assert!(later.version >= world.version);
    same::<UiUpdate>("ui later", &g.ui_update());
    same::<Vec<ItemPlacement>>("items later", &g.items());
}

#[test]
fn the_clients_commands_read_in_sim_core() {
    use client_base::protocol_command::Command;
    use client_base::protocol_worker::ToWorker;
    let commands = [
        Command::SetSpeed { speed: 2.0 },
        Command::SetAutonomy {
            enabled: false,
            household: Some(3.0),
        },
    ];
    for command in commands {
        // As the bridge sends it (JavaScript's numbers), and as the worker hands it on.
        let sent = client_base::js::stringify(&ToWorker::Command {
            command: command.clone(),
        });
        let heard: ToWorker<Value> = serde_json::from_str(&sent).unwrap();
        let ToWorker::Command { command: value } = heard else {
            panic!("{sent}")
        };
        sim_core::Command::from_json(&value.to_string())
            .unwrap_or_else(|e| panic!("{sent}: {}", e.message));
        // (Written as serde writes an f64, sim-core refuses it: `2.0` is not a whole number to it.)
        assert!(sim_core::Command::from_json(&serde_json::to_string(&command).unwrap()).is_err());
    }
}

#[test]
fn the_workers_messages_read_as_from_worker() {
    use client_base::protocol_worker::FromWorker;
    use serde_json::json;
    use sim_worker::wire;
    let mut g = village();
    let read =
        |text: String| serde_json::from_str::<FromWorker>(&text).unwrap_or_else(|e| panic!("{e}"));
    let ready = wire(
        json!({ "type": "ready", "speed": 1 }),
        &[("layout", &g.snapshot_layout()), ("catalog", &g.catalog())],
    );
    assert!(matches!(read(ready), FromWorker::Ready { speed, .. } if speed == 1.0));
    // (The first world has maps keyed by numbers: read through an internally tagged enum, they failed.)
    let world = wire(
        json!({ "type": "world", "view": 0 }),
        &[("world", &g.structure_update(true))],
    );
    let FromWorker::World { world, .. } = read(world) else {
        panic!("a world")
    };
    assert!(world.objects.is_some_and(|o| o.len() > 100));
    assert!(matches!(
        read(wire(json!({ "type": "ui" }), &[("ui", &g.ui_update())])),
        FromWorker::Ui { .. }
    ));
    assert!(matches!(
        read(wire(json!({ "type": "items" }), &[("items", &g.items())])),
        FromWorker::Items { .. }
    ));
    assert!(matches!(
        read(wire(json!({ "type": "starting" }), &[])),
        FromWorker::Starting {}
    ));
    let events = wire(
        json!({ "type": "events", "requestId": 3 }),
        &[("events", &g.events())],
    );
    assert!(matches!(read(events), FromWorker::Events { request_id, .. } if request_id == 3.0));
}
