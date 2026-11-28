//! Rooms without windows, kept out of daylight on the storey in view as a basement is: a port of
//! web/src/render/shared/windowless.ts. Which rooms have no window (as sim-core `lights::windowless`), and their
//! tiles in the view.

use std::collections::{HashMap, HashSet};

use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::{Axis, DiagonalAxis, DoorOrWindow, OpeningKind};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::ViewRect;

/// The bits of a tile in the windowless rooms' mask (the materials' `WINDOWLESS_BITS`).
const TILE: u8 = 1;
const HALF0: u8 = 2;
const HALF1: u8 = 4;
const DN: u8 = 8;

/// Tiles kept out of daylight: `w` by `d` of them from (x0, z0), heights y0 to y1, a byte per tile.
#[derive(Clone, Debug, PartialEq)]
pub struct DarkTiles {
    pub x0: f64,
    pub z0: f64,
    pub w: usize,
    pub d: usize,
    pub y0: f64,
    pub y1: f64,
    pub tiles: Vec<u8>,
}

/// The rooms without windows of a town, and the lot version they were found from (`windowless_rooms`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Windowless {
    pub rooms: HashSet<u16>,
    /// shortcut: the TS keeps the result while its three arrays are the same objects; here, while the lot version is
    /// (it changes with walls, openings and rooms). Upgrade if a caller edits a structure in place.
    pub of: Option<f64>,
}

/// The rooms of `world` without windows: a window lets daylight into the rooms on both its sides (sim-core
/// `rooms.rs`). Kept from `was` while the walls are the same (`lot_version`).
pub fn windowless_rooms(world: &WorldStructure, was: &Windowless) -> Windowless {
    if was.of == Some(world.lot_version) {
        return was.clone();
    }
    let w = world.width as i64;
    let room = |x: i64, z: i64| -> u16 {
        if x >= 0 && z >= 0 && x < w && (z as f64) < world.depth {
            world.rooms.get((z * w + x) as usize).copied().unwrap_or(0)
        } else {
            0
        }
    };
    let mut lit: HashSet<u16> = HashSet::new();
    for o in &world.openings {
        if o.kind != DoorOrWindow::Window {
            continue;
        }
        let (x, z) = (o.edge.x as i64, o.edge.z as i64);
        lit.insert(room(x, z));
        lit.insert(if o.edge.axis == Axis::H {
            room(x, z - 1)
        } else {
            room(x - 1, z)
        });
    }
    let diagonals = world.diagonals.as_deref().unwrap_or(&[]);
    for d in diagonals {
        if d.kind == OpeningKind::Window {
            for r in d.rooms {
                lit.insert(r as u16);
            }
        }
    }
    let mut rooms = HashSet::new();
    for &r in &world.rooms {
        if r != 0 && !lit.contains(&r) {
            rooms.insert(r);
        }
    }
    for d in diagonals {
        for r in d.rooms {
            let r = r as u16;
            if r != 0 && !lit.contains(&r) {
                rooms.insert(r);
            }
        }
    }
    Windowless {
        rooms,
        of: Some(world.lot_version),
    }
}

/// The windowless rooms (`dark`) of storey `storey` (its first lot row `row`) in `view`: the rooms (`dimmed`), and
/// every one of their tiles in view (`dimming`, None when none), in the box round them.
pub fn dark_tiles(
    world: &WorldStructure,
    view: Option<&ViewRect>,
    storey: f64,
    row: f64,
    dark: &HashSet<u16>,
) -> (HashSet<u16>, Option<DarkTiles>) {
    let w = world.width as i64;
    let mut dimmed = HashSet::new();
    let mut dimming = None;
    let Some(view) = view else {
        return (dimmed, dimming);
    };
    if storey < 0.0 || dark.is_empty() {
        return (dimmed, dimming);
    }
    let (vw, vd) = (view.w as usize, view.d as usize);
    let mut tiles = vec![0u8; vw * vd];
    let mut bx = [vw, vd, 0, 0];
    let diagonals: HashMap<i64, _> = world
        .diagonals
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|d| ((d.z as i64) * w + d.x as i64, d))
        .collect();
    let mut mark = |x: usize, z: usize, bits: u8, tiles: &mut Vec<u8>| {
        tiles[z * vw + x] = bits;
        bx = [
            bx[0].min(x),
            bx[1].min(z),
            bx[2].max(x + 1),
            bx[3].max(z + 1),
        ];
    };
    for z in 0..vd {
        for x in 0..vw {
            let i = (z as i64 + view.z as i64 + row as i64) * w + x as i64 + view.x as i64;
            let at = world.rooms.get(i as usize).copied().unwrap_or(0);
            match diagonals.get(&i) {
                None => {
                    if !dark.contains(&at) {
                        continue;
                    }
                    mark(x, z, TILE, &mut tiles);
                    dimmed.insert(at);
                }
                Some(d) => {
                    let mut bits = 0;
                    for (h, r) in d.rooms.iter().enumerate() {
                        let r = *r as u16;
                        if !dark.contains(&r) {
                            continue;
                        }
                        bits |= if h == 0 { HALF0 } else { HALF1 };
                        dimmed.insert(r);
                    }
                    if bits != 0 {
                        mark(
                            x,
                            z,
                            bits | if d.axis == DiagonalAxis::Dn { DN } else { 0 },
                            &mut tiles,
                        );
                    }
                }
            }
        }
    }
    if !dimmed.is_empty() {
        let (x0, z0, cw, cd) = (bx[0], bx[1], bx[2] - bx[0], bx[3] - bx[1]);
        let mut crop = vec![0u8; cw * cd];
        for z in 0..cd {
            crop[z * cw..(z + 1) * cw]
                .copy_from_slice(&tiles[(z0 + z) * vw + x0..(z0 + z) * vw + x0 + cw]);
        }
        dimming = Some(DarkTiles {
            x0: view.x + x0 as f64,
            z0: view.z + z0 as f64,
            w: cw,
            d: cd,
            y0: storey * WALL_HEIGHT - 0.5,
            y1: (storey + 1.0) * WALL_HEIGHT - 0.02,
            tiles: crop,
        });
    }
    (dimmed, dimming)
}
