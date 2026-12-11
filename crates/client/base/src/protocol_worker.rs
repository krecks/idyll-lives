//! The sim worker's messages (`ToWorker`, `SimThreadStats`, `FromWorker`).
//!
//! On the port a message is an array: its JSON (UTF-8 bytes) and then its binary parts, transferred
//! (`client_web::sab::post`): `init` and `check` the content and the lot or save, `ready` the shared snapshot, `world`
//! the rooms and the meshes, `saved` the save. Big texts never go inside the JSON as strings.
//!
//! `ToWorker` is internally tagged (`{ "type": ..., ... }`). `FromWorker` is externally tagged (`{ "world": { ...
//! } }`): serde reads such a variant straight from the text, where an internally tagged one is first buffered whole
//! (the village's first world is megabytes) and then fails on maps keyed by numbers.

use crate::protocol_build::ItemPlacement;
use crate::protocol_command::Command;
use crate::protocol_town::Rle;
use crate::protocol_ui::{Catalog, SaveProblem, SocialEvent, SocialOption, UiUpdate};
use crate::protocol_world::WorldUpdate;
use serde::{Deserialize, Serialize};

/// A tile rectangle `[x0, z0, x1, z1)`.
pub type Region = [f64; 4];

/// `?debug`'s `__crash`: the next step panics, an error nobody catches, or the worker hangs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Crash {
    Panic,
    Throw,
    Hang,
}

/// What the client tells the sim worker. `C` is the command type: the client's own `Command`; the worker reads it
/// as a JSON value and hands it to sim-core as it came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToWorker<C = Command> {
    /// A game starts (one replaces the last: the page keeps one sim worker). Parts: the merged content, then the lot
    /// (with `seed`: a fresh lot) or the save (without). `speed`: the clock's speed from the first step (0: paused).
    /// `view`: the lot in view already known (as a `View` asks for it, counted 0): its first world comes with the
    /// lot's meshes, no `View` waited for.
    Init {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<Region>,
    },
    /// Only checks that a save opens (an imported file); answered with `checked`. Parts: the content, the save.
    Check,
    Command {
        command: C,
    },
    Save {
        request_id: f64,
    },
    SocialOptions {
        request_id: f64,
        actor: f64,
        target: f64,
    },
    /// The whole story log.
    Events {
        request_id: f64,
    },
    /// The household's home as a blueprint.
    Blueprint {
        request_id: f64,
        household: f64,
    },
    /// The land shaped (a `Command::ShapeLand`): answered with `shaped`, or `failed` with why it was refused.
    ShapeLand {
        request_id: f64,
        command: C,
    },
    /// The water mask as it is now: answered with `waterMask`.
    WaterMask {
        request_id: f64,
    },
    /// The resident whose panel is open (their details and relationships are sent too); null: none.
    Inspect {
        sim: Option<f64>,
    },
    /// The next UI update sends everything.
    Resync,
    /// Which part of the town to build geometry for; null = everything. `seq` comes back with the worlds built for it.
    View {
        region: Option<Region>,
        seq: f64,
    },
    /// The camera's stream rectangle: the sim's full-detail area.
    Watch {
        region: Option<Region>,
    },
    DebugCrash {
        what: Crash,
    },
    /// Fixed-step playback: `frames` stops the worker's own clock, and only `advance` runs ticks from then on.
    Pace {
        frames: bool,
    },
    /// Fixed-step playback: runs `ticks` ticks now, publishes what they changed, and answers with `advanced`.
    Advance {
        request_id: f64,
        ticks: f64,
    },
    /// The game ended: the worker lets it go (new in the Rust client: the worker outlives a game).
    End,
}

/// How the sim worker kept up over the last second (for the debug overlay).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimThreadStats {
    /// Steps run in the last second, and the rate the sim aims for.
    pub steps_per_second: f64,
    pub target_per_second: f64,
    /// Ticks run in the last second (at super speed, as many as fitted in the steps' time).
    pub ticks_per_second: f64,
    /// Time per step (advance, snapshot, UI view), average and worst, ms.
    pub step_ms: f64,
    pub step_max_ms: f64,
    /// Share of the second the worker spent working, 0..1.
    pub busy: f64,
    /// Size of the simulation's wasm memory, bytes.
    pub memory_bytes: f64,
    /// Of `step_ms`: the ticks', and what went to the client after them (snapshot, world, items, ui) with its
    /// worst; the lot meshes built for the world, mean a step and worst; the JSON said, bytes a second. Timed by
    /// the bench builds only (`sim-worker/bench`), 0 while fixed-step playback holds the clock.
    #[serde(default)]
    pub tick_ms: f64,
    #[serde(default)]
    pub wire_ms: f64,
    #[serde(default)]
    pub wire_max_ms: f64,
    #[serde(default)]
    pub mesh_ms: f64,
    #[serde(default)]
    pub mesh_max_ms: f64,
    #[serde(default)]
    pub wire_bytes: f64,
}

