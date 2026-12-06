//! wallCut.test.ts, its geometry half (the shader half, `CUTAWAY`'s hidden vertex, is H-03's): every triangle of the
//! cut parts has one cut; what lies flat on a cut wall is in its tone; boards stop at the faces of walls they meet.

use super::*;
use crate::geometry::Cut;
use client_base::protocol_build::{DiagonalAxis, DiagonalWall, OpeningKind};

const MEETS: (f64, f64) = (5.0, 2.0);
const DEPTH: f64 = 12.0;
const W: f64 = 12.0;

fn two_storeys() -> WorldStructure {
    let mut walls = Vec::new();
    let mut openings = Vec::new();
    let mut diagonals = Vec::new();
    let mut rooms = vec![0u16; (W * DEPTH * 2.0) as usize];
    for k in 0..2 {
        let kf = k as f64;
        let z0 = 2.0 + kf * DEPTH;
        let mut edge = |axis: Axis, x: f64, z: f64, kind: Option<DoorOrWindow>| {
            walls.push(wall(axis, x, z));
            if let Some(kind) = kind {
                openings.push(opening(axis, x, z, kind));
            }
        };
        for x in 2..8 {
            let x = x as f64;
            edge(
                Axis::H,
                x,
                z0,
                (x == 3.0 || x == 6.0).then_some(DoorOrWindow::Window),
            );
            edge(
                Axis::H,
                x,
                z0 + 5.0,
                if x == 4.0 || x == 5.0 {
                    Some(DoorOrWindow::Window)
                } else if x == 6.0 && k == 0 {
                    Some(DoorOrWindow::Door)
                } else {
                    None
                },
            );
        }
        for z in 0..5 {
            let z = z0 + z as f64;
            edge(
                Axis::V,
                2.0,
                z,
                (z == z0 + 2.0).then_some(DoorOrWindow::Window),
            );
            edge(
                Axis::V,
                8.0,
                z,
                (z == z0 + 2.0).then_some(DoorOrWindow::Window),
            );
            if k == 1 {
                edge(
                    Axis::V,
                    5.0,
                    z,
                    (z == z0 + 3.0).then_some(DoorOrWindow::Door),
                );
            }
        }
        if k == 0 {
            edge(Axis::V, MEETS.0, MEETS.1, Some(DoorOrWindow::Door));
        }
        for z in 0..5 {
            for x in 2..8 {
                rooms[((z0 as usize + z) * W as usize) + x] =
                    if k == 1 && x >= 5 { 3 } else { k as u16 + 1 };
            }
        }
        let r = kf + 1.0;
        diagonals.push(DiagonalWall {
            axis: DiagonalAxis::Dp,
            x: 3.0,
            z: z0 + 3.0,
            kind: OpeningKind::Window,
            rooms: [r, r],
            faces: None,
            form: None,
            style: None,
        });
        diagonals.push(DiagonalWall {
            axis: DiagonalAxis::Dn,
            x: 4.0,
            z: z0 + 3.0,
            kind: OpeningKind::Door,
            rooms: [r, r],
            faces: None,
            form: None,
            style: None,
        });
    }
    world(
        json!({ "width": W, "depth": DEPTH * 2.0, "storeyDepth": DEPTH, "storeys": 2, "walls": walls, "openings": openings, "diagonals": diagonals, "rooms": rooms }),
    )
}

fn storey(k: f64) -> HousePlan {
    let w = two_storeys();
    let never = |_: f64, _: f64| false;
    let build = if k == 0.0 {
        StoreyBuild::default()
    } else {
        StoreyBuild {
            upper: true,
            covered: Some(&never),
            ..Default::default()
        }
    };
    HousePlanner::new()
        .build(&w, Some(&view(0.0, k * DEPTH, W, DEPTH)), &build)
        .expect("a house")
}

