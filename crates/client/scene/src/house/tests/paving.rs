//! The garden's paving: a floor covering on a tile outdoors drawn on the ground storey as paving lying on the ground,
//! in its covering's look, with the lawn's flowers kept off it; not upstairs.

use super::*;
use crate::nature::lawn_mask;
use client_base::content_types_b::FloorCoveringDef;

const W: f64 = 12.0;
const D: f64 = 10.0;

/// A 4 × 3 room at (2, 2), light gravel laid on garden tile (8, 6) and on room tile (3, 3).
fn paved() -> WorldStructure {
    let inside = |x: f64, z: f64| (2.0..6.0).contains(&x) && (2.0..5.0).contains(&z);
    let mut walls = Vec::new();
    let mut rooms = vec![0u16; (W * D) as usize];
    for z in 0..D as i64 {
        for x in 0..W as i64 {
            let (x, z) = (x as f64, z as f64);
            if inside(x, z) {
                rooms[(z * W + x) as usize] = 1;
            }
            if inside(x, z) != inside(x, z - 1.0) {
                walls.push(wall(Axis::H, x, z));
            }
            if inside(x, z) != inside(x - 1.0, z) {
                walls.push(wall(Axis::V, x, z));
            }
        }
    }
    world(
        json!({ "width": W, "depth": D, "walls": walls, "openings": [], "diagonals": [], "rooms": rooms,
        "floors": [[8, 6, 1], [3, 3, 1]] }),
    )
}

fn planner() -> HousePlanner {
    let mut p = HousePlanner::new();
    p.set_looks(HouseLooks {
        floors: vec![FloorCoveringDef {
            id: "paving.gravel.light".into(),
            label: "Light gravel".into(),
            finish: "gravel".into(),
            color: "#FFFFFF".into(),
            price: Some(3.0),
            outdoor: true,
        }],
        ..Default::default()
    });
    p
}

#[test]
fn a_paved_garden_tile_is_paving_on_the_ground_in_its_look_and_no_lawn() {
    let w = paved();
    let plan = (planner().build(&w, Some(&view(0.0, 0.0, W, D)), &StoreyBuild::default()))
        .expect("a house");
    let part = plan.part("floors-gravel").expect("the gravel");
    assert_eq!(part.surface.key(), Some("material.path.gravel"));
    let garden: Vec<[f64; 3]> = points(&part.geo)
        .into_iter()
        .filter(|p| p[0] >= 8.0 && p[0] <= 9.0 && p[2] >= 6.0 && p[2] <= 7.0)
        .collect();
    assert_eq!(garden.len(), 4, "one quad over the tile");
    assert!(
        garden.iter().all(|p| (p[1] - PAVING_Y).abs() < 1e-9),
        "{garden:?}"
    );
    // The Floor tool's covering preview has the tile's surface to lay on.
    assert!(plan.surfaces.floors.iter().any(|(k, _)| k == "8:6"));
    // No flowers on it, nor on the room's; the next garden tile keeps them.
    let mask = lawn_mask(&w, None, None);
    let at = |x: f64, z: f64| mask.hidden[(z * W + x) as usize];
    assert_eq!((at(8.0, 6.0), at(3.0, 3.0), at(9.0, 6.0)), (1, 1, 0));
}

#[test]
fn upstairs_a_floor_outside_the_rooms_is_not_drawn() {
    let w = paved();
    let up = StoreyBuild {
        upper: true,
        ..Default::default()
    };
    let plan = (planner().build(&w, Some(&view(0.0, 0.0, W, D)), &up)).expect("a house");
    let outside = plan.part("floors-gravel").map_or(0, |p| {
        points(&p.geo)
            .into_iter()
            .filter(|p| p[0] >= 8.0 && p[2] >= 6.0)
            .count()
    });
    assert_eq!(outside, 0);
}
