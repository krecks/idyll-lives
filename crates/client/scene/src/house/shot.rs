//! Build mode's pictures of the house's own pieces (a door style, a window style, a roof shape, a fence or gate style):
//! each built by the house's planner (the fences' by theirs) on a made-up lot holding just that piece, so the dock's
//! tile shows the piece as it gets built.

use super::{HouseLooks, HousePlan, HousePlanner, StoreyBuild};
use crate::geometry::Geo;
use crate::street::fences::plan_fences;
use client_base::content_types_b::FenceStyleDef;
use client_base::protocol_build::{Axis, FenceEdge, FenceKind};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::ViewRect;
use serde_json::json;

/// A piece to picture (style indices as in the looks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Door(usize),
    Window(usize),
    /// A roof style in a roof colour.
    Roof(usize, usize),
    Fence(usize),
    Gate(usize),
}

/// The picture's model key (`piece_of` reads it back).
pub fn piece_key(p: Piece) -> String {
    match p {
        Piece::Door(i) => format!("piece:door:{i}"),
        Piece::Window(i) => format!("piece:window:{i}"),
        Piece::Roof(i, c) => format!("piece:roof:{i}:{c}"),
        Piece::Fence(i) => format!("piece:fence:{i}"),
        Piece::Gate(i) => format!("piece:gate:{i}"),
    }
}

/// The piece of a `piece_key`; None: another picture's model.
pub fn piece_of(model: &str) -> Option<Piece> {
    let mut words = model.strip_prefix("piece:")?.split(':');
    let kind = words.next()?;
    let mut n = || words.next()?.parse::<usize>().ok();
    Some(match kind {
        "door" => Piece::Door(n()?),
        "window" => Piece::Window(n()?),
        "roof" => Piece::Roof(n()?, n()?),
        "fence" => Piece::Fence(n()?),
        "gate" => Piece::Gate(n()?),
        _ => return None,
    })
}

/// The lot's size (tiles): room for a small room and its eaves.
const SIDE: f64 = 5.0;
/// The middle of a door's, window's or fence's stretch (x, z): three tiles along x.
pub const WALL_MIDDLE: [f64; 2] = [2.5, 2.0];

/// A fence or gate style's stretch as the fences' planner builds it: three tiles of fence (the middle one a gate's,
/// its leaf shut), vertex-coloured. None: another piece, or nothing built.
pub fn fence_piece(p: Piece, styles: &[FenceStyleDef]) -> Option<Geo> {
    let (style, gate) = match p {
        Piece::Fence(i) => (i, false),
        Piece::Gate(i) => (i, true),
        _ => return None,
    };
    let edges: Vec<FenceEdge> = (1..4)
        .map(|x| FenceEdge {
            axis: Axis::H,
            x: f64::from(x),
            z: WALL_MIDDLE[1],
            kind: if gate && x == 2 {
                FenceKind::Gate
            } else {
                FenceKind::Fence
            },
            style: Some(style as f64),
        })
        .collect();
    plan_fences(&edges, styles, false, None, None).map(|f| f.geo)
}