/// What the sim worker tells the client (the JSON part; binary parts as said).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FromWorker {
    /// A start is under way and making progress.
    Starting {},
    /// The game opened. `layout`: sim-core's snapshot layout (read with `snapshot_layout::read_layout`). `speed`:
    /// the game's own speed as it opened (a save's), before `init`'s held it. Part: the shared snapshot.
    Ready {
        layout: serde_json::Value,
        catalog: Box<Catalog>,
        speed: f64,
    },
    /// What changed of the world structure; `view`: the `seq` of the view it was built for. Parts: the rooms
    /// (`Uint16Array`) or null, then the meshes when they came (walls, low walls, floors: positions, normals, uvs,
    /// indices each).
    World {
        view: f64,
        world: Box<WorldUpdate>,
    },
    Items {
        items: Vec<ItemPlacement>,
    },
    Lamps {
        off: Vec<f64>,
    },
    Curtains {
        shut: Vec<f64>,
    },
    Ui {
        ui: Box<UiUpdate>,
    },
    /// Part: the save (UTF-8).
    Saved {
        request_id: f64,
    },
    SocialOptions {
        request_id: f64,
        options: Vec<SocialOption>,
    },
    Events {
        request_id: f64,
        events: Vec<SocialEvent>,
    },
    /// JSON, or null with `error`.
    Blueprint {
        request_id: f64,
        data: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    Shaped {
        request_id: f64,
    },
    WaterMask {
        request_id: f64,
        water: Rle,
        width: f64,
        depth: f64,
    },
    /// About once a second.
    Stats {
        stats: SimThreadStats,
    },
    /// A request that couldn't be answered.
    Failed {
        request_id: f64,
        message: String,
    },
    /// `fatal`: the simulation stopped for good. `problem`: the game couldn't start because of its save.
    Error {
        message: String,
        fatal: bool,
        #[serde(default)]
        problem: Option<SaveProblem>,
    },
    /// A save `check`ed: `problem` null if it opens.
    Checked {
        problem: Option<SaveProblem>,
        message: String,
    },
    /// An `advance` done: the ticks it ran (fewer once the game is paused).
    Advanced {
        request_id: f64,
        ticks: f64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_worker_is_tagged_by_type() {
        let m: ToWorker = ToWorker::View {
            region: Some([1.0, 2.0, 3.0, 4.0]),
            seq: 7.0,
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"type":"view","region":[1.0,2.0,3.0,4.0],"seq":7.0}"#
        );
        let m: ToWorker = ToWorker::SocialOptions {
            request_id: 3.0,
            actor: 1.0,
            target: 2.0,
        };
        let back: ToWorker<serde_json::Value> =
            serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert!(matches!(back, ToWorker::SocialOptions { request_id, .. } if request_id == 3.0));
        let crash: ToWorker<serde_json::Value> =
            serde_json::from_str(r#"{"type":"debugCrash","what":"hang"}"#).unwrap();
        assert_eq!(crash, ToWorker::DebugCrash { what: Crash::Hang });
    }

    #[test]
    fn stats_read_with_and_without_the_step_split() {
        let paced = r#"{"stats":{"stats":{"stepsPerSecond":0,"targetPerSecond":60,"ticksPerSecond":0,"stepMs":0,"stepMaxMs":0,"busy":0,"memoryBytes":9}}}"#;
        let Ok(FromWorker::Stats { stats }) = serde_json::from_str(paced) else {
            panic!("stats without the split")
        };
        assert_eq!((stats.memory_bytes, stats.wire_ms), (9.0, 0.0));
        let live = paced.replace(r#""memoryBytes":9"#, r#""memoryBytes":9,"tickMs":1.5,"wireMs":0.5,"wireMaxMs":2,"meshMs":0.1,"meshMaxMs":3,"wireBytes":800"#);
        let Ok(FromWorker::Stats { stats }) = serde_json::from_str(&live) else {
            panic!("stats with the split")
        };
        assert_eq!(
            (stats.tick_ms, stats.mesh_max_ms, stats.wire_bytes),
            (1.5, 3.0, 800.0)
        );
    }

    #[test]
    fn from_worker_reads_the_workers_json() {
        let m: FromWorker =
            serde_json::from_str(r#"{"error":{"message":"no","fatal":true,"problem":"tooNew"}}"#)
                .unwrap();
        assert_eq!(
            m,
            FromWorker::Error {
                message: "no".into(),
                fatal: true,
                problem: Some(SaveProblem::TooNew)
            }
        );
        let m: FromWorker =
            serde_json::from_str(r#"{"failed":{"requestId":4,"message":"x"}}"#).unwrap();
        assert!(matches!(m, FromWorker::Failed { request_id, .. } if request_id == 4.0));
    }
}