#[test]
fn every_triangle_of_the_walls_windows_and_doors_has_one_cut() {
    for k in [0.0, 1.0] {
        let plan = storey(k);
        let mut mixed: Vec<String> = Vec::new();
        let mut hidden = 0;
        for part in plan
            .parts
            .iter()
            .chain(plan.doors.iter().flat_map(|d| d.parts.iter()))
        {
            if !part.cut {
                continue;
            }
            let (cut, idx) = (part.geo.cut(), part.geo.idx());
            let of = |v: u32| &cut[v as usize * 4..v as usize * 4 + 3];
            for t in idx.chunks(3) {
                let (a, b, c) = (of(t[0]), of(t[1]), of(t[2]));
                if a != b || a != c {
                    mixed.push(format!("{}: {a:?} | {b:?} | {c:?}", part.name));
                } else if cut[t[0] as usize * 4 + 1] as u32 == Cut::Hide {
                    hidden += 1;
                }
            }
        }
        assert_eq!(
            mixed.iter().take(5).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "storey {k}"
        );
        assert!(hidden > 100, "storey {k}: {hidden}");
    }
}

#[test]
fn what_lies_flat_on_a_cut_wall_is_in_the_cut_walls_tone() {
    let mut stray: Vec<String> = Vec::new();
    let mut caps = 0;
    let cap = HOUSE_LOOK.cap.to_uppercase();
    for part in storey(0.0).parts.iter().filter(|p| p.cut) {
        let g = &part.geo;
        let (pos, col, cut, idx) = (g.pos(), g.col(), g.cut(), g.idx());
        for t in idx.chunks(3) {
            let vs = [t[0] as usize, t[1] as usize, t[2] as usize];
            if vs.iter().any(|&v| {
                cut[v * 4 + 1] as u32 != Cut::Clamp
                    || cut[v * 4 + 3] > 0
                    || pos[v * 3 + 1] < WALL_STUB
            }) {
                continue;
            }
            let [a, b, c] = vs.map(|v| [pos[v * 3], pos[v * 3 + 2]]);
            if ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() < 1e-6 {
                continue;
            }
            if hex(col, vs[0]) == cap {
                caps += 1;
            } else {
                stray.push(format!(
                    "{} {} at {:.2}, {:.2}",
                    part.name,
                    hex(col, vs[0]),
                    a[0],
                    a[1]
                ));
            }
        }
    }
    assert_eq!(
        stray.iter().take(5).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
    assert!(caps > 50, "{caps}");
}

#[test]
fn a_doors_side_board_stops_at_the_face_of_a_wall_that_meets_the_doors_wall() {
    let t = WALL_HALF;
    let mut inside: Vec<String> = Vec::new();
    let mut boards = 0;
    let plan = storey(0.0);
    let g = &plan.part("trim").unwrap().geo;
    let (pos, col, cut) = (g.pos(), g.col(), g.cut());
    for v in 0..pos.len() / 3 {
        let (x, y, z) = (pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]);
        let off = (x - MEETS.0).abs();
        if cut[v * 4 + 1] as u32 != Cut::Clamp
            || off < t - 1e-6
            || off > t + 0.03
            || y < 0.2
            || y > WALL_HEIGHT - 0.01
            || z > MEETS.1 + 0.5
        {
            continue;
        }
        if (z - MEETS.1).abs() < t - 1e-6 {
            inside.push(format!("{} {x:.3}, {y:.2}, {z:.3}", hex(col, v)));
        } else if z > MEETS.1 {
            boards += 1;
        }
    }
    assert_eq!(
        inside.iter().take(5).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
    assert!(boards > 0);
}

#[test]
fn nothing_but_a_walls_own_top_lies_in_the_plane_of_its_top() {
    let t = WALL_HALF;
    let z0 = 2.0;
    let cap = HOUSE_LOOK.cap.to_uppercase();
    let plan = storey(0.0);
    let g = &plan.part("trim").unwrap().geo;
    let (pos, col) = (g.pos(), g.col());
    let mut inside: Vec<String> = Vec::new();
    for v in 0..pos.len() / 3 {
        let (x, y, z) = (pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]);
        if y < WALL_HEIGHT - 0.0005
            || (z - z0).abs() > t - 0.004 - 1e-6
            || x < 2.0 + t
            || x > 8.0 - t
        {
            continue;
        }
        if hex(col, v) != cap {
            inside.push(format!("{} {x:.3}, {y:.3}, {z:.3}", hex(col, v)));
        }
    }
    assert_eq!(
        inside.iter().take(5).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
}
