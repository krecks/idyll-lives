//! roofArea.test.ts: the roof left round a storey above (a ring) is one surface, hipped all round.

use super::*;

const DEPTH: f64 = 12.0;
const W: f64 = 12.0;
const X0: f64 = 2.0;
const Z0: f64 = 2.0;
const X1: f64 = 8.0;
const Z1: f64 = 7.0;
const UX0: f64 = 3.0;
const UZ0: f64 = 3.0;
const UX1: f64 = 7.0;
const UZ1: f64 = 6.0;

fn two_storeys() -> WorldStructure {
    let mut walls = Vec::new();
    let mut rooms = vec![0u16; (W * DEPTH * 2.0) as usize];
    for k in 0..2 {
        let (z0, z1) = (Z0 + k as f64 * DEPTH, Z1 + k as f64 * DEPTH);
        for x in X0 as i64..X1 as i64 {
            walls.push(wall(Axis::H, x as f64, z0));
            walls.push(wall(Axis::H, x as f64, z1));
        }
        for z in z0 as i64..z1 as i64 {
            walls.push(wall(Axis::V, X0, z as f64));
            walls.push(wall(Axis::V, X1, z as f64));
        }
    }
    for z in Z0 as usize..Z1 as usize {
        for x in X0 as usize..X1 as usize {
            rooms[z * W as usize + x] = 1;
        }
    }
    for z in UZ0 as usize..UZ1 as usize {
        for x in UX0 as usize..UX1 as usize {
            rooms[(z + DEPTH as usize) * W as usize + x] = 2;
        }
    }
    world(
        json!({ "width": W, "depth": DEPTH * 2.0, "storeyDepth": DEPTH, "storeys": 2, "walls": walls, "diagonals": [], "rooms": rooms }),
    )
}

fn ring() -> HousePlan {
    let w = two_storeys();
    let room = |x: f64, z: f64| {
        if x >= 0.0 && z >= 0.0 && x < W && z < DEPTH * 2.0 {
            w.rooms[(z * W + x) as usize]
        } else {
            0
        }
    };
    let covered = |x: f64, z: f64| room(x, z + DEPTH) != 0;
    HousePlanner::new()
        .build(
            &w,
            Some(&view(0.0, 0.0, W, DEPTH)),
            &StoreyBuild {
                covered: Some(&covered),
                ..Default::default()
            },
        )
        .expect("a house")
}

/// The heights of the roof's slopes over (x, z): faces looking up in the roof's own colour.
fn tops(plan: &HousePlan, x: f64, z: f64) -> Vec<f64> {
    let g = &plan.part("roof").expect("a roof").geo;
    let (nor, idx, col) = (g.nor(), g.idx(), g.col());
    let own = hex(
        &{
            let c = rgb(&house_scheme(0.0, 0.0).roof);
            [c[0] as u8, c[1] as u8, c[2] as u8, 255]
        },
        0,
    );
    let mut out = Vec::new();
    for t in idx.chunks(3) {
        let a = t[0] as usize;
        if nor[a * 3 + 1] <= 0.5 || hex(col, a) != own {
            continue;
        }
        if let Some(h) = height_over(at(g, t[0]), at(g, t[1]), at(g, t[2]), x, z) {
            out.push(h);
        }
    }
    out
}

#[test]
fn round_the_storey_above_the_roof_is_one_surface() {
    let plan = ring();
    let mut twice = Vec::new();
    let mut tiles = 0;
    for z in Z0 as i64..Z1 as i64 {
        for x in X0 as i64..X1 as i64 {
            let (x, z) = (x as f64, z as f64);
            if x >= UX0 && x < UX1 && z >= UZ0 && z < UZ1 {
                continue;
            }
            tiles += 1;
            for [dx, dz] in [
                [0.45, 0.15],
                [0.55, 0.85],
                [0.15, 0.55],
                [0.85, 0.45],
                [0.2, 0.35],
                [0.8, 0.65],
            ] {
                let h = tops(&plan, x + dx, z + dz);
                if h.len() != 1 {
                    twice.push(format!("{}, {}: {} faces", x + dx, z + dz, h.len()));
                }
            }
        }
    }
    assert_eq!(
        tiles as f64,
        (X1 - X0) * (Z1 - Z0) - (UX1 - UX0) * (UZ1 - UZ0)
    );
    assert_eq!(twice, Vec::<String>::new());
}

#[test]
fn the_ring_has_no_gable_ends() {
    assert_eq!(ring().part("gables").map_or(0, |p| p.geo.idx().len()), 0);
}

#[test]
fn its_eaves_stand_half_a_wall_plus_the_overhang_out() {
    let plan = ring();
    let pts = points(&plan.part("roof").unwrap().geo);
    let d = 0.47;
    let min = |k: usize| pts.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
    let max = |k: usize| pts.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
    assert!(close(min(0), X0 - d, 6));
    assert!(close(max(0), X1 + d, 6));
    assert!(close(min(2), Z0 - d, 6));
    assert!(close(max(2), Z1 + d, 6));
}

#[test]
fn a_rim_one_tile_wide_is_a_ridge() {
    let plan = ring();
    let corner = tops(&plan, 5.25, Z0 + 0.15);
    let mid = tops(&plan, 5.5, Z0 + 0.5);
    assert_eq!(corner.len(), 1);
    assert!(!mid.is_empty());
    assert!(mid.iter().copied().fold(f64::INFINITY, f64::min) > corner[0] + 0.2);
}

#[test]
fn no_slope_of_it_comes_down_under_its_eaves() {
    let plan = ring();
    let low = points(&plan.part("roof").unwrap().geo)
        .iter()
        .map(|p| p[1])
        .fold(f64::INFINITY, f64::min);
    assert!(
        close(low, 2.8 - 0.4 * tan_deg(34.0) + 0.14 - 0.004, 4),
        "{low}"
    );
}

#[test]
fn a_plain_rectangle_keeps_the_classic_roof() {
    let w = two_storeys();
    let never = |_: f64, _: f64| false;
    let plan = HousePlanner::new()
        .build(
            &w,
            Some(&view(0.0, DEPTH, W, DEPTH)),
            &StoreyBuild {
                upper: true,
                covered: Some(&never),
                ..Default::default()
            },
        )
        .expect("a house");
    assert!(plan.part("roof").unwrap().geo.idx().len() / 3 < 70);
}
