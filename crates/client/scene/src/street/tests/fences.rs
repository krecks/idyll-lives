//! web/tests/fencePosts.test.ts and fenceWalls.test.ts, the same cases and values: posts drawn by the part of the street
//! whose fences end at them; a fence or gate meeting a wall has no post in it; a hedge beside a gate stops short of its post.

use crate::geometry::Geo;
use crate::street::Inst;
use crate::street::fences::{FenceOut, fence_hedges, has_corner, wall_corners, write_fences};
use crate::street::painter::Painter;
use client_base::content_types_b::{FenceKind as Style, FenceStyleDef};
use client_base::protocol_build::{Axis, FenceEdge, FenceKind};

fn fence(x: f64, z: f64) -> FenceEdge {
    FenceEdge {
        axis: Axis::H,
        x,
        z,
        kind: FenceKind::Fence,
        style: None,
    }
}

fn post_vertices(drawn: &[FenceEdge], round: &[FenceEdge]) -> usize {
    let mut p = Painter::new(Geo::new());
    let here = |_: f64, _: f64| true;
    write_fences(
        &mut p,
        drawn,
        &[],
        FenceOut {
            posts_from: Some(round),
            post_here: Some(&here),
            ..Default::default()
        },
    );
    p.geo.pos().len()
}

#[test]
fn the_lot_in_views_fences_leave_no_posts_in_the_streets_share() {
    let street = [fence(0.0, 0.0), fence(1.0, 0.0)];
    let lot = [fence(6.0, 0.0), fence(7.0, 0.0)];
    assert_eq!(
        post_vertices(&street, &[&street[..], &lot[..]].concat()),
        post_vertices(&street, &street)
    );
}

#[test]
fn a_corner_shared_with_a_fence_drawn_here_keeps_its_post() {
    let street = [fence(0.0, 0.0)];
    let lot = [fence(1.0, 0.0)];
    assert_eq!(
        post_vertices(&street, &[&street[..], &lot[..]].concat()),
        post_vertices(&street, &street)
    );
    assert!(post_vertices(&street, &street) > 0);
}

fn styles() -> Vec<FenceStyleDef> {
    vec![
        FenceStyleDef {
            id: "picket".into(),
            label: "Picket".into(),
            kind: Style::Picket,
            color: "#ffffff".into(),
            height: None,
            price: None,
        },
        FenceStyleDef {
            id: "hedge".into(),
            label: "Hedge".into(),
            kind: Style::Hedge,
            color: "#2f5a2a".into(),
            height: None,
            price: None,
        },
    ]
}
fn gate(x: f64, z: f64, style: f64) -> FenceEdge {
    FenceEdge {
        axis: Axis::H,
        x,
        z,
        kind: FenceKind::Gate,
        style: Some(style),
    }
}
fn hedge(x: f64, z: f64) -> FenceEdge {
    FenceEdge {
        axis: Axis::H,
        x,
        z,
        kind: FenceKind::Fence,
        style: Some(1.0),
    }
}
fn vertices(fences: &[FenceEdge], wall_at: Option<&dyn Fn(f64, f64) -> bool>) -> usize {
    let mut p = Painter::new(Geo::new());
    let mut hedges = Vec::new();
    write_fences(
        &mut p,
        fences,
        &styles(),
        FenceOut {
            hedges: Some(&mut hedges),
            wall_at,
            ..Default::default()
        },
    );
    p.geo.pos().len()
}
fn close(a: f64, b: f64, digits: i32) {
    assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}");
}

#[test]
fn the_corners_walls_end_or_turn_at() {
    let corners = wall_corners([(Axis::H, 4.0, 2.0), (Axis::V, 4.0, 2.0)]);
    let mut list: Vec<String> = [(4.0, 2.0), (4.0, 3.0), (5.0, 2.0), (3.0, 2.0)]
        .iter()
        .filter(|(x, z)| has_corner(&corners, *x, *z))
        .map(|(x, z)| format!("{x}:{z}"))
        .collect();
    list.sort();
    assert_eq!(list, ["4:2", "4:3", "5:2"]);
    assert_eq!(corners.len(), 3);
}

#[test]
fn a_gate_against_a_house_wall_has_no_post_standing_in_the_wall() {
    let walls = wall_corners([(Axis::V, 4.0, 2.0)]);
    let free = vertices(&[gate(3.0, 2.0, 0.0)], None);
    let against = vertices(
        &[gate(3.0, 2.0, 0.0)],
        Some(&|x, z| has_corner(&walls, x, z)),
    );
    assert!(against < free);
    assert!(against > 0);
    assert_eq!(vertices(&[gate(3.0, 2.0, 0.0)], Some(&|_, _| false)), free);
}

fn along(h: &Inst) -> f64 {
    h.s * 1.05
}

#[test]
fn a_hedge_beside_a_gate_stands_clear_of_its_post_at_its_size_as_planted() {
    let list = fence_hedges(
        &[
            hedge(1.0, 0.0),
            gate(2.0, 0.0, 1.0),
            hedge(3.0, 0.0),
            hedge(8.0, 0.0),
        ],
        &styles(),
        None,
    );
    let (left, right, lone) = (&list[0], &list[1], &list[2]);
    close(lone.x, 8.5, 2);
    assert!(along(lone) > 1.0);
    close(left.x + along(left) / 2.0, 2.0 - 0.12, 5);
    close(right.x - along(right) / 2.0, 3.0 + 0.12, 5);
    assert!(along(left) > 1.0);
    assert!(along(right) > 1.0);
}

#[test]
fn a_hedge_meeting_a_house_corner_stops_outside_it() {
    // A house's west wall from (2, 1) down; the hedge on its line above, (2, 0)-(2, 1).
    let walls = wall_corners([(Axis::V, 2.0, 1.0), (Axis::H, 2.0, 1.0)]);
    let wall_at = |x: f64, z: f64| has_corner(&walls, x, z);
    let h = &fence_hedges(
        &[FenceEdge {
            axis: Axis::V,
            ..hedge(2.0, 0.0)
        }],
        &styles(),
        Some(&wall_at),
    )[0];
    close(h.z + along(h) / 2.0, 1.0 - 0.12, 5);
    let free = &fence_hedges(
        &[FenceEdge {
            axis: Axis::V,
            ..hedge(2.0, 0.0)
        }],
        &styles(),
        None,
    )[0];
    assert!(
        free.z + along(free) / 2.0 > 1.0,
        "as planted it runs into the house"
    );
}

#[test]
fn a_hedge_between_two_gates_is_shortened_to_fit_between_their_posts() {
    let between = &fence_hedges(
        &[gate(0.0, 0.0, 1.0), hedge(1.0, 0.0), gate(2.0, 0.0, 1.0)],
        &styles(),
        None,
    )[0];
    close(between.x, 1.5, 5);
    close(between.x - along(between) / 2.0, 1.12, 5);
    close(between.x + along(between) / 2.0, 1.88, 5);
}
