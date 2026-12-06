//! gutters.test.ts: a gutter along every level eave over the open, a downpipe at two corners on plain wall only.

use super::*;

const W: f64 = 24.0;
const D: f64 = 20.0;

/// A box house (wall centre lines x0..x1, z0..z1) on a lot at (`lot`, 0), `windows` in its walls; `upper`: a storey
/// on it over the tiles `upper` says.
fn build_world(
    lot: f64,
    windows: Vec<Opening>,
    upper: Option<&dyn Fn(f64, f64) -> bool>,
) -> WorldStructure {
    let (x0, z0, x1, z1) = (lot + 4.0, 5.0, lot + 12.0, 11.0);
    let mut walls = Vec::new();
    let storeys = if upper.is_some() { 2.0 } else { 1.0 };
    let mut rooms = vec![0u16; (W * D * storeys) as usize];
    let ground = |x: f64, z: f64| x >= x0 && x < x1 && z >= z0 && z < z1;
    let mut boxed = |inside: &dyn Fn(f64, f64) -> bool, row: f64, id: u16| {
        for z in 0..D as i64 {
            for x in 0..W as i64 {
                let (x, z) = (x as f64, z as f64);
                if inside(x, z) {
                    rooms[((z + row) * W + x) as usize] = id;
                }
                if inside(x, z) != inside(x, z - 1.0) {
                    walls.push(wall(Axis::H, x, z + row));
                }
                if inside(x, z) != inside(x - 1.0, z) {
                    walls.push(wall(Axis::V, x, z + row));
                }
            }
        }
    };
    boxed(&ground, 0.0, 1);
    if let Some(up) = upper {
        boxed(&|x, z| ground(x, z) && up(x, z), D, 2);
    }
    let mut plot = json!({ "id": 0, "name": "Home", "x": lot, "z": 0, "w": 16, "d": D, "public": false, "entry": null, "house": [x0, z0, x1, z1] });
    let mut fields = json!({ "width": W, "depth": D * storeys, "walls": walls, "openings": windows, "diagonals": [], "rooms": rooms });
    if upper.is_some() {
        plot["storeys"] = json!(2);
        fields["storeys"] = json!(2);
        fields["storeyDepth"] = json!(D);
    }
    fields["plots"] = json!([plot]);
    world(fields)
}

fn lot_with(look: impl Fn(&Scheme) -> bool) -> f64 {
    (0..8)
        .map(|x| x as f64)
        .find(|x| look(&house_scheme(*x, 0.0)))
        .expect("such a lot")
}

fn hip() -> f64 {
    lot_with(|s| s.hip)
}
fn gable() -> f64 {
    lot_with(|s| !s.hip)
}

fn trim_of(w: &WorldStructure, lot: f64, storey: f64) -> Geo {
    let covered = |x: f64, z: f64| {
        storey == 0.0
            && w.storeys.unwrap_or(1.0) > 1.0
            && w.rooms
                .get(((z + D) * W + x) as usize)
                .is_none_or(|r| *r != 0)
    };
    let build = if storey != 0.0 {
        StoreyBuild {
            upper: true,
            ..Default::default()
        }
    } else {
        StoreyBuild {
            covered: Some(&covered),
            ..Default::default()
        }
    };
    let mut plan = HousePlanner::new()
        .build(w, Some(&view(lot, storey * D, 16.0, D)), &build)
        .expect("a house");
    let i = plan
        .parts
        .iter()
        .position(|p| p.name == "roofTrim")
        .expect("roof trim");
    plan.parts.swap_remove(i).geo
}

/// The gutters' troughs: the roof trim's faces looking up, each as its box in plan and its height.
fn troughs(trim: &Geo) -> Vec<([f64; 4], f64)> {
    let (nor, idx) = (trim.nor(), trim.idx());
    let mut out = Vec::new();
    let mut t = 0;
    while t < idx.len() {
        if nor[idx[t] as usize * 3 + 1] < 0.99 {
            t += 6;
            continue;
        }
        let vs = &idx[t..t + 6];
        let xs: Vec<f64> = vs.iter().map(|v| at(trim, *v)[0]).collect();
        let zs: Vec<f64> = vs.iter().map(|v| at(trim, *v)[2]).collect();
        let min = |l: &[f64]| l.iter().copied().fold(f64::INFINITY, f64::min);
        let max = |l: &[f64]| l.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        out.push(([min(&xs), min(&zs), max(&xs), max(&zs)], at(trim, vs[0])[1]));
        t += 6;
    }
    out
}

/// The downpipes: what of the roof's trim hangs under the eaves, as each pipe's place and its foot.
fn pipes(trim: &Geo) -> Vec<[f64; 3]> {
    let eaves = WALL_HEIGHT - 0.6;
    let mut out: Vec<[f64; 3]> = Vec::new();
    for p in points(trim) {
        if p[1] > eaves {
            continue;
        }
        match out
            .iter_mut()
            .find(|q| ((q[0] - p[0]).powi(2) + (q[1] - p[2]).powi(2)).sqrt() < 0.15)
        {
            Some(q) => q[2] = q[2].min(p[1]),
            None => out.push([p[0], p[2], p[1]]),
        }
    }
    out
}

