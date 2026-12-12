//! A scene to play the directors in: a snapshot with residents and cars in it, a view that projects by a flat map.

use crate::feed::{Frame, Game, View};
use crate::testing::{Rig, rig, sim_layout};
use client_base::content_index::Content;
use client_base::render_types::{DoorSound, SeenBird, SimStride, WallMode};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::testing::merged_content;
use sim_core::snapshot::{self as s, sim};
use std::rc::Rc;

pub const ACTIONS: [&str; 6] = ["stand", "walk", "shower", "knock", "watch", "dance"];

pub fn content() -> Rc<Content> {
    thread_local! {
        static CONTENT: Rc<Content> = Rc::new(Content::new(merged_content()).expect("content"));
    }
    CONTENT.with(Rc::clone)
}

pub fn layout() -> SnapshotLayout {
    let mut l = sim_layout();
    l.sim = serde_json::from_value(serde_json::json!({
        "id": sim::ID, "x": sim::X, "z": sim::Z, "yaw": sim::YAW, "pose": sim::POSE, "moving": sim::MOVING,
        "social": sim::SOCIAL, "outcome": sim::OUTCOME, "partner": sim::PARTNER, "anim": sim::ANIM,
        "emotion": sim::EMOTION, "role": sim::ROLE, "away": sim::AWAY, "object": sim::OBJECT, "action": sim::ACTION,
        "objectDef": sim::OBJECT_DEF, "interaction": sim::INTERACTION, "recipe": sim::RECIPE, "plate": sim::PLATE,
    }))
    .expect("sim layout");
    l.actions = ACTIONS.iter().map(|a| a.to_string()).collect();
    l.items = Some(vec!["mealPlate".into()]);
    l
}

/// A snapshot: the hour, residents (id, x, z, action) and cars (shown, x, z, doors).
pub struct Snap {
    pub layout: SnapshotLayout,
    pub curr: Vec<f32>,
}

impl Snap {
    pub fn new(hour: f64) -> Snap {
        let layout = layout();
        let mut curr = vec![0.0; layout.capacity as usize];
        curr[2] = (hour * 60.0) as f32;
        Snap { layout, curr }
    }

    pub fn resident(&mut self, i: usize, id: f32, x: f32, z: f32, action: &str) {
        let a = ACTIONS.iter().position(|a| *a == action).expect("action") as f32;
        let o = s::HEADER_LEN + i * s::SIM_STRIDE;
        for (f, v) in [
            (sim::ID, id),
            (sim::X, x),
            (sim::Z, z),
            (sim::ACTION, a),
            (sim::OBJECT, -1.0),
            (sim::OBJECT_DEF, -1.0),
            (sim::INTERACTION, -1.0),
            (sim::RECIPE, 0.0),
            (sim::PLATE, 0.0),
        ] {
            self.curr[o + f] = v;
        }
        self.curr[s::header::SIM_COUNT] = (i + 1) as f32;
    }

    pub fn car(&mut self, i: usize, shown: f32, x: f32, z: f32, doors: f32) {
        let o = s::CAR_BASE + i * s::CAR_STRIDE;
        self.curr[o + s::car::SHOWN] = shown;
        self.curr[o + s::car::X] = x;
        self.curr[o + s::car::Z] = z;
        self.curr[o + s::car::DOORS] = doors;
        self.curr[s::header::CAR_COUNT] = (i + 1) as f32;
    }

    pub fn frame(&self, now: f64) -> Frame<'_> {
        Frame {
            curr: &self.curr,
            layout: &self.layout,
            now,
        }
    }
}

/// A flat map: world (x, z) is pixel (500 + 20 (x - 10), 350 + 20 (z - 10)); everyone's head is drawn.
pub struct Flat {
    pub radius: f64,
    pub strides: Vec<Option<SimStride>>,
    pub birds: Vec<SeenBird>,
    pub doors: Vec<DoorSound>,
    pub sung: Vec<(u32, f64)>,
    pub hidden: Vec<usize>,
}

impl Flat {
    pub fn new() -> Flat {
        Flat {
            radius: 24.0,
            strides: Vec::new(),
            birds: Vec::new(),
            doors: Vec::new(),
            sung: Vec::new(),
            hidden: Vec::new(),
        }
    }
}

impl View for Flat {
    fn project(&self, x: f64, _y: f64, z: f64) -> Option<[f64; 2]> {
        Some([500.0 + 20.0 * (x - 10.0), 350.0 + 20.0 * (z - 10.0)])
    }

    fn sim_head(&self, row: usize) -> Option<[f64; 3]> {
        (!self.hidden.contains(&row)).then_some([10.0 + row as f64, 1.6, 10.0])
    }

    fn sim_stride(&self, row: usize) -> Option<SimStride> {
        self.strides.get(row).cloned().flatten()
    }

    fn door_sounds(&mut self) -> Vec<DoorSound> {
        std::mem::take(&mut self.doors)
    }

    fn birds(&mut self) -> Vec<SeenBird> {
        self.birds.clone()
    }

    fn bird_sings(&mut self, id: u32, seconds: f64) {
        self.sung.push((id, seconds));
    }

    fn gust(&self, _x: f64, _z: f64) -> f64 {
        0.5
    }

    fn screen(&self) -> (f64, f64) {
        (1000.0, 700.0)
    }

    fn camera(&self) -> ([f64; 3], f64) {
        ([10.0, 0.0, 10.0], self.radius)
    }
}

pub fn game() -> Game {
    Game {
        speed: 1.0,
        town_open: false,
        storey: 0.0,
        walls: WallMode::Up,
    }
}

pub fn started() -> Rig {
    rig()
}

/// The records written with op `op`.
pub fn ops(m: &Rig, op: u32) -> Vec<crate::wire::Record> {
    m.port
        .log
        .iter()
        .filter(|r| r[0] & 0xff == op)
        .copied()
        .collect()
}

/// The level last set on `voice` (`wire::LEVEL`), if any.
pub fn last_level(m: &Rig, voice: u32) -> Option<f64> {
    ops(m, crate::wire::SET)
        .into_iter()
        .rev()
        .find(|r| r[0] >> 16 == voice && r[1] == crate::wire::LEVEL)
        .map(|r| f64::from(f32::from_bits(r[2])))
}
