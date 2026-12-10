//! What the directors read of the game: the picture's answers, the newest snapshot, the game's
//! state and the world's structure. The lot view gives `View` from its camera, its residents and its birds; the
//! tests give their own.

use client_base::protocol_build::ObjectPlacement;
use client_base::protocol_town::WorldMeta;
use client_base::render_types::{DoorSound, SeenBird, SimStride};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::StoreyLayout;
use std::rc::Rc;

/// The newest snapshot, as the frame has it: its floats, its layout and the frame's clock (ms).
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub curr: &'a [f32],
    pub layout: &'a SnapshotLayout,
    pub now: f64,
}

/// What the directors read of the game's state (`game.speed`, `game.townOpen`, `game.storey`, `game.walls`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Game {
    pub speed: f64,
    pub town_open: bool,
    pub storey: f64,
    /// `0` = Up, `1` = Cutaway, `2` = Down.
    pub walls: u8,
}

/// The renderer's answers (`Renderer.project`, `simHead`, `simStride`, `doorSounds`, `birds`, `birdSings`, `gust`)
/// and the camera's.
pub trait View {
    /// A world point on the canvas (CSS pixels; None: behind the camera).
    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]>;
    /// Where resident row `row`'s head is drawn (None: not drawn).
    fn sim_head(&self, row: usize) -> Option<[f64; 3]>;
    fn sim_stride(&self, row: usize) -> Option<SimStride>;
    /// The doors and gates that opened or fell shut since last asked.
    fn door_sounds(&mut self) -> Vec<DoorSound>;
    fn birds(&mut self) -> Vec<SeenBird>;
    /// The bird's head lifts as it sings for `seconds`.
    fn bird_sings(&mut self, id: u32, seconds: f64);
    /// The gust over the ground at a point (0 calm .. 1).
    fn gust(&self, x: f64, z: f64) -> f64;
    /// The canvas, CSS pixels (`window.innerWidth`, `innerHeight`).
    fn screen(&self) -> (f64, f64);
    /// What the camera looks at and how far it is (m).
    fn camera(&self) -> ([f64; 3], f64);
}

/// The world's structure as the sound reads it (a part of `WorldStructure`; the game's `World` is the same, in `Rc`s).
#[derive(Clone, Copy)]
pub struct WorldView<'a> {
    /// Changes when the rooms may have (`WorldStructure.version`).
    pub version: f64,
    pub width: f64,
    pub depth: f64,
    pub layout: StoreyLayout,
    pub rooms: &'a [u16],
    pub objects: &'a [Rc<ObjectPlacement>],
    pub floors: Option<&'a [[f64; 3]]>,
    pub meta: Option<&'a WorldMeta>,
}

impl WorldView<'_> {
    /// The ground's rows (the first storey's).
    pub fn ground_depth(&self) -> f64 {
        client_base::storeys::ground_depth(&self.layout)
    }
}
