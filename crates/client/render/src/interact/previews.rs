//! Build mode's previews and overlays (`pc/buildPreviews.ts`, `pc/wallHole.ts`; inventory tools.md 7): in lot rows
//! of the storey in view (`shift`: its first row, which the world draws over the ground's).
//!
//! - The wall tools' edges: where they can go, the walls, doors and windows as the house would build them
//!   (`edge_world`: the lot with just those walls, built by `HousePlanner` with `preview`; the caller adds its parts
//!   to the lot) with the stretch of wall they go into hidden by the wall hole (`wall_hole_for`); removals, and what
//!   cannot go, as tinted films (`edge_films`).
//! - The Paint and Floor tools: a film over each face or tile for the automatic look or without the house's
//!   surfaces (`paint_films`, `floor_films`); with a covering, `HousePlanner::cover_preview` / `floor_preview` on
//!   the house's surfaces (`laid_parts`).
//! - The Garage and Porch tools' films, the room-score overlay, the tile grid.
//!
//! Films are unlit, their sRGB colour decoded (`hexInto`), blended at a fixed alpha, in the haze, writing no depth.

use super::mesh::{Mesh, hex, rgba, shape};
use client_base::lens::{WALL_HALF, WALL_HEIGHT};
use client_base::protocol_build::{
    Axis, DiagonalAxis, DiagonalWall, DoorOrWindow, Opening, OpeningKind, WallEdge,
};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::{
    EdgeAxis, EdgePreview, EdgePreviewKind as K, GaragePreview, PaintPreviewFace, PorchPreview,
    RoomOverlayTile, ViewRect, WallMode,
};
use client_scene::house::{GARAGE_HEIGHT, HALF_WALL_HEIGHT};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

/// Fences and gates previewed as films: as tall as this (m).
pub const FENCE_PREVIEW_HEIGHT: f64 = 1.0;
/// Each edge film's colour and alpha (removals are always red); what cannot go is tinted `INVALID`.
const WALL: (&str, f64) = ("#9FC4FF", 0.45);
const DOOR: (&str, f64) = ("#B07A4A", 0.6);
const WINDOW: (&str, f64) = ("#7FE0F2", 0.55);
const OPEN: (&str, f64) = ("#E5484D", 0.5);
pub const INVALID: &str = "#E5484D";
/// The Garage tool's film where it fits, and its door's; a single garage's door (`house.ts`).
const GARAGE_VALID: &str = "#8CE69A";
const GARAGE_DOOR: &str = "#F2F0EA";
const GARAGE_DOOR_WIDTH: f64 = 2.4;
const GARAGE_DOOR_HEIGHT: f64 = 2.12;

/// A stretch of wall to hide: the segment `(x0, z0, x1, z1)`, everything within `width` of it, between heights `y0`
/// and `y1` (`Lot::set_hole`'s argument).
pub type WallHole = ([f32; 4], f32, f32, f32);

fn key(axis: EdgeAxis, x: f64, z: f64) -> (u8, i64, i64) {
    (axis as u8, x as i64, z as i64)
}

fn edge_axis(a: Axis) -> EdgeAxis {
    match a {
        Axis::H => EdgeAxis::H,
        Axis::V => EdgeAxis::V,
    }
}

fn diagonal_axis(a: DiagonalAxis) -> EdgeAxis {
    match a {
        DiagonalAxis::Dp => EdgeAxis::Dp,
        DiagonalAxis::Dn => EdgeAxis::Dn,
    }
}