/// The piece as the planner builds it: a door or window in a short stretch of wall (three tiles, open on both sides:
/// no room, so no roof), a roof style over a small room. None: nothing built, or a fence's (`fence_piece`).
pub fn piece_plan(p: Piece, looks: &HouseLooks) -> Option<HousePlan> {
    let mut walls = Vec::new();
    let mut openings = Vec::new();
    let mut rooms = vec![0u16; (SIDE * SIDE) as usize];
    let mut plot = json!({ "id": 0, "name": "Home", "x": 0, "z": 0, "w": SIDE, "d": SIDE, "public": false,
        "entry": null, "house": [1, 1, SIDE - 1.0, SIDE - 1.0] });
    let edge = |axis: &str, x: f64, z: f64| json!({ "axis": axis, "x": x, "z": z });
    match p {
        Piece::Door(i) | Piece::Window(i) => {
            for x in 1..4 {
                walls.push(edge("h", f64::from(x), 2.0));
            }
            let kind = if matches!(p, Piece::Door(_)) {
                "door"
            } else {
                "window"
            };
            openings.push(json!({ "axis": "h", "x": 2, "z": 2, "kind": kind, "style": i }));
        }
        Piece::Roof(style, colour) => {
            // A room of 3 × 2 tiles at (1, 1).
            for x in 1..4 {
                walls.push(edge("h", f64::from(x), 1.0));
                walls.push(edge("h", f64::from(x), 3.0));
                for z in 1..3 {
                    rooms[(f64::from(z) * SIDE + f64::from(x)) as usize] = 1;
                }
            }
            for z in 1..3 {
                walls.push(edge("v", 1.0, f64::from(z)));
                walls.push(edge("v", 4.0, f64::from(z)));
            }
            plot["roof"] = json!([style, colour]);
        }
        Piece::Fence(_) | Piece::Gate(_) => return None,
    }
    let none = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let world: WorldStructure = serde_json::from_value(json!({
        "version": 0, "lotVersion": 0, "mode": "living", "width": SIDE, "depth": SIDE, "objects": [], "sims": [],
        "households": [], "plots": [plot], "exits": [], "rooms": rooms, "walls": walls, "openings": openings,
        "diagonals": [], "meta": null,
        "meshes": { "walls": none, "wallsLow": none, "floors": none },
    }))
    .ok()?;
    let mut planner = HousePlanner::new();
    planner.set_looks(looks.clone());
    let view = ViewRect {
        x: 0.0,
        z: 0.0,
        w: SIDE,
        d: SIDE,
    };
    planner.build(&world, Some(&view), &StoreyBuild::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::content_index::Content;

    fn looks() -> HouseLooks {
        let content = Content::new(client_base::testing::merged_content()).expect("the content");
        super::super::HouseLooks {
            coverings: content.wall_coverings.clone(),
            floors: content.floor_coverings.clone(),
            doors: content.door_styles.clone(),
            windows: Vec::new(),
            roofs: Some(content.roof_styles.clone()),
            roof_colors: Some(content.roof_colors.clone()),
        }
    }

    #[test]
    fn a_key_reads_back_as_its_piece() {
        for p in [
            Piece::Door(3),
            Piece::Window(0),
            Piece::Roof(2, 5),
            Piece::Fence(1),
            Piece::Gate(4),
        ] {
            assert_eq!(piece_of(&piece_key(p)), Some(p));
        }
        assert_eq!(piece_of("patch:material.roof|#5C626A"), None);
        assert_eq!(piece_of("piece:door:x"), None);
    }

    #[test]
    fn each_piece_is_built() {
        let looks = looks();
        let door = piece_plan(Piece::Door(1), &looks).expect("a door's wall");
        assert_eq!(door.doors.len(), 1, "its leaf");
        assert!(
            door.part("roof").is_none_or(|p| p.geo.empty()),
            "no roof over a bare wall"
        );
        let window = piece_plan(Piece::Window(0), &looks).expect("a window's wall");
        assert!(
            window.part("windows").is_some_and(|p| !p.geo.empty()),
            "its glass"
        );
        let roof = piece_plan(Piece::Roof(0, 0), &looks).expect("a house");
        assert!(
            roof.part("roof").is_some_and(|p| !p.geo.empty()),
            "its roof"
        );
        let styles = Content::new(client_base::testing::merged_content())
            .expect("the content")
            .fence_styles
            .clone();
        let fence = fence_piece(Piece::Fence(0), &styles).expect("a fence");
        let gate = fence_piece(Piece::Gate(0), &styles).expect("a gate");
        assert!(
            !fence.empty() && gate.idx() != fence.idx(),
            "a gate in its fence"
        );
        assert!(piece_plan(Piece::Fence(0), &looks).is_none());
    }
}
