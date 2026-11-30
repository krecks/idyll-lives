//! The session played natively: the village save in the simulation itself (`sim_worker::game`), its messages through
//! the bridge's core, the session's effects performed on both. `session.ts` has no unit tests, so the port is held to
//! a golden trace of the TS session on the same save (`tests/golden/session-village.json`, written by
//! `tools/bench/session-trace.mjs` from the TS client, never from here), and to the rules below it.

use super::keys::Key;
use super::*;
use crate::bridge::{Core, Parts};
use crate::state::{BuildTool, GameControls, GameMode};
use client_base::js;
use client_base::protocol_ui::SocialEvent;
use client_base::protocol_worker::FromWorker;
use client_base::settings::DEFAULT_SETTINGS;
use client_base::snapshot_layout::read_layout;
use client_logic::keys::KeyPress;
use serde_json::{Value, json};
use sim_worker::game::Game as Sim;
use std::io::Read;

fn public(path: &str) -> Vec<u8> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public")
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

/// What a click met, as the trace says the TS renderer said.
#[derive(Default, Clone)]
struct Hit {
    at: [f64; 2],
    pick: Pick,
    building: Option<f64>,
    sim: Option<f64>,
}

/// The picture as the rig sees it: the simulation's snapshot, and the click's pick.
struct View<'a> {
    snap: &'a [f32],
    layout: &'a SnapshotLayout,
    hit: &'a Hit,
    target: [f64; 3],
}

impl Seen for View<'_> {
    fn snapshot(&self) -> Option<(&[f32], &SnapshotLayout)> {
        Some((self.snap, self.layout))
    }
    fn pick(&self, _: f64, _: f64) -> Pick {
        self.hit.pick
    }
    fn sim_head(&self, row: usize) -> Option<[f64; 3]> {
        (Some(row as f64) == self.hit.sim).then_some([0.0, 1.6, 0.0])
    }
    fn project(&self, _: f64, _: f64, _: f64) -> Option<[f64; 2]> {
        Some(self.hit.at)
    }
    fn sim_spot(&self, id: f64) -> Option<[f64; 2]> {
        let o = (self.layout.header_len + id * self.layout.sim_stride) as usize;
        let at = |i: f64| f64::from(self.snap[o + i as usize]);
        (at(self.layout.sim.away) == 0.0).then(|| [at(self.layout.sim.x), at(self.layout.sim.z)])
    }
    fn height_at(&self, _: f64, _: f64) -> f64 {
        0.0
    }
    fn camera_target(&self) -> [f64; 3] {
        self.target
    }
    fn town_blend(&self) -> f64 {
        0.0
    }
    fn building_at(&self, _: f64, _: f64) -> Option<f64> {
        self.hit.building
    }
    fn item(&self, _: f64) -> Option<ItemPlacement> {
        None
    }
}

pub(crate) struct Rig {
    sim: Sim,
    core: Core,
    layout: SnapshotLayout,
    pub session: Session,
    pub now: f64,
    /// What the session posted to the simulation, as the trace writes it.
    posted: Vec<Value>,
    /// Every effect performed, in order.
    effects: Vec<Effect>,
    hit: Hit,
    /// The camera's target (None: the middle of the lot in view).
    target: Option<[f64; 3]>,
    view_seq: f64,
    sent: [Option<u32>; 5],
}