/// The edge films: removals always (red), and the rest while they cannot go (or are not built: `built` false), in
/// their kinds' colours or `INVALID`'s; fences show as low walls, gates as low doors.
pub fn edge_films(out: &mut Mesh, edges: &[EdgePreview], valid: bool, built: bool, shift: f64) {
    for e in edges {
        if built && e.kind != K::Open {
            continue;
        }
        let (look, kind_h) = match e.kind {
            K::Wall | K::Fence => (
                WALL,
                if e.kind == K::Fence {
                    FENCE_PREVIEW_HEIGHT
                } else if e.form.is_some_and(|f| f != 0.0) {
                    HALF_WALL_HEIGHT
                } else {
                    WALL_HEIGHT
                },
            ),
            K::Door | K::Gate => (
                DOOR,
                if e.kind == K::Gate {
                    FENCE_PREVIEW_HEIGHT
                } else {
                    2.1
                },
            ),
            K::Window => (WINDOW, 1.2),
            K::Open => (OPEN, WALL_HEIGHT + 0.06),
        };
        let h = kind_h;
        let colour = if !valid && e.kind != K::Open {
            INVALID
        } else {
            look.0
        };
        let y0 = if e.kind == K::Window { 0.9 } else { 0.0 };
        let t = match e.kind {
            K::Open => 0.22,
            K::Window => 0.2,
            K::Fence | K::Gate => 0.08,
            _ => 0.16,
        };
        let mut m = [0.0; 16];
        let diagonal = matches!(e.axis, EdgeAxis::Dp | EdgeAxis::Dn);
        if diagonal {
            // A √2-long slab turned ±45° about its centre.
            let c = FRAC_1_SQRT_2;
            let sn = if e.axis == EdgeAxis::Dp { -c } else { c };
            m[0] = SQRT_2 * c;
            m[2] = -SQRT_2 * sn;
            m[8] = t * sn;
            m[10] = t * c;
        } else {
            m[0] = if e.axis == EdgeAxis::H { 1.0 } else { t };
            m[10] = if e.axis == EdgeAxis::H { t } else { 1.0 };
        }
        m[5] = h;
        m[12] = if diagonal || e.axis == EdgeAxis::H {
            e.x + 0.5
        } else {
            e.x
        };
        m[13] = y0 + h / 2.0;
        m[14] = shift_z(
            if diagonal {
                e.z + 0.5
            } else if e.axis == EdgeAxis::H {
                e.z
            } else {
                e.z + 0.5
            },
            shift,
        );
        m[15] = 1.0;
        out.boxed(&m, rgba(hex(colour), look.1), shape::PLAIN);
    }
}

fn shift_z(z: f64, shift: f64) -> f64 {
    z - shift
}

/// The stretch of wall `edges` cover on `storey` (whose rows start at lot row `shift`), in one line; None for none
/// or for a bent run (`wallHoleFor`).
pub fn wall_hole_for(edges: &[EdgePreview], storey: f64, shift: f64) -> Option<WallHole> {
    let ends: Vec<[f64; 4]> = edges
        .iter()
        .map(|e| {
            let t = if matches!(e.axis, EdgeAxis::H | EdgeAxis::V) {
                WALL_HALF
            } else {
                WALL_HALF * FRAC_1_SQRT_2
            };
            let z = e.z - shift;
            match e.axis {
                EdgeAxis::H => [e.x + t, z, e.x + 1.0 - t, z],
                EdgeAxis::V => [e.x, z + t, e.x, z + 1.0 - t],
                EdgeAxis::Dp => [e.x + t, z + t, e.x + 1.0 - t, z + 1.0 - t],
                EdgeAxis::Dn => [e.x + t, z + 1.0 - t, e.x + 1.0 - t, z + t],
            }
        })
        .collect();
    let [x0, z0, x1, z1] = *ends.first()?;
    let (ux, uz) = (x1 - x0, z1 - z0);
    let along = |x: f64, z: f64| (x - x0) * ux + (z - z0) * uz;
    let off = |x: f64, z: f64| ((x - x0) * uz - (z - z0) * ux).abs();
    if ends
        .iter()
        .any(|&[a, b, c, d]| off(a, b) > 1e-6 || off(c, d) > 1e-6)
    {
        return None;
    }
    let points: Vec<[f64; 2]> = ends
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b], [c, d]])
        .collect();
    // (The first of equals, as `reduce` keeps it.)
    let lo = points.iter().fold(points[0], |m, p| {
        if along(p[0], p[1]) < along(m[0], m[1]) {
            *p
        } else {
            m
        }
    });
    let hi = points.iter().fold(points[0], |m, p| {
        if along(p[0], p[1]) > along(m[0], m[1]) {
            *p
        } else {
            m
        }
    });
    let y0 = storey * WALL_HEIGHT;
    Some((
        [lo[0], lo[1], hi[0], hi[1]].map(|v| v as f32),
        (WALL_HALF + 0.08) as f32,
        if storey != 0.0 { y0 + 0.005 } else { -1.0 } as f32,
        (y0 + WALL_HEIGHT + 0.005) as f32,
    ))
}

