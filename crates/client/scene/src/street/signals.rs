//! The traffic lights' signal heads as the snapshot has them (`render/shared/signals.ts`): where each pole stands, which way
//! its head faces, which lamp it shows and whether its pedestrians' head shows walk, read every frame into arrays made once
//! (`SignalRows::read`), with what changed; which rows get a pedestrians' head (`crosswalk_rows`), and that head's geometry.

use crate::geometry::{Geo, V3};
use crate::roads::road_meshes::town_roads;
use client_base::js;
use client_base::protocol_world::WorldStructure;
use client_base::snapshot_layout::{LightStates, SnapshotLayout};
use client_worldgen::junctions::has_sidewalks;
use std::sync::OnceLock;

pub const RED: u8 = 0;
pub const AMBER: u8 = 1;
pub const GREEN: u8 = 2;
/// The lenses top to bottom, as the model's lens materials are named.
pub const SIGNAL_LAMPS: [&str; 3] = ["red", "amber", "green"];
/// Signal heads read at most (sim-core `snapshot::MAX_LIGHTS`, when the layout doesn't say).
pub const MOST_SIGNALS: usize = 512;

/// What changed in the rows since the last read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SignalChange {
    pub placed: bool,
    pub lit: bool,
}

/// The heads to be seen in the newest snapshot (rows not shown left out), read again each frame.
pub struct SignalRows {
    pub count: usize,
    pub most: usize,
    pub x: Vec<f32>,
    pub z: Vec<f32>,
    pub yaw: Vec<f32>,
    pub lamp: Vec<u8>,
    pub walk: Vec<u8>,
    pub row: Vec<u16>,
}

impl Default for SignalRows {
    fn default() -> Self {
        SignalRows::new(MOST_SIGNALS)
    }
}

impl SignalRows {
    pub fn new(most: usize) -> SignalRows {
        SignalRows {
            count: 0,
            most,
            x: vec![0.0; most],
            z: vec![0.0; most],
            yaw: vec![0.0; most],
            lamp: vec![0; most],
            walk: vec![0; most],
            row: vec![0; most],
        }
    }

    /// The heads in `snap` (laid out as `layout`; one without them: none), and what changed since the last read.
    pub fn read(&mut self, snap: &[f32], layout: &SnapshotLayout) -> SignalChange {
        let mut change = SignalChange::default();
        let get = |i: f64| snap.get(i as usize).copied().unwrap_or(0.0) as f64;
        let room = self
            .most
            .min(layout.max_lights.map_or(MOST_SIGNALS, |m| m as usize));
        let rows = match (
            &layout.light,
            layout.light_base,
            layout.light_stride,
            layout.header.light_count,
        ) {
            (Some(_), Some(_), Some(_), Some(at)) => {
                (room as i64).min(js::to_int32(get(at)) as i64).max(0) as usize
            }
            _ => 0,
        };
        let mut n = 0;
        if let (Some(f), Some(base), Some(stride)) =
            (&layout.light, layout.light_base, layout.light_stride)
        {
            for k in 0..rows {
                let o = base + k as f64 * stride;
                if get(o + f.shown) == 0.0 {
                    continue;
                }
                let (x, z, yaw, state) = (
                    get(o + f.x) as f32,
                    get(o + f.z) as f32,
                    get(o + f.yaw) as f32,
                    get(o + f.state),
                );
                let lamp = lamp_of(state, &f.states);
                let walk = walk_of(state, &f.states) as u8;
                if n >= self.count || self.x[n] != x || self.z[n] != z || self.yaw[n] != yaw {
                    change.placed = true;
                } else if self.lamp[n] != lamp || self.walk[n] != walk {
                    change.lit = true;
                }
                self.x[n] = x;
                self.z[n] = z;
                self.yaw[n] = yaw;
                self.lamp[n] = lamp;
                self.walk[n] = walk;
                if self.row[n] != k as u16 {
                    change.placed = true;
                }
                self.row[n] = k as u16;
                n += 1;
            }
        }
        if n != self.count {
            change.placed = true;
        }
        self.count = n;
        if change.placed {
            change.lit = true;
        }
        change
    }

    /// None read (a new world: the next read places them all).
    pub fn clear(&mut self) {
        self.count = 0;
    }
}

/// Per snapshot row, whether its head's arm has a crosswalk (so its pole gets the pedestrians' head); None: the structure
/// doesn't say which arm a row is (every head has it).
pub fn crosswalk_rows(world: &WorldStructure) -> Option<Vec<u8>> {
    let list = world.junctions.as_ref()?;
    let roads = town_roads(world);
    let mut rows = 0;
    for j in list {
        for a in &j.arms {
            if let Some(l) = a.light {
                rows = rows.max(l as usize + 1);
            }
        }
    }
    let mut out = vec![0u8; rows];
    for j in list {
        if j.roundabout.unwrap_or(false) {
            continue;
        }
        for a in &j.arms {
            if let Some(l) = a.light {
                if a.crosswalk
                    .unwrap_or_else(|| has_sidewalks(roads.get(a.road as usize)))
                    && a.walk_to - a.walk_from >= 1.0
                {
                    out[l as usize] = 1;
                }
            }
        }
    }
    Some(out)
}