impl Rig {
    /// The village save opened as the TS client's `?state=village` page opens it, shown, run until the trace's
    /// script paused it, and paused.
    pub fn village(settings: Settings) -> Rig {
        let until = golden()["pausedAt"].as_f64().unwrap() as f32;
        let text = content();
        let mut save = String::new();
        flate2::read::GzDecoder::new(&public("bench/village.json.gz")[..])
            .read_to_string(&mut save)
            .unwrap();
        let mut sim = Sim::from_save(&text, &save).unwrap_or_else(|e| panic!("{}", e.message));
        let layout_json = sim.snapshot_layout();
        let layout = read_layout(&layout_json).unwrap();
        // The worker's start (`sim-worker/src/lib.rs`): the first UI view carries the save's own speed, then the
        // game is held at the speed the bridge starts it at (paused, until the reveal).
        let saved_speed = f64::from(sim.world.speed);
        let first = serde_json::from_str(&sim.ui_update()).unwrap();
        sim.command(r#"{"type":"setSpeed","speed":0}"#).unwrap();
        let mut core = Core::new(0.0);
        core.hear(
            FromWorker::Ready {
                layout: serde_json::from_str(&layout_json).unwrap(),
                catalog: serde_json::from_str(&sim.catalog()).unwrap(),
                speed: saved_speed,
            },
            Parts::default(),
            0.0,
        );
        let catalog = core.ready.as_ref().unwrap().catalog.clone();
        let session = Session::new(
            Start {
                content: Rc::new(Content::new(&text).unwrap()),
                catalog,
                saved_speed,
                household: String::new(),
                game_id: "game".into(),
                state_page: true,
            },
            &settings,
            0.0,
        );
        let mut rig = Rig {
            sim,
            core,
            layout,
            session,
            now: 0.0,
            posted: Vec::new(),
            effects: Vec::new(),
            hit: Hit::default(),
            target: None,
            view_seq: 0.0,
            sent: [None; 5],
        };
        rig.publish();
        rig.core
            .hear(FromWorker::Ui { ui: first }, Parts::default(), 0.0);
        rig.pump();
        rig.session.reveal(None);
        rig.pump();
        // The game ran from its reveal until the trace's script paused it: up to the same tick here.
        rig.run_to(until);
        rig.key("0");
        rig.frame(rig.now + 400.0);
        rig.posted.clear();
        rig.effects.clear();
        rig
    }

    /// The header's minute of the day (exact to the tick).
    fn minute(&self) -> f32 {
        self.sim.snapshot()[self.layout.header.minute as usize]
    }

    /// The simulation runs, at the speed it is at, until the snapshot's minute of the day is `minute` (a tick the
    /// TS client's simulation stood at); the HUD's updates and the frames go on meanwhile.
    fn run_to(&mut self, minute: f32) {
        let mut steps = 0;
        while self.minute() != minute {
            assert!(
                self.minute() < minute && steps < 200_000,
                "the simulation ran past minute {minute}: {}",
                self.minute()
            );
            self.sim.start_step();
            // (Super speed: a tick at a time, as far as the worker's time went.)
            while self.sim.world.speed == 4 && self.minute_after() < minute {
                if !self.sim.advance_more() {
                    break;
                }
            }
            self.sim.end_step();
            steps += 1;
            if steps % 6 == 0 {
                self.frame(self.now + 100.0);
            }
        }
        self.frame(self.now + 100.0);
    }

    /// The minute the snapshot will say once the step under way ends.
    fn minute_after(&mut self) -> f32 {
        self.sim.end_step();
        self.minute()
    }

    /// The settings the trace was taken under: nothing acts on its own.
    pub fn quiet() -> Settings {
        Settings {
            director_delay: 0.0,
            autosave_minutes: 0.0,
            auto_slow: false,
            sound: false,
            world_sound: false,
            voices: false,
            skip_quiet_hours: false,
            ..DEFAULT_SETTINGS
        }
    }

    /// What the worker's `publish(true)` sends: the lamps, the curtains, the world's changes, the food.
    fn publish(&mut self) {
        let sim = &mut self.sim;
        let structure = sim.structure_version();
        let changed = self.sent[0] != Some(structure);
        let lights = sim.lights_version();
        if changed || self.sent[2] != Some(lights) {
            self.sent[2] = Some(lights);
            let off = serde_json::from_str(&sim.lamps_off()).unwrap();
            self.core
                .hear(FromWorker::Lamps { off }, Parts::default(), self.now);
        }
        let curtains = sim.curtains_version();
        if changed || self.sent[3] != Some(curtains) {
            self.sent[3] = Some(curtains);
            let shut = serde_json::from_str(&sim.curtains_shut()).unwrap();
            self.core
                .hear(FromWorker::Curtains { shut }, Parts::default(), self.now);
        }
        if changed {
            let lot = sim.lot_version();
            let lot_changed = self.sent[1] != Some(lot);
            let world = serde_json::from_str(&sim.structure_update(lot_changed)).unwrap();
            self.sent[0] = Some(structure);
            self.sent[1] = Some(lot);
            let rooms = lot_changed.then(|| sim.rooms_changed()).flatten();
            let parts = Parts {
                rooms,
                ..Default::default()
            };
            let view = self.view_seq;
            self.core
                .hear(FromWorker::World { view, world }, parts, self.now);
        }
        let items = sim.items_version();
        if self.sent[4] != Some(items) {
            self.sent[4] = Some(items);
            let items = serde_json::from_str(&sim.items()).unwrap();
            self.core
                .hear(FromWorker::Items { items }, Parts::default(), self.now);
        }
    }

    /// The session's effects performed on the simulation, and what the simulation says back delivered, until
    /// nothing more is asked.
    pub fn pump(&mut self) {
        for _ in 0..8 {
            for effect in self.session.take() {
                self.effects.push(effect.clone());
                match effect {
                    Effect::Send(command) => {
                        self.posted.push(json!({ "send": command }));
                        if let Err(message) = self.sim.command(&js::stringify(&command)) {
                            let error = FromWorker::Error {
                                message,
                                fatal: false,
                                problem: None,
                            };
                            self.core.hear(error, Parts::default(), self.now);
                        }
                    }
                    Effect::Inspect(id) => {
                        self.posted.push(json!({ "inspect": id }));
                        self.sim.inspect(id.map(|id| id as u32));
                    }
                    Effect::View(region) => {
                        self.posted.push(json!({ "view": region }));
                        self.core.view(region);
                        self.core.outbox.clear();
                        self.view_seq += 1.0;
                        self.sim.set_view(region.map(|r| r.map(|v| v as i32)));
                        // (The world for the new view: sent again, as the worker does for a view.)
                        self.sent[0] = None;
                    }
                    Effect::Events => {
                        self.posted.push(json!({ "events": true }));
                        let events = serde_json::from_str(&self.sim.events()).unwrap();
                        self.session.journal(events);
                    }
                    Effect::SocialOptions { actor, target } => {
                        self.posted
                            .push(json!({ "socialOptions": [actor, target] }));
                        let options = self.sim.social_options(actor as u32, target as u32);
                        let options = serde_json::from_str(&options).map_err(|e| e.to_string());
                        self.session.social_options(target, options);
                    }
                    Effect::ResyncUi => {
                        self.posted.push(json!({ "resync": true }));
                        self.sim.resync_ui();
                    }
                    _ => {}
                }
            }
            self.publish();
            let ui = serde_json::from_str(&self.sim.ui_update()).unwrap();
            self.core
                .hear(FromWorker::Ui { ui }, Parts::default(), self.now);
            let delivery = self.core.deliver();
            self.session.at(self.now);
            self.session.deliver(&delivery);
            if !self.session.asked() {
                break;
            }
        }
    }

    /// Where the camera looks: where a test put it, else the middle of the lot in view.
    fn target(&self) -> [f64; 3] {
        let place = &self.session.game.place;
        let lot = place.view_plot.and_then(|v| place.plots.get(v as usize));
        let middle = lot.map_or([0.0; 3], |p| [p.x + p.w / 2.0, 0.0, p.z + p.d / 2.0]);
        self.target.unwrap_or(middle)
    }

    /// A frame at `now`, and what it asked for performed.
    pub fn frame(&mut self, now: f64) {
        self.now = now;
        let view = View {
            snap: self.sim.snapshot(),
            layout: &self.layout,
            hit: &self.hit,
            target: self.target(),
        };
        self.session.frame(now, &view);
        self.pump();
    }

    /// The simulation runs `steps` steps.
    pub fn run(&mut self, steps: u32) {
        for _ in 0..steps {
            self.sim.start_step();
            self.sim.end_step();
        }
        self.pump();
    }

    pub fn key(&mut self, name: &str) -> bool {
        let (shift, key) = match name.strip_prefix("Shift+") {
            Some(key) => (true, key),
            None => (false, name),
        };
        self.session.at(self.now);
        // (A key is input before it is a shortcut: `keydown`'s capture listener.)
        self.session.input();
        let took = self.session.key(&Key {
            press: KeyPress {
                key: key.to_string(),
                shift_key: shift,
                ..Default::default()
            },
            on_scene: true,
            ..Default::default()
        });
        self.pump();
        took
    }

    fn click(&mut self, hit: Hit) {
        self.hit = hit;
        self.session.at(self.now);
        self.session.input();
        let view = View {
            snap: self.sim.snapshot(),
            layout: &self.layout,
            hit: &self.hit,
            target: [0.0; 3],
        };
        self.session.click(self.hit.at[0], self.hit.at[1], &view);
        self.pump();
    }

    /// One of the trace's controls, by its TS name and arguments.
    fn control(&mut self, name: &str, args: &[Value]) {
        let num = |i: usize| args[i].as_f64().unwrap();
        let s = &mut self.session;
        s.at(self.now);
        match name {
            "setBuildTool" => s.set_build_tool(match args[0].as_str().unwrap() {
                "paint" => BuildTool::Paint,
                "roof" => BuildTool::Roof,
                "stairs" => BuildTool::Stairs,
                other => panic!("tool {other}"),
            }),
            "startPlacing" => s.start_placing(args[0].as_str().unwrap()),
            "cancelPlacing" => s.cancel_placing(),
            "startMoving" => s.start_moving(num(0)),
            "undo" => s.undo(),
            "redo" => s.redo(),
            "visit" => s.visit(num(0)),
            "goHome" => s.go_home(),
            "lookInside" => s.look_inside(args[0].as_f64()),
            "setWallMode" => s.set_wall_mode(match args[0].as_str().unwrap() {
                "up" => WallMode::Up,
                "down" => WallMode::Down,
                _ => WallMode::Cutaway,
            }),
            "setStorey" => s.set_storey(num(0)),
            "frameHouse" => s.frame_house(),
            "toggleJournal" => s.toggle_journal(),
            "openPauseMenu" => s.open_pause_menu(),
            "openPlanner" => s.open_planner(args.first().map(|who| who.as_f64())),
            "inspect" => s.inspect(args[0].as_f64()),
            "useObject" => s.use_object(num(0), num(1)),
            "switchLamp" => s.switch_lamp(num(0)),
            "walkTo" => s.walk_to(num(0), num(1), num(2)),
            other => panic!("control {other}"),
        }
        self.pump();
    }
}

/// Numbers as f64 and nulls dropped from objects (`sim-worker/tests/wire.rs` `plain`).
fn plain(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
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

fn golden() -> Value {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/session-village.json"
    );
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

// The golden trace: the TS session's own answers to 112 keys, controls and clicks on the village save. After each,
// the Rust session has posted the same to the simulation and holds the same state.
#[test]
fn the_session_plays_the_ts_sessions_trace() {
    let trace = golden();
    let mut rig = Rig::village(Rig::quiet());
    assert_eq!(
        plain(rig.session.trace()),
        plain(trace["start"].clone()),
        "the game as it opens"
    );
    assert_eq!(rig.session.home_lot(), trace["home"].as_f64());
    let mut wrong = Vec::new();
    for (i, step) in trace["steps"].as_array().unwrap().iter().enumerate() {
        let what = &step["do"];
        // (A step that found the game running met it where the TS's simulation had got to by then.)
        if rig.sim.world.speed != 0 {
            rig.run_to(step["at"].as_f64().unwrap() as f32);
            rig.posted.clear();
        }
        if let Some(key) = what["key"].as_str() {
            rig.key(key);
        } else if let Some(name) = what["control"].as_str() {
            rig.control(name, what["args"].as_array().unwrap());
        } else if what["store"] == "plannerOpen" {
            rig.session.game.live.planner_open = what["value"].as_bool().unwrap();
        } else if let Some(at) = what["click"].as_array() {
            let hit = &what["hit"];
            let pair = |v: &Value| Some([v[0].as_f64()?, v[1].as_f64()?]);
            rig.click(Hit {
                at: [at[0].as_f64().unwrap(), at[1].as_f64().unwrap()],
                pick: Pick {
                    ground: pair(&hit["ground"]),
                    object_id: hit["object"].as_f64(),
                    item_id: hit["item"].as_f64(),
                },
                building: hit["building"].as_f64(),
                sim: hit["sim"].as_f64(),
            });
        } else {
            panic!("step {i}: {what}");
        }
        // (The TS page was read 400 ms after each step, frames drawn in between.)
        rig.frame(rig.now + 400.0);
        let sent = plain(Value::Array(std::mem::take(&mut rig.posted)));
        let state = plain(rig.session.trace());
        if sent != plain(step["sent"].clone()) {
            wrong.push(format!(
                "step {i} {what}: sent {sent}, the TS {}",
                step["sent"]
            ));
        }
        let want = plain(step["state"].clone());
        if state != want {
            let differ: Vec<String> = want
                .as_object()
                .unwrap()
                .keys()
                .chain(state.as_object().unwrap().keys())
                .filter(|k| state.get(k.as_str()) != want.get(k.as_str()))
                .map(|k| format!("{k}: {} (the TS {})", state[k.as_str()], want[k.as_str()]))
                .collect();
            wrong.push(format!("step {i} {what}: {}", differ.join("; ")));
            // (One wrong state is told once: the rest follows from it.)
            break;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(trace["steps"].as_array().unwrap().len() > 100);
}

fn event(id: f64, kind: &str, a: f64, importance: f64) -> SocialEvent {
    serde_json::from_value(
        json!({ "id": id, "tick": 0, "kind": kind, "a": a, "b": a, "importance": importance }),
    )
    .unwrap()
}

// `onStory`: the household's news in the feed (three at most, twelve seconds each), the neighbours' left out; a
// big moment chimes and slows the game for 25 s, then the speed the player had comes back.
#[test]
fn the_feed_and_the_slow_down() {
    let mut rig = Rig::village(Settings {
        auto_slow: true,
        ..Rig::quiet()
    });
    let mine = rig.session.game.people.player_sims();
    let other = rig.session.game.people.roster.iter().map(|s| s.id);
    let other = other.into_iter().find(|id| !mine.contains(id)).unwrap();
    rig.key("3");
    assert_eq!(rig.session.game.clock.speed, 3.0);
    rig.effects.clear();
    rig.session.at(rig.now);
    rig.session.on_story(&[
        event(9001.0, "met", other, 2.0),
        event(9002.0, "met", mine[0], 0.0),
        event(9003.0, "skillUp", mine[0], 0.0),
        event(9004.0, "promoted", mine[0], 1.0),
        event(9005.0, "becameFriends", mine[0], 1.0),
        event(9006.0, "died", mine[0], 2.0),
    ]);
    rig.pump();
    let feed = |rig: &Rig| -> Vec<f64> {
        let feed = &rig.session.game.live.feed;
        feed.iter().map(|f| f.event.id).collect()
    };
    assert_eq!(feed(&rig), [9004.0, 9005.0, 9006.0]);
    assert!(rig.effects.contains(&Effect::Sound("notifyLow")));
    assert_eq!(rig.session.game.clock.speed, 1.0);
    let toasts = &rig.session.game.toasts.list;
    assert!(toasts.iter().any(|t| t.text == "Slowed down for a moment"));
    // The game's own speed is silent: no blip for it.
    assert!(!rig.effects.contains(&Effect::Sound("speed")));
    rig.frame(rig.now + story::SLOW_MS - 10.0);
    assert_eq!(rig.session.game.clock.speed, 1.0);
    rig.frame(rig.now + 20.0);
    assert_eq!(rig.session.game.clock.speed, 3.0);
    // A speed the player picks meanwhile stays.
    rig.session.on_story(&[event(9007.0, "born", mine[0], 2.0)]);
    rig.pump();
    assert!(rig.effects.contains(&Effect::Sound("notify")));
    rig.key("2");
    rig.frame(rig.now + story::SLOW_MS + 10.0);
    assert_eq!(rig.session.game.clock.speed, 2.0);
    // An old entry leaves the feed when news comes after its twelve seconds.
    rig.session.at(rig.now);
    rig.session
        .on_story(&[event(9008.0, "promoted", mine[0], 1.0)]);
    assert_eq!(feed(&rig), [9008.0]);
    assert_eq!(story::story_tone("born"), "love");
    assert_eq!(story::story_tone("fired"), "bad");
    assert_eq!(story::story_tone("promoted"), "good");
}

// `followStorey` and the cost rule on it: the view follows the resident looked at 8 s after a storey was chosen,
// but not while the camera is away from the lot (the cutaway's rebuild would be for nobody), and that is counted.
#[test]
fn the_storey_follows_only_where_it_is_seen() {
    let mut rig = Rig::village(Rig::quiet());
    let up = rig.session.game.place.storey;
    assert_eq!(
        up, 1.0,
        "the first of the household stands upstairs in this save"
    );
    assert_eq!(rig.session.counts.storey_follows, 1);
    rig.session.at(rig.now);
    rig.session.set_storey(0.0);
    rig.frame(rig.now + frame::STOREY_STAY_MS - 100.0);
    assert_eq!(
        rig.session.game.place.storey, 0.0,
        "a chosen storey stays 8 s"
    );
    // The camera 100 m off the lot: left alone, and counted.
    let lot = rig.session.game.place.plots[rig.session.home_lot().unwrap() as usize].clone();
    rig.target = Some([lot.x + lot.w + 100.0, 0.0, lot.z]);
    rig.frame(rig.now + 400.0);
    rig.frame(rig.now + 400.0);
    assert_eq!(rig.session.game.place.storey, 0.0);
    assert_eq!(rig.session.counts.storey_unseen, 2);
    assert_eq!(rig.session.counts.storey_follows, 1);
    // Back over the lot: followed, once.
    rig.target = None;
    rig.effects.clear();
    rig.frame(rig.now + 400.0);
    assert_eq!(rig.session.game.place.storey, up);
    assert_eq!(rig.session.counts.storey_follows, 2);
    assert!(rig.effects.contains(&Effect::Storey(up)));
    // Not in Build mode.
    rig.session.set_mode(GameMode::Build);
    rig.session.set_storey(0.0);
    rig.frame(rig.now + frame::STOREY_STAY_MS + 400.0);
    assert_eq!(rig.session.game.place.storey, 0.0);
}

// The cost rules of RUST-PLAN.md 5 that are the session's, each by its count.
#[test]
fn the_cost_rules_are_counted() {
    let mut rig = Rig::village(Rig::quiet());
    // The full town's stream: asked once, at the reveal, not before.
    assert_eq!(rig.session.counts.town_streams, 1);
    rig.session.reveal(None);
    assert_eq!(rig.session.counts.town_streams, 1);
    // The catalog's pictures wait for a quiet stream, then 4 s; in Live they are held.
    rig.frame(rig.now + 10_000.0);
    assert_eq!(rig.session.counts.catalog_aheads, 0);
    rig.session.at(rig.now);
    rig.session.stream_settled();
    rig.effects.clear();
    rig.frame(rig.now + frame::PREFETCH_PICTURES_MS - 1.0);
    assert_eq!(rig.session.counts.catalog_aheads, 0);
    rig.frame(rig.now + 2.0);
    let c = &rig.session.counts;
    assert_eq!((c.catalog_aheads, c.catalog_waits), (1, 1));
    let at = rig.effects.iter().position(|e| *e == Effect::CatalogAhead);
    assert_eq!(rig.effects[at.unwrap() - 1], Effect::CatalogHold(true));
    rig.frame(rig.now + 10_000.0);
    assert_eq!(rig.session.counts.catalog_aheads, 1);
    // The thing in hand is named every frame and told only when it changes.
    let (frames, changes) = (
        rig.session.counts.held_frames,
        rig.session.counts.held_changes,
    );
    rig.effects.clear();
    for _ in 0..10 {
        rig.frame(rig.now + 16.0);
    }
    assert_eq!(rig.session.counts.held_frames, frames + 10);
    assert_eq!(rig.session.counts.held_changes, changes);
    assert!(!rig.effects.iter().any(|e| matches!(e, Effect::Held(_))));
    let thing = rig.session.game.place.objects[0].id;
    rig.session.start_moving(thing);
    rig.frame(rig.now + 16.0);
    rig.frame(rig.now + 16.0);
    assert_eq!(rig.session.counts.held_changes, changes + 1);
    assert!(rig.effects.contains(&Effect::Held(Some(thing))));
    rig.session.set_mode(GameMode::Live);
    rig.pump();
    // Back from a hidden tab: the HUD from a full update; hiding asks for none.
    rig.posted.clear();
    rig.session.visible(false);
    rig.pump();
    assert_eq!(rig.session.counts.ui_resyncs, 0);
    let before = rig.session.game.people.generation();
    rig.session.visible(true);
    rig.pump();
    assert_eq!(rig.session.counts.ui_resyncs, 1);
    assert!(rig.posted.contains(&json!({ "resync": true })));
    assert!(
        rig.session.game.people.generation() > before,
        "a full update came"
    );
    // The flats' poll: at most every 250 ms.
    let from = rig.now;
    let asked = (0..100).filter(|i| rig.session.flats_due(f64::from(*i) * 10.0 + from));
    assert_eq!(asked.count(), 4);
    assert_eq!(rig.session.counts.flats_asks, 4);
    // The quiet interface: the mouse wakes it once, for 3 s after its last move.
    rig.session.at(rig.now);
    rig.session.moved();
    rig.session.at(rig.now + 1000.0);
    rig.session.moved();
    assert_eq!(rig.session.counts.hud_wakes, 1);
    rig.frame(rig.now + 3900.0);
    assert!(rig.session.game.live.hud_awake);
    rig.frame(rig.now + 200.0);
    assert!(!rig.session.game.live.hud_awake);
    // HUD updates that change nothing leave the state's groups unwritten (the game is paused: the clock's too).
    rig.key("0");
    rig.pump();
    let gens = |rig: &Rig| {
        let g = &rig.session.game;
        [
            g.clock.generation(),
            g.people.generation(),
            g.place.generation(),
            g.live.generation(),
            g.build.generation(),
        ]
    };
    let (was, unchanged) = (gens(&rig), rig.session.counts.ui_unchanged);
    for _ in 0..5 {
        rig.pump();
    }
    assert_eq!(gens(&rig), was);
    assert_eq!(rig.session.counts.ui_unchanged, unchanged + 5);
    // The town map's dots, counted as they are asked for.
    let snap = rig.sim.snapshot().to_vec();
    let dots = rig.session.map_dots(&View {
        snap: &snap,
        layout: &rig.layout,
        hit: &Hit::default(),
        target: [0.0; 3],
    });
    assert!(dots.iter().filter(|d| d.mine).count() >= 1 && dots.len() > 50);
    assert_eq!(rig.session.counts.map_dots, 1);
    assert_eq!(rig.session.stats()["townStreams"], 1);
}

// Autosaves: by the timer (not under the pause menu), on leaving the page at most once a minute, a failure told
// once; the record says who and when.
#[test]
fn autosaves() {
    let mut rig = Rig::village(Settings {
        autosave_minutes: 5.0,
        ..Rig::quiet()
    });
    let saves = |rig: &Rig| {
        rig.effects
            .iter()
            .filter(|e| **e == Effect::Autosave)
            .count()
    };
    // Nothing to lose yet: leaving in the first minute doesn't autosave.
    rig.session.at(rig.now + 30_000.0);
    rig.session.leave_page();
    rig.pump();
    assert_eq!(saves(&rig), 0);
    rig.now += autosave::LEAVE_AUTOSAVE_MS + 1.0;
    rig.session.at(rig.now);
    rig.session.visible(false);
    rig.pump();
    assert_eq!(saves(&rig), 1);
    rig.now += 30_000.0;
    rig.session.at(rig.now);
    rig.session.leave_page();
    rig.pump();
    assert_eq!(saves(&rig), 1, "at most once a minute");
    // The timer: five minutes from the setting.
    rig.frame(299_000.0);
    assert_eq!(saves(&rig), 1);
    rig.session.game.live.pause_menu = true;
    rig.frame(301_000.0);
    assert_eq!(saves(&rig), 1, "not under the pause menu");
    rig.session.game.live.pause_menu = false;
    rig.frame(601_000.0);
    assert_eq!(saves(&rig), 2);
    // The record.
    let name = rig.session.autosave_name();
    let picture = Some("data:pic".to_string());
    let record = rig
        .session
        .record(&name, "slot", true, "{}".into(), picture, 5.0);
    assert_eq!(
        record.meta.name,
        format!("{} · Autosave", record.meta.household)
    );
    assert!(!record.meta.household.is_empty() && record.meta.members.len() == 4);
    assert_eq!(record.meta.game.as_deref(), Some("game"));
    let again = rig
        .session
        .record("mine", "slot2", false, "{}".into(), None, 6.0);
    assert_eq!(again.meta.thumbnail.as_deref(), Some("data:pic"));
    // A failed autosave is told once.
    rig.session.saved(true, Err("no room".into()));
    rig.session.saved(true, Err("no room".into()));
    let toasts = &rig.session.game.toasts.list;
    let told = toasts
        .iter()
        .filter(|t| t.text.starts_with("Autosave failed: no room"));
    assert_eq!(told.count(), 1);
    // Once the simulation stopped there is nothing to save, and the crash screen says so.
    rig.effects.clear();
    rig.session.deliver(&crate::bridge::Delivery {
        fatal: Some("it broke".into()),
        ..Default::default()
    });
    rig.session.autosave_now();
    for effect in rig.session.take() {
        rig.effects.push(effect);
    }
    assert_eq!(saves(&rig), 0);
    assert!(!rig.session.alive());
    let crash =
        |e: &Effect| matches!(e, Effect::Crash(c) if c.kind == "sim" && c.detail == "it broke");
    assert!(rig.effects.iter().any(crash));
    assert!(!rig.session.key(&Key::plain(" ")));
    assert!(rig.session.key(&Key::plain("F8")));
}

// A click on someone else with one of the household looked at: what they may do together, asked of the simulation.
// Without anyone looked at, the click looks at them; again, away.
#[test]
fn a_click_on_a_resident() {
    let mut rig = Rig::village(Rig::quiet());
    let mine = rig.session.game.people.player_sims();
    let on = |sim: f64| Hit {
        at: [300.0, 200.0],
        sim: Some(sim),
        ..Default::default()
    };
    rig.click(on(mine[1]));
    assert_eq!(rig.session.game.people.inspected, Some(mine[1]));
    assert_eq!(rig.session.game.people.selected, mine[1]);
    rig.click(on(mine[1]));
    assert_eq!(rig.session.game.people.inspected, None);
    rig.session.inspect(Some(mine[0]));
    rig.effects.clear();
    rig.click(on(mine[1]));
    let menu = rig.session.game.live.social_menu.clone().unwrap();
    assert_eq!((menu.actor, menu.target), (mine[0], mine[1]));
    assert!(rig.effects.contains(&Effect::Sound("menu")));
    let options = menu.options.expect("the simulation's answer");
    assert!(options.len() > 3);
    // Choosing one: sent for the one who acts on orders, the menu closed.
    rig.posted.clear();
    rig.session.socialize(mine[1], options[0].index);
    rig.pump();
    assert!(rig.session.game.live.social_menu.is_none());
    assert_eq!(rig.posted[0]["send"]["type"], "social");
    let talk = Effect::Conversation {
        a: mine[0],
        b: mine[1],
    };
    assert!(rig.effects.contains(&talk));
    // An answer for a menu no longer open is dropped.
    rig.session.social_options(mine[1], Ok(Vec::new()));
    assert!(rig.session.game.live.social_menu.is_none());
    // A building past the lot: its card.
    let plots = &rig.session.game.place.plots;
    let other = plots.iter().find(|p| p.public).unwrap().id;
    rig.click(Hit {
        building: Some(other),
        ..Default::default()
    });
    let chosen = rig.session.town_hud.chosen.clone().unwrap();
    let there =
        matches!(chosen.kind, crate::state::ChosenKind::Place { plot: Some(p), .. } if p == other);
    assert!(there, "{chosen:?}");
}

// What was sent is what happens: the resident told to use the sofa goes and sits on it; the roaming camera opens
// only lots the household may see into.
#[test]
fn the_village_plays() {
    let mut rig = Rig::village(Rig::quiet());
    let trace = golden();
    let steps = trace["steps"].as_array().unwrap();
    let used = steps.iter().find(|s| s["do"]["control"] == "useObject");
    let sofa = used.unwrap()["do"]["args"][0].as_f64().unwrap();
    let who = rig.session.game.people.selected;
    rig.session.open_menu(sofa, 10.0, 10.0);
    let menu = rig.session.game.live.menu.clone().unwrap();
    rig.session.use_object(sofa, menu.items[0].index);
    rig.key("3");
    let mut used = false;
    for _ in 0..40 {
        rig.run(60);
        let o = (rig.layout.header_len + who * rig.layout.sim_stride) as usize;
        if f64::from(rig.sim.snapshot()[o + rig.layout.sim.object as usize]) == sofa {
            used = true;
            break;
        }
    }
    assert!(used, "the resident never used the sofa");
    let sim = rig.session.game.people.sim(who).unwrap();
    let doing = sim.actions.first().map(|a| a.label.clone());
    assert_eq!(doing.as_deref(), Some(menu.items[0].label.as_str()));
    assert!(rig.session.counts.ui_updates > 5);
    // The roaming camera: a neighbour's lot stays closed, the home opens.
    let home = rig.session.home_lot().unwrap();
    let place = &rig.session.game.place;
    let neighbour = place.plots.iter().find(|p| !p.public && p.id != home);
    let neighbour = neighbour.unwrap().id;
    assert!(!rig.session.focus_lot(neighbour));
    assert_eq!(rig.session.game.place.view_plot, Some(home));
    rig.session.look_inside(Some(neighbour));
    assert_eq!(rig.session.game.place.view_plot, Some(neighbour));
    assert!(rig.session.focus_lot(neighbour));
    assert!(rig.session.focus_lot(home));
    assert_eq!(rig.session.game.place.look_inside, None);
    assert_eq!(rig.session.game.place.view_plot, Some(home));
    // The hooks' answers.
    assert_eq!(rig.session.osw_view(), json!(home));
    assert_eq!(rig.session.osw_home()["id"], json!(home));
    assert_eq!(
        rig.session.osw_watch(),
        json!({ "mode": "live", "watching": false })
    );
    assert!(rig.session.osw_objects().as_array().unwrap().len() > 100);
    assert_eq!(rig.session.osw_build()["tab"], "furnish");
}