/// The lot with just the walls, doors and windows of `edges` (the rooms as they are, the walls they go into keeping
/// their looks), for `HousePlanner::build` with `preview` and `standing` the world's own; with walls cut down, a door
/// or window put into a wall raises the whole straight run either side. The edges already standing are the hole's
/// (`wall_hole_for`). None when there is nothing to build (fences are the street's builder's: S-06).
pub fn edge_world(
    world: &WorldStructure,
    edges: &[EdgePreview],
    walls_mode: WallMode,
) -> Option<(WorldStructure, Vec<EdgePreview>)> {
    let diag = world.diagonals.as_deref().unwrap_or(&[]);
    let walled: HashMap<_, &WallEdge> = world
        .walls
        .iter()
        .map(|w| (key(edge_axis(w.axis), w.x, w.z), w))
        .collect();
    let opened: HashMap<_, &Opening> = world
        .openings
        .iter()
        .map(|o| (key(edge_axis(o.edge.axis), o.edge.x, o.edge.z), o))
        .collect();
    let slanted: HashMap<_, &DiagonalWall> = diag
        .iter()
        .map(|d| (key(diagonal_axis(d.axis), d.x, d.z), d))
        .collect();
    let mut previewed: HashSet<_> = edges.iter().map(|e| key(e.axis, e.x, e.z)).collect();
    let mut run = Vec::new();
    if walls_mode != WallMode::Up {
        for e in edges
            .iter()
            .filter(|e| matches!(e.kind, K::Door | K::Window))
        {
            let at = key(e.axis, e.x, e.z);
            if !walled.contains_key(&at) && !slanted.contains_key(&at) {
                continue;
            }
            let (dx, dz) = match e.axis {
                EdgeAxis::H => (1.0, 0.0),
                EdgeAxis::V => (0.0, 1.0),
                EdgeAxis::Dp => (1.0, 1.0),
                EdgeAxis::Dn => (1.0, -1.0),
            };
            for step in [-1.0, 1.0] {
                let mut k = step;
                loop {
                    let (x, z) = (e.x + dx * k, e.z + dz * k);
                    k += step;
                    let along = key(e.axis, x, z);
                    if previewed.contains(&along) {
                        continue;
                    }
                    let (kind, style) = if let Some(d) = slanted.get(&along) {
                        (
                            match d.kind {
                                OpeningKind::Wall => K::Wall,
                                OpeningKind::Door => K::Door,
                                OpeningKind::Window => K::Window,
                            },
                            d.style,
                        )
                    } else if let Some(o) = opened.get(&along) {
                        (
                            if o.kind == DoorOrWindow::Door {
                                K::Door
                            } else {
                                K::Window
                            },
                            o.style,
                        )
                    } else if walled.contains_key(&along) {
                        (K::Wall, None)
                    } else {
                        break;
                    };
                    previewed.insert(along);
                    run.push(EdgePreview {
                        axis: e.axis,
                        x,
                        z,
                        kind,
                        form: None,
                        style,
                        cover: None,
                        sill: None,
                        head: None,
                    });
                }
            }
        }
    }
    let (mut walls, mut openings, mut diagonals, mut standing) = (vec![], vec![], vec![], vec![]);
    for e in edges.iter().chain(&run) {
        if !matches!(e.kind, K::Wall | K::Door | K::Window) {
            continue;
        }
        let faces = e.cover.map(|c| [c, c]);
        let at = key(e.axis, e.x, e.z);
        match e.axis {
            EdgeAxis::Dp | EdgeAxis::Dn => {
                let had = slanted.get(&at);
                let r = f64::from(
                    world
                        .rooms
                        .get((e.z * world.width + e.x) as usize)
                        .copied()
                        .unwrap_or(0),
                );
                if had.is_some() {
                    standing.push(e.clone());
                }
                diagonals.push(DiagonalWall {
                    axis: if e.axis == EdgeAxis::Dp {
                        DiagonalAxis::Dp
                    } else {
                        DiagonalAxis::Dn
                    },
                    x: e.x,
                    z: e.z,
                    kind: match e.kind {
                        K::Door => OpeningKind::Door,
                        K::Window => OpeningKind::Window,
                        _ => OpeningKind::Wall,
                    },
                    rooms: had.map_or([r, r], |h| h.rooms),
                    faces: faces.or(had.and_then(|h| h.faces)),
                    form: had.map_or(e.form, |h| h.form),
                    style: e.style,
                });
            }
            EdgeAxis::H | EdgeAxis::V => {
                let had = walled.get(&at);
                if had.is_some() {
                    standing.push(e.clone());
                }
                let axis = if e.axis == EdgeAxis::H {
                    Axis::H
                } else {
                    Axis::V
                };
                walls.push(WallEdge {
                    axis,
                    x: e.x,
                    z: e.z,
                    faces: faces.or(had.and_then(|h| h.faces)),
                    form: if e.kind == K::Wall {
                        had.map_or(e.form, |h| h.form)
                    } else {
                        None
                    },
                });
                if e.kind != K::Wall {
                    openings.push(Opening {
                        edge: WallEdge {
                            axis,
                            x: e.x,
                            z: e.z,
                            faces: None,
                            form: None,
                        },
                        kind: if e.kind == K::Door {
                            DoorOrWindow::Door
                        } else {
                            DoorOrWindow::Window
                        },
                        style: e.style,
                        sill: e.sill,
                        head: e.head,
                    });
                }
            }
        }
    }
    if walls.is_empty() && diagonals.is_empty() {
        return None;
    }
    let mut next = world.clone();
    next.walls = walls;
    next.openings = openings;
    next.diagonals = Some(diagonals);
    Some((next, standing))
}