/// The lamp a row's `state` shows to traffic: amber or green as they are; red otherwise.
pub fn lamp_of(state: f64, states: &LightStates) -> u8 {
    if state == states.green {
        GREEN
    } else if state == states.amber {
        AMBER
    } else {
        RED
    }
}

/// Whether a row's `state` shows walk to those on foot.
pub fn walk_of(state: f64, states: &LightStates) -> bool {
    state == states.walk
}

/// A pole's pedestrians' head (local to the pole as `model.trafficLight`): its housing, and the figures that glow.
pub struct PedestrianHead {
    pub housing: Geo,
    pub dont_walk: Geo,
    pub walk: Geo,
}

const PED_FRONT: f64 = 0.26;
/// The lenses' middles (m up): don't walk, walk (the TS object's order).
const PED_LENSES: [f64; 2] = [1.79, 1.55];
const PED_LENS: f64 = 0.1;
const PED_RED: &str = "#FF4A2E";
const PED_GREEN: &str = "#1FE58A";

/// The pedestrians' head's geometry (made once).
pub fn pedestrian_head() -> &'static PedestrianHead {
    static HEAD: OnceLock<PedestrianHead> = OnceLock::new();
    HEAD.get_or_init(|| {
        let mut housing = Geo::new();
        housing.color("#2B302E", 0.75);
        housing.r#box(0.03, 1.71, -0.03, 0.08, 1.75, 0.03, "", false);
        housing.r#box(0.03, 1.47, -0.03, 0.08, 1.51, 0.03, "", false);
        housing.r#box(0.08, 1.42, -0.13, PED_FRONT - 0.005, 1.92, 0.13, "", false);
        for y in PED_LENSES {
            housing.r#box(
                PED_FRONT - 0.005,
                y + PED_LENS + 0.005,
                -0.12,
                PED_FRONT + 0.09,
                y + PED_LENS + 0.02,
                0.12,
                "",
                false,
            );
        }
        housing.color("#171A19", 0.45);
        for y in PED_LENSES {
            housing.poly(&lens(y, 0.0), [1.0, 0.0, 0.0], None, None, None);
        }
        let mut dont_walk = Geo::new();
        dont_walk.color(PED_RED, 1.0);
        figure(&mut dont_walk, PED_LENSES[0], false);
        let mut walk = Geo::new();
        walk.color(PED_GREEN, 1.0);
        figure(&mut walk, PED_LENSES[1], true);
        PedestrianHead {
            housing,
            dont_walk,
            walk,
        }
    })
}

fn lens(y: f64, out: f64) -> [V3; 4] {
    let x = PED_FRONT + out;
    [
        [x, y - PED_LENS, -PED_LENS],
        [x, y - PED_LENS, PED_LENS],
        [x, y + PED_LENS, PED_LENS],
        [x, y + PED_LENS, -PED_LENS],
    ]
}

/// A little figure on the lens at height `y`: standing still, or striding.
fn figure(g: &mut Geo, y: f64, striding: bool) {
    let x = PED_FRONT + 0.004;
    let n: V3 = [1.0, 0.0, 0.0];
    let mut quad = |z0: f64, z1: f64, y0: f64, z2: f64, z3: f64, y1: f64| {
        g.poly(
            &[
                [x, y + y0, z0],
                [x, y + y0, z1],
                [x, y + y1, z3],
                [x, y + y1, z2],
            ],
            n,
            None,
            None,
            None,
        );
    };
    quad(-0.012, 0.012, 0.05, -0.012, 0.012, 0.074);
    if striding {
        quad(-0.016, 0.014, -0.005, -0.008, 0.02, 0.045);
        quad(-0.016, -0.002, -0.005, -0.05, -0.034, -0.075);
        quad(0.0, 0.014, -0.005, 0.034, 0.048, -0.075);
        quad(-0.012, -0.002, 0.04, -0.04, -0.03, 0.0);
        quad(0.008, 0.018, 0.04, 0.036, 0.046, 0.005);
    } else {
        quad(-0.018, 0.018, -0.005, -0.018, 0.018, 0.045);
        quad(-0.016, -0.004, -0.075, -0.016, -0.004, -0.005);
        quad(0.004, 0.016, -0.075, 0.004, 0.016, -0.005);
        quad(-0.03, -0.02, 0.0, -0.03, -0.02, 0.042);
        quad(0.02, 0.03, 0.0, 0.02, 0.03, 0.042);
    }
}
