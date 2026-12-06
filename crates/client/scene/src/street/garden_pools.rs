//! Where light lands on the lawn at night (`render/shared/gardenPools.ts`): a garden lamp's round its foot (`garden_pool`),
//! a lit room's through its windows, a soft patch outside each (`window_pools`), less through curtains drawn over them
//! (`curtains_let_through`). The renderer draws the pools.

use crate::house::RoomLight;
use crate::tune::tuned;
use client_base::pmath;
use client_base::protocol_build::{Axis, DoorOrWindow, ObjectPlacement, Opening};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Which half of a pool shows (a window's: the house stands on the other half).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    XPlus,
    XMinus,
    ZPlus,
    ZMinus,
}

/// A pool of light on the ground (see the TS's `GardenPool`).
#[derive(Clone, Debug, PartialEq)]
pub struct GardenPool {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub radius: f64,
    pub depth: Option<f64>,
    pub half: Option<Half>,
    pub strength: f64,
    pub lamp: Option<f64>,
    pub room: Option<f64>,
    /// A window's: per edge of it, the curtains hung over that edge (object id), or -1.
    pub covers: Option<Vec<f64>>,
}

const POOL_GAIN: f64 = 1.2;
const POOL_MAX: f64 = 0.4;
const POOL_RADIUS_MIN: f64 = 1.5;

/// Where a garden lamp's light lands on the lawn. `row`: the ground storey's first lot row.
pub fn garden_pool(l: &RoomLight, row: f64) -> GardenPool {
    let h = f64::max(l.y, 0.5);
    let out = l
        .dir
        .is_some_and(|d| d[1] < 0.0 && pmath::hypot(d[0], d[2]) > 0.1);
    let radius = f64::min(
        f64::max((if out { 1.2 } else { 2.0 }) * h, POOL_RADIUS_MIN),
        l.range.unwrap_or(4.5),
    );
    let along = if out {
        let d = l.dir.unwrap();
        (radius * 0.9) / pmath::hypot(d[0], d[2])
    } else {
        0.0
    };
    let strength = f64::min((l.power.unwrap_or(1.0) * POOL_GAIN) / (h * h), POOL_MAX);
    let d = l.dir.unwrap_or([0.0; 3]);
    GardenPool {
        x: l.x + d[0] * along,
        y: 0.0,
        z: l.z - row + d[2] * along,
        radius,
        depth: None,
        half: None,
        strength,
        lamp: l.lamp,
        room: None,
        covers: None,
    }
}

/// A lit room's window pool's measures (`tuned('windowPool', ...)`).
pub struct WindowPool {
    pub near: f64,
    pub far: f64,
    pub spread: f64,
    pub strength: f64,
}

pub static WINDOW_POOL: LazyLock<WindowPool> = LazyLock::new(|| {
    let v = tuned(
        "windowPool",
        &json!({ "near": 0.1, "far": 3.4, "spread": 0.7, "strength": 0.32 }),
    )
    .into_owned();
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    WindowPool {
        near: n("near"),
        far: n("far"),
        spread: n("spread"),
        strength: n("strength"),
    }
});

/// What `window_pools` reads of the world.
pub struct PoolWorld<'a> {
    pub openings: &'a [Opening],
    pub rooms: &'a [u16],
    pub width: f64,
    pub depth: f64,
}