/// The Paint tool's stand-in: a film of `colour` over each face (a thin film just off each face, as tall as the wall).
pub fn paint_films(out: &mut Mesh, faces: &[PaintPreviewFace], colour: &str, shift: f64) {
    let (off, t) = (0.078, 0.012);
    for f in faces {
        let h = if f.half {
            HALF_WALL_HEIGHT
        } else {
            WALL_HEIGHT
        };
        let s = if f.side != 0 { 1.0 } else { -1.0 };
        let mut m = [0.0; 16];
        if matches!(f.axis, EdgeAxis::H | EdgeAxis::V) {
            let hz = f.axis == EdgeAxis::H;
            m[0] = if hz { 1.0 } else { t };
            m[10] = if hz { t } else { 1.0 };
            m[12] = if hz { f.x + 0.5 } else { f.x + s * off };
            m[14] = if hz { f.z + s * off } else { f.z + 0.5 };
        } else {
            let c = FRAC_1_SQRT_2;
            let sn = if f.axis == EdgeAxis::Dp { -c } else { c };
            m[0] = SQRT_2 * c;
            m[2] = -SQRT_2 * sn;
            m[8] = t * sn;
            m[10] = t * c;
            m[12] = f.x + 0.5 + s * off * sn;
            m[14] = f.z + 0.5 + s * off * c;
        }
        m[14] -= shift;
        (m[5], m[13], m[15]) = (h, h / 2.0, 1.0);
        out.boxed(&m, rgba(hex(colour), 0.6), shape::PLAIN);
    }
}