#[test]
fn a_hip_roof_has_one_along_each_of_its_four_eaves_a_gable_roof_along_its_two_long_ones() {
    let h = troughs(&trim_of(&build_world(hip(), vec![], None), hip(), 0.0));
    assert_eq!(h.len(), 4);
    let g = troughs(&trim_of(&build_world(gable(), vec![], None), gable(), 0.0));
    assert_eq!(g.len(), 2);
    for t in &g {
        assert!(t.0[2] - t.0[0] > 8.5);
    }
    for t in h.iter().chain(&g) {
        assert!(t.1 > WALL_HEIGHT - 0.3);
    }
}

#[test]
fn none_far_off() {
    let mut far = Geo::new();
    HousePlanner::new().far_house(
        &mut far,
        &FarPlot {
            x: hip(),
            z: 0.0,
            house: [hip() + 4.0, 5.0, hip() + 12.0, 11.0],
            ..Default::default()
        },
    );
    assert_eq!(far.idx().len() / 3, 14);
}

#[test]
fn a_roof_round_a_storey_above_has_gutters_over_the_open_only() {
    let lot = hip();
    let up = move |x: f64, z: f64| x >= lot + 6.0 && x < lot + 10.0 && z >= 7.0 && z < 9.0;
    let w = build_world(lot, vec![], Some(&up));
    let all = troughs(&trim_of(&w, lot, 0.0));
    assert_eq!(all.len(), 4);
    for g in &all {
        assert!(g.0[0] < lot + 4.0 || g.0[2] > lot + 12.0 || g.0[1] < 5.0 || g.0[3] > 11.0);
    }
}

#[test]
fn two_downpipes_at_opposite_corners_down_to_the_ground() {
    let g = gable();
    let mut found = pipes(&trim_of(&build_world(g, vec![], None), g, 0.0));
    assert_eq!(found.len(), 2);
    found.sort_by(|p, q| p[0].partial_cmp(&q[0]).unwrap());
    let (a, b) = (found[0], found[1]);
    assert!(a[0] < g + 5.0);
    assert!(b[0] > g + 11.0);
    assert!((a[1] - b[1]).abs() > 5.5);
    for p in &found {
        assert!(close(p[2], 0.1, 6));
    }
}

#[test]
fn not_across_a_window_at_the_other_end_of_its_eave_or_not_at_all() {
    let g = gable();
    let other = pipes(&trim_of(
        &build_world(
            g,
            vec![opening(Axis::H, g + 4.0, 5.0, DoorOrWindow::Window)],
            None,
        ),
        g,
        0.0,
    ));
    assert_eq!(other.len(), 2);
    assert!(other.iter().filter(|p| p[1] < 5.0).all(|p| p[0] > g + 11.0));
    let none = pipes(&trim_of(
        &build_world(
            g,
            vec![
                opening(Axis::H, g + 4.0, 5.0, DoorOrWindow::Window),
                opening(Axis::H, g + 11.0, 5.0, DoorOrWindow::Window),
            ],
            None,
        ),
        g,
        0.0,
    ));
    assert_eq!(none.len(), 1);
    assert!(none[0][1] > 11.0);
}

#[test]
fn from_a_storey_above_past_the_storey_below_or_onto_its_roof() {
    let g = gable();
    let whole = |_: f64, _: f64| true;
    let bx = pipes(&trim_of(&build_world(g, vec![], Some(&whole)), g, 1.0));
    assert_eq!(bx.len(), 2);
    for p in &bx {
        assert!(close(p[2], 0.1 - WALL_HEIGHT, 6));
    }
    let moved = pipes(&trim_of(
        &build_world(
            g,
            vec![opening(Axis::H, g + 4.0, 5.0, DoorOrWindow::Window)],
            Some(&whole),
        ),
        g,
        1.0,
    ));
    assert!(moved.iter().filter(|p| p[1] < 5.0).all(|p| p[0] > g + 11.0));
    let up = move |x: f64, z: f64| x >= g + 6.0 && x < g + 10.0 && z >= 7.0 && z < 9.0;
    let back = pipes(&trim_of(&build_world(g, vec![], Some(&up)), g, 1.0));
    assert!(!back.is_empty());
    for p in &back {
        assert!(close(p[2], 0.2, 6), "{p:?}");
    }
}

#[test]
fn a_neighbours_silhouette_has_its_gutters_and_its_pipes_clear_of_its_windows() {
    let g = gable();
    let planner = HousePlanner::new();
    let spec = SilhouetteSpec {
        x0: g + 4.0,
        z0: 5.0,
        x1: g + 12.0,
        z1: 11.0,
        lot: [g, 0.0],
        front: [0.0, -1.0],
        ..Default::default()
    };
    let count = |openings: Vec<Opening>| {
        let plan = planner.silhouettes(std::slice::from_ref(&spec), &openings, None);
        let geo = plan.part("silhouetteTrim");
        geo.pos()
            .chunks(3)
            .filter(|p| (p[1] - 0.1).abs() < 1e-9)
            .count()
            / 12
    };
    assert_eq!(count(vec![]), 2);
    assert_eq!(
        count(vec![
            opening(Axis::H, g + 4.0, 5.0, DoorOrWindow::Window),
            opening(Axis::H, g + 11.0, 5.0, DoorOrWindow::Window)
        ]),
        1
    );
}
