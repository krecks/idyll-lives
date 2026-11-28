//! chamfers.test.ts: the trim's, the plinth's and a door leaf's arrises eased 4 mm at 45°, inside their boards.

use super::*;
use std::f64::consts::SQRT_2;

const W: f64 = 20.0;
const D: f64 = 16.0;
const X0: f64 = 4.0;
const Z0: f64 = 4.0;
const X1: f64 = 12.0;
const Z1: f64 = 10.0;

fn house() -> HousePlan {
    let inside = |x: f64, z: f64| x >= X0 && x < X1 && z >= Z0 && z < Z1;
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
    let openings = vec![
        opening(Axis::H, 6.0, Z0, DoorOrWindow::Door),
        opening(Axis::H, 9.0, Z0, DoorOrWindow::Window),
        opening(Axis::V, X1, 6.0, DoorOrWindow::Window),
    ];
    let w = world(
        json!({ "width": W, "depth": D, "walls": walls, "openings": openings, "diagonals": [], "rooms": rooms }),
    );
    HousePlanner::new()
        .build(&w, Some(&view(0.0, 0.0, W, D)), &StoreyBuild::default())
        .expect("a house")
}

/// A geometry's triangles as (normal, shortest side).
fn faces(g: &Geo) -> Vec<([f64; 3], f64)> {
    let (nor, idx) = (g.nor(), g.idx());
    idx.chunks(3)
        .map(|t| {
            let p = [at(g, t[0]), at(g, t[1]), at(g, t[2])];
            let side = |a: [f64; 3], b: [f64; 3]| {
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
            };
            let v = t[0] as usize;
            (
                [nor[v * 3], nor[v * 3 + 1], nor[v * 3 + 2]],
                side(p[0], p[1]).min(side(p[1], p[2])).min(side(p[2], p[0])),
            )
        })
        .collect()
}

/// A chamfer's face: its normal halfway between two of the axes.
fn eased(n: [f64; 3]) -> bool {
    n.iter()
        .filter(|c| (c.abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6)
        .count()
        == 2
}

#[test]
fn the_trim_the_plinth_and_a_door_leaf_have_chamfers() {
    let plan = house();
    let leaf = plan
        .doors
        .iter()
        .flat_map(|d| d.parts.iter())
        .find(|p| !p.geo.empty())
        .expect("a leaf");
    for part in [
        plan.part("trim").unwrap(),
        plan.part("plinth").unwrap(),
        leaf,
    ] {
        let chamfers: Vec<_> = faces(&part.geo)
            .into_iter()
            .filter(|f| eased(f.0))
            .collect();
        assert!(
            chamfers.len() > if part.name == "trim" { 150 } else { 8 },
            "{}: {}",
            part.name,
            chamfers.len()
        );
        for f in &chamfers {
            assert!(f.1 < 0.004 * 3f64.sqrt() + 1e-6);
        }
        assert!(chamfers.iter().any(|f| (f.1 - 0.004 * SQRT_2).abs() < 1e-6));
    }
}

#[test]
fn a_chamfer_is_cut_into_its_board() {
    let plan = house();
    let reach = |name: &str| -> Vec<f64> {
        let (mut x0, mut z0, mut x1, mut z1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for p in points(&plan.part(name).unwrap().geo) {
            (x0, z0, x1, z1) = (x0.min(p[0]), z0.min(p[2]), x1.max(p[0]), z1.max(p[2]));
        }
        [X0 - x0, Z0 - z0, x1 - X1, z1 - Z1]
            .iter()
            .map(|v| client_base::js::round((v - WALL_HALF) * 1e6) / 1e6)
            .collect()
    };
    // The sills, 7 cm out on the two walls with a window; elsewhere the casings and the corner boards, 2.4 cm.
    assert_eq!(reach("trim"), vec![0.025, 0.07, 0.07, 0.025]);
    assert_eq!(reach("plinth"), vec![0.03, 0.03, 0.03, 0.03]);
}