/// The Floor tool's stand-in: a film of `colour` over each tile, just above the floor, a hair inside each tile.
pub fn floor_films(out: &mut Mesh, tiles: &[[f64; 2]], colour: &str, shift: f64) {
    for &[x, z] in tiles {
        let (cx, cz) = (x + 0.5, z + 0.5 - shift);
        out.ground(
            [cx - 0.48, cz - 0.48, cx + 0.48, cz + 0.48],
            0.03,
            [1.0, 1.0],
            rgba(hex(colour), 0.6),
            shape::PLAIN,
        );
    }
}

/// The Garage tool: a film box over its walls' outer faces as tall as its walls, and its door a slab standing out of
/// the wall it is in (none on one to be taken down).
pub fn garage_films(out: &mut Mesh, g: &GaragePreview) {
    let colour = if g.valid { GARAGE_VALID } else { INVALID };
    let t = 0.07;
    let (x0, z0, x1, z1) = (g.x0 - t, g.z0 - t, g.x1 + t, g.z1 + t);
    let h = GARAGE_HEIGHT;
    out.slab(
        [(x0 + x1) / 2.0, h / 2.0, (z0 + z1) / 2.0],
        [x1 - x0, h, z1 - z0],
        rgba(hex(colour), 0.34),
        shape::PLAIN,
    );
    if g.sell == Some(true) {
        return;
    }
    let (nx, nz) =
        [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][g.rot.rem_euclid(4.0) as usize];
    let pick = |n: f64, lo: f64, hi: f64| {
        if n > 0.0 {
            hi
        } else if n < 0.0 {
            lo
        } else {
            (lo + hi) / 2.0
        }
    };
    let (cx, cz) = (pick(nx, x0, x1), pick(nz, z0, z1));
    let dh = GARAGE_DOOR_HEIGHT;
    let (dw, dd) = if nz != 0.0 {
        (GARAGE_DOOR_WIDTH, 0.08)
    } else {
        (0.08, GARAGE_DOOR_WIDTH)
    };
    let door = if g.valid { GARAGE_DOOR } else { INVALID };
    out.slab(
        [cx + nx * 0.04, dh / 2.0, cz + nz * 0.04],
        [dw, dh, dd],
        rgba(hex(door), 0.7),
        shape::PLAIN,
    );
}

/// The Porch tool: a film over each box, green or red.
pub fn porch_films(out: &mut Mesh, p: &PorchPreview) {
    let colour = rgba(hex(if p.valid { GARAGE_VALID } else { INVALID }), 0.34);
    for &[x0, y0, z0, x1, y1, z1] in &p.boxes {
        out.slab(
            [(x0 + x1) / 2.0, (y0 + y1) / 2.0, (z0 + z1) / 2.0],
            [x1 - x0, y1 - y0, z1 - z0],
            colour,
            shape::PLAIN,
        );
    }
}

/// The room-score overlay: a film over each tile in its room's colour (sRGB 0..1), at 0.45, just under the floor
/// tool's film.
pub fn room_overlay(out: &mut Mesh, tiles: &[RoomOverlayTile], shift: f64) {
    for t in tiles {
        let z = t.z - shift;
        out.ground(
            [t.x, z, t.x + 1.0, z + 1.0],
            0.025,
            [1.0, 1.0],
            rgba(t.rgb, 0.45),
            shape::PLAIN,
        );
    }
}