/// The pools of light the viewed house's lit rooms throw on the garden through their ground-floor windows.
pub fn window_pools(
    world: &PoolWorld,
    ground: &dyn Fn(f64) -> bool,
    row: f64,
    in_view: &dyn Fn(f64, f64) -> bool,
    curtain_at: Option<&dyn Fn(&str) -> Option<f64>>,
) -> Vec<GardenPool> {
    let w = world.width;
    let room_at = |x: f64, z: f64| {
        if x >= 0.0 && z >= 0.0 && x < w && z < world.depth && ground(z) {
            world.rooms.get((z * w + x) as usize).copied().unwrap_or(0) as f64
        } else {
            0.0
        }
    };
    struct Run {
        axis: Axis,
        line: f64,
        out: f64,
        room: f64,
        at: Vec<f64>,
        covers: HashMap<i64, f64>,
    }
    let mut keys: Vec<(u8, i64, i64, i64)> = Vec::new();
    let mut runs: HashMap<(u8, i64, i64, i64), Run> = HashMap::new();
    for o in world.openings {
        let e = &o.edge;
        if o.kind != DoorOrWindow::Window || !ground(e.z) || !in_view(e.x, e.z) {
            continue;
        }
        let a = if e.axis == Axis::H {
            room_at(e.x, e.z - 1.0)
        } else {
            room_at(e.x - 1.0, e.z)
        };
        let b = room_at(e.x, e.z);
        if (a == 0.0) == (b == 0.0) {
            continue;
        }
        let out = if a == 0.0 { -1.0 } else { 1.0 };
        let room = if a == 0.0 { b } else { a };
        let line = if e.axis == Axis::H { e.z } else { e.x };
        let key = (
            if e.axis == Axis::H { 0 } else { 1 },
            line as i64,
            out as i64,
            room as i64,
        );
        let run = runs.entry(key).or_insert_with(|| {
            keys.push(key);
            Run {
                axis: e.axis,
                line,
                out,
                room,
                at: Vec::new(),
                covers: HashMap::new(),
            }
        });
        let along = if e.axis == Axis::H { e.x } else { e.z };
        run.at.push(along);
        let axis = if e.axis == Axis::H { "h" } else { "v" };
        if let Some(c) = curtain_at.and_then(|f| f(&format!("{axis}:{}:{}", e.x, e.z))) {
            run.covers.insert(along as i64, c);
        }
    }
    let WindowPool {
        near,
        far,
        spread,
        strength,
    } = *WINDOW_POOL;
    let mut pools = Vec::new();
    for k in keys {
        let run = runs.get_mut(&k).unwrap();
        run.at
            .sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
        let mut i = 0;
        while i < run.at.len() {
            let mut j = i;
            while j + 1 < run.at.len() && run.at[j + 1] == run.at[j] + 1.0 {
                j += 1;
            }
            let along = (run.at[i] + run.at[j] + 1.0) / 2.0;
            let wide = (run.at[j] + 1.0 - run.at[i]) / 2.0 + spread;
            let foot = run.line + run.out * near;
            let plus = run.out > 0.0;
            let covers = (!run.covers.is_empty()).then(|| {
                run.at[i..=j]
                    .iter()
                    .map(|a| run.covers.get(&(*a as i64)).copied().unwrap_or(-1.0))
                    .collect()
            });
            let pool = if run.axis == Axis::H {
                GardenPool {
                    x: along,
                    y: 0.0,
                    z: foot - row,
                    radius: wide,
                    depth: Some(far),
                    half: Some(if plus { Half::ZPlus } else { Half::ZMinus }),
                    strength,
                    lamp: None,
                    room: Some(run.room),
                    covers,
                }
            } else {
                GardenPool {
                    x: foot,
                    y: 0.0,
                    z: along - row,
                    radius: far,
                    depth: Some(wide),
                    half: Some(if plus { Half::XPlus } else { Half::XMinus }),
                    strength,
                    lamp: None,
                    room: Some(run.room),
                    covers,
                }
            };
            pools.push(pool);
            i = j + 1;
        }
    }
    pools
}

/// The share of a lit room's light that still comes through curtains drawn over its window.
pub const CURTAIN_LEAK: f64 = 0.15;

/// The edges of wall a thing hung on a wall has its back on (`'h:x:z'`, `'v:x:z'`).
pub fn back_edges(o: &ObjectPlacement) -> Vec<String> {
    back_edges_of(o.x, o.z, o.w, o.d, o.rot)
}

pub fn back_edges_of(x: f64, z: f64, w: f64, d: f64, rot: f64) -> Vec<String> {
    let r = rot % 4.0;
    let mut edges = Vec::new();
    if r == 0.0 || r == 2.0 {
        let mut i = x;
        while i < x + w {
            edges.push(format!("h:{i}:{}", if r == 0.0 { z } else { z + d }));
            i += 1.0;
        }
    } else {
        let mut j = z;
        while j < z + d {
            edges.push(format!("v:{}:{j}", if r == 1.0 { x } else { x + w }));
            j += 1.0;
        }
    }
    edges
}

/// How much of a window pool's light comes through (0..1): all of it but on the edges with curtains drawn shut over them.
pub fn curtains_let_through(pool: &GardenPool, shut: &HashSet<i64>) -> f64 {
    let Some(covers) = &pool.covers else {
        return 1.0;
    };
    if shut.is_empty() {
        return 1.0;
    }
    let drawn = covers
        .iter()
        .filter(|&&id| id >= 0.0 && shut.contains(&(id as i64)))
        .count() as f64;
    1.0 - (drawn / covers.len() as f64) * (1.0 - CURTAIN_LEAK)
}