/// The tile grid over `rect` (lot rows), one repeat a tile, at 0.22 in a pale blue-white.
pub fn grid(out: &mut Mesh, rect: &ViewRect, shift: f64) {
    let z = rect.z - shift;
    out.ground(
        [rect.x, z, rect.x + rect.w, z + rect.d],
        0.03,
        [rect.w, rect.d],
        rgba([0.9, 0.95, 1.0], 0.22),
        shape::GRID,
    );
}

/// The hover tile: a 0.92 m square at 0.025 m over the tile in the accent colour at 0.35.
pub fn hover_tile(out: &mut Mesh, tile: [f64; 2], shift: f64) {
    let (cx, cz) = (tile[0] + 0.5, tile[1] + 0.5 - shift);
    out.ground(
        [cx - 0.46, cz - 0.46, cx + 0.46, cz + 0.46],
        0.025,
        [1.0, 1.0],
        rgba(hex("#5B7CFA"), 0.35),
        shape::PLAIN,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(axis: EdgeAxis, x: f64, z: f64, kind: K) -> EdgePreview {
        EdgePreview {
            axis,
            x,
            z,
            kind,
            form: None,
            style: None,
            cover: None,
            sill: None,
            head: None,
        }
    }

    /// `wallHoleFor` in bun (goldens from `golden_previews.ts` beside this file).
    #[test]
    fn the_wall_hole_is_the_ts_ones() {
        let run = [
            edge(EdgeAxis::H, 3.0, 24.0, K::Door),
            edge(EdgeAxis::H, 4.0, 24.0, K::Wall),
            edge(EdgeAxis::H, 2.0, 24.0, K::Window),
        ];
        let (seg, w, y0, y1) = wall_hole_for(&run, 1.0, 20.0).unwrap();
        assert_eq!(seg, [2.07, 4.0, 4.93, 4.0]);
        assert_eq!((w, y0, y1), (0.15, 2.805, 5.605));
        let (seg, _, y0, _) =
            wall_hole_for(&[edge(EdgeAxis::Dn, 1.0, 1.0, K::Window)], 0.0, 0.0).unwrap();
        let t = (WALL_HALF * FRAC_1_SQRT_2) as f32;
        assert_eq!(seg, [1.0 + t, 2.0 - t, 2.0 - t, 1.0 + t]);
        assert_eq!(y0, -1.0);
        assert_eq!(
            wall_hole_for(
                &[
                    edge(EdgeAxis::H, 1.0, 1.0, K::Wall),
                    edge(EdgeAxis::V, 1.0, 1.0, K::Wall)
                ],
                0.0,
                0.0
            ),
            None
        );
        assert_eq!(wall_hole_for(&[], 0.0, 0.0), None);
    }

    #[test]
    fn films_are_boxes_of_their_kinds() {
        let mut m = Mesh::default();
        edge_films(
            &mut m,
            &[
                edge(EdgeAxis::V, 2.0, 3.0, K::Window),
                edge(EdgeAxis::H, 2.0, 3.0, K::Open),
            ],
            true,
            true,
            0.0,
        );
        // (Built: only the removal is a film.)
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.vertices[0].colour, rgba(hex(OPEN.0), OPEN.1));
        let ys = m.vertices.iter().map(|v| v.position[1]);
        assert_eq!(ys.clone().fold(f32::MAX, f32::min), 0.0);
        assert!((ys.fold(f32::MIN, f32::max) - (WALL_HEIGHT + 0.06) as f32).abs() < 1e-6);
        m.clear();
        edge_films(
            &mut m,
            &[edge(EdgeAxis::V, 2.0, 3.0, K::Window)],
            false,
            false,
            0.0,
        );
        assert_eq!(m.vertices[0].colour, rgba(hex(INVALID), WINDOW.1));
        let lo = m.vertices.iter().fold([f32::MAX; 3], |a, v| {
            std::array::from_fn(|k| a[k].min(v.position[k]))
        });
        assert_eq!(lo, [1.9, 0.9, 3.0]);
    }
}
