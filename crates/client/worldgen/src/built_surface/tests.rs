//! The surface's and `profile_of`'s cases; then every number on the same worlds, held to `goldens/surface.json`
//! to the bit.
use super::*;
use crate::bless;
use crate::land::blank_land;
use crate::roads_basics::RoadEnd;
use serde_json::{Value, json};

pub(crate) fn line(
    a: [f64; 2],
    b: [f64; 2],
    width: f64,
    kind: RoadKind,
    ends: [RoadEnd; 2],
    bridge: Option<[f64; 2]>,
) -> RoadPlan {
    let n = 1.0_f64.max(js::round(
        ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt(),
    )) as usize;
    let points = (0..=n)
        .map(|k| {
            [
                a[0] + ((b[0] - a[0]) * k as f64) / n as f64,
                a[1] + ((b[1] - a[1]) * k as f64) / n as f64,
            ]
        })
        .collect();
    RoadPlan {
        points,
        width,
        ends,
        name: None,
        lots: None,
        island: None,
        kind: Some(kind),
        area: None,
        bridge,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

const W: f64 = 160.0;
const D: f64 = 120.0;
const CHANNEL: [f64; 2] = [70.0, 84.0];
const WATER: f64 = 0.0;

fn make_land() -> Land {
    let mut land = blank_land(W, D, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let k = j * cols + i;
            if (CHANNEL[0]..=CHANNEL[1]).contains(&x) {
                land.wl[k] = (WATER * 100.0) as i16;
                land.h[k] = -150;
            } else {
                land.h[k] =
                    js::round((10.0 * (x / 25.0).sin() + 0.15 * z + 2.0 * (z / 7.0).sin()) * 100.0)
                        as i16;
            }
        }
    }
    land
}

fn test_roads() -> Vec<RoadPlan> {
    use RoadEnd::*;
    vec![
        line(
            [0.0, 40.0],
            [130.0, 40.0],
            7.0,
            RoadKind::Street,
            [Out, Join],
            Some([66.0, 88.0]),
        ),
        line(
            [30.0, 42.15],
            [30.0, 110.0],
            7.0,
            RoadKind::Lane,
            [Join, Dead],
            None,
        ),
        line(
            [130.0, 40.0],
            [159.0, 40.0],
            7.0,
            RoadKind::Country,
            [Join, Out],
            None,
        ),
        line(
            [110.0, 43.5],
            [110.0, 100.0],
            2.0,
            RoadKind::Trail,
            [Join, Dead],
            None,
        ),
        line(
            [55.0, 5.0],
            [55.0, 75.0],
            7.0,
            RoadKind::Street,
            [Dead, Dead],
            None,
        ),
    ]
}
const PLOTS: [[f64; 4]; 3] = [
    [10.0, 20.0, 15.0, 15.0],
    [34.0, 60.0, 15.0, 15.0],
    [130.0, 90.0, 10.0, 10.0],
];
fn test_paths() -> Vec<PathRect> {
    vec![
        PathRect {
            x: 20.0,
            z: 35.0,
            w: 3.0,
            d: 1.5,
            look: None,
        },
        PathRect {
            x: 33.5,
            z: 66.0,
            w: 0.5,
            d: 1.0,
            look: None,
        },
    ]
}
const FACING: [f64; 3] = [2.0, 1.0, 0.0];

fn world<'a>(roads: &'a [RoadPlan], paths: &'a [PathRect]) -> SurfaceWorld<'a> {
    SurfaceWorld {
        plots: PLOTS.to_vec(),
        roads,
        paths,
        facing: Some(&FACING),
        slope: Some(0.4),
        junctions: &[],
    }
}

fn close(a: f64, b: f64, digits: i32) -> bool {
    (a - b).abs() < 10f64.powi(-digits) / 2.0
}
fn heights(v: &[f32]) -> Vec<f64> {
    v.iter().map(|&y| y as f64).collect()
}

#[test]
fn every_road_within_its_grade_a_trail_on_the_land_as_it_lies() {
    let (roads, paths) = (test_roads(), test_paths());
    let land = make_land();
    let surface = built_surface_of(&world(&roads, &paths), land.clone());
    for (i, r) in roads.iter().enumerate() {
        let (s, y) = surface.profile(i);
        if r.kind == Some(RoadKind::Trail) {
            let ls = lengths(&r.points);
            for k in 0..s.len() {
                let p = point_at(&r.points, s[k] as f64, &ls).p;
                assert!(close(y[k] as f64, height_at(&land, p[0], p[1]), 4));
            }
            continue;
        }
        assert!(s.len() > 1);
        for k in 0..s.len() - 1 {
            assert!(
                (y[k + 1] as f64 - y[k] as f64).abs() / (s[k + 1] as f64 - s[k] as f64)
                    <= grade(r.kind.unwrap()) + 1e-3
            );
        }
    }
    let (s, y) = surface.profile(0);
    assert!((y[s.len() - 1] as f64 - y[0] as f64).abs() < 10.0 * 0.9);
}

#[test]
fn a_junction_is_one_height_over_its_arms() {
    let (roads, paths) = (test_roads(), test_paths());
    let surface = built_surface_of(&world(&roads, &paths), make_land());
    let junctions = surface.junction_heights();
    assert_eq!(junctions.len(), 2);
    for j in &junctions {
        assert!(j.arms.len() >= 2);
        for a in &j.arms {
            assert!(a.to - a.from > 4.0);
            let mut s = a.from;
            while s <= a.to {
                assert!(close(surface.road_y(a.road, s), j.y, 4));
                s += 0.5;
            }
        }
    }
    assert!(close(surface.road_y(2, 0.0), surface.road_y(0, 130.0), 4));
}

#[test]
fn a_lots_pad_stands_near_its_roads_height_where_its_way_in_meets_it() {
    let (roads, paths) = (test_roads(), test_paths());
    let land = make_land();
    let w = world(&roads, &paths);
    let surface = built_surface_of(&w, land.clone());
    let found = surface_plots(&w);
    assert_eq!(found[0].entry.unwrap().road, 0);
    assert!(close(found[0].entry.unwrap().s, 21.5, 1));
    assert!(close(found[0].front.unwrap()[0], 10.0, 1));
    assert!(close(found[0].front.unwrap()[1], 25.0, 1));
    assert_eq!(found[1].entry.unwrap().road, 1);
    assert!(found[2].entry.is_none());
    let cols = land.cols as usize;
    let middle = |p: [f64; 4]| {
        let mut under: Vec<f64> = Vec::new();
        let mut z = ((p[1] / LAND_CELL).floor() + 1.0) * LAND_CELL;
        while z < p[1] + p[3] {
            let mut x = ((p[0] / LAND_CELL).floor() + 1.0) * LAND_CELL;
            while x < p[0] + p[2] {
                under.push(
                    land.h[(z / LAND_CELL) as usize * cols + (x / LAND_CELL) as usize] as f64
                        / 100.0,
                );
                x += LAND_CELL;
            }
            z += LAND_CELL;
        }
        (under.iter().cloned().fold(f64::INFINITY, f64::min)
            + under.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
            / 2.0
    };
    for (i, p) in found.iter().enumerate() {
        let Some(e) = p.entry else { continue };
        assert_eq!(surface.entry_y(i), surface.road_y(e.road, e.s));
        assert!((surface.pad_y(i) - surface.entry_y(i)).abs() <= ENTRY_MAX + 1e-9);
        let m = middle([p.x, p.z, p.w, p.d]);
        if (m - surface.entry_y(i)).abs() < ENTRY_MAX - 0.01 {
            assert!(close(surface.pad_y(i), m, 4));
        }
    }
    assert!(close(surface.pad_y(2), middle(PLOTS[2]), 6));
    assert_eq!(surface.entry_y(2), surface.pad_y(2));
    assert_eq!(surface.at(17.0, 27.0), surface.pad_y(0));
    let graded = surface.graded();
    assert_eq!(
        graded[13 * cols + 8] as f64,
        js::round(surface.pad_y(0) * 100.0)
    );
}

fn slope_land(rise: f64) -> Land {
    let mut slope = blank_land(120.0, 60.0, "follow");
    let cols = slope.cols as usize;
    for j in 0..slope.rows as usize {
        for i in 0..cols {
            slope.h[j * cols + i] = js::round(rise * i as f64 * LAND_CELL * 100.0) as i16;
        }
    }
    slope
}
fn lot(
    x: f64,
    z: f64,
    w: f64,
    d: f64,
    entry: Option<(usize, f64)>,
    front: Option<[f64; 2]>,
) -> SurfacePlot {
    SurfacePlot {
        x,
        z,
        w,
        d,
        entry: entry.map(|(road, s)| Entry { road, s }),
        front,
    }
}

#[test]
fn a_clone_is_solved_the_same_a_copy_solved_on_other_land_is_not() {
    let street = [line(
        [0.0, 20.0],
        [119.0, 20.0],
        7.0,
        RoadKind::Street,
        [RoadEnd::Out, RoadEnd::Out],
        None,
    )];
    let lots = vec![lot(
        20.0,
        0.0,
        20.0,
        16.0,
        Some((0, 30.0)),
        Some([20.0, 40.0]),
    )];
    let s = BuiltSurface::new(slope_land(0.08), &street, lots.clone(), Vec::new(), 0.4);
    assert!(s.clone().solved_same(&s));
    assert!(
        BuiltSurface::new(slope_land(0.08), &street, lots.clone(), Vec::new(), 0.4).solved_same(&s)
    );
    let other = BuiltSurface::new(slope_land(0.06), &street, lots, Vec::new(), 0.4);
    assert!(!other.solved_same(&s));
}

#[test]
fn lots_side_by_side_on_a_steep_street_step_no_more_than_pad_step() {
    let street = [line(
        [0.0, 20.0],
        [119.0, 20.0],
        7.0,
        RoadKind::Street,
        [RoadEnd::Out, RoadEnd::Out],
        None,
    )];
    let lots = vec![
        lot(20.0, 0.0, 20.0, 16.0, Some((0, 30.0)), Some([20.0, 40.0])),
        lot(40.0, 0.0, 20.0, 16.0, Some((0, 50.0)), Some([40.0, 60.0])),
    ];
    let both = BuiltSurface::new(slope_land(0.08), &street, lots, Vec::new(), 0.4);
    assert!((both.entry_y(1) - both.entry_y(0)).abs() > RETAIN_MAX);
    assert!((both.pad_y(1) - both.pad_y(0)).abs() <= PAD_STEP + 1e-9);
    for i in [0, 1] {
        assert!((both.pad_y(i) - both.entry_y(i)).abs() <= ENTRY_MAX + 1e-9);
    }
}

#[test]
fn lots_that_touch_step_no_more_than_pad_step_a_lot_apart_is_held_by_none() {
    let slope = slope_land(0.04);
    let (a, b, apart) = (
        lot(10.0, 10.0, 15.0, 15.0, None, None),
        lot(25.0, 10.0, 15.0, 15.0, None, None),
        lot(80.0, 10.0, 15.0, 15.0, None, None),
    );
    let s = BuiltSurface::new(slope.clone(), &[], vec![a, b, apart], Vec::new(), 0.4);
    let step = s.pad_y(1) - s.pad_y(0);
    assert!(step > PAD_STEP - 1e-9);
    assert!(step <= PAD_STEP + 1e-9);
    assert!(s.pad_y(0) >= 0.72 - 1e-9);
    assert!(s.pad_y(1) <= 1.28 + 1e-9);
    assert!(close(s.pad_y(2), 0.04 * 88.0, 6));
    assert_eq!(
        BuiltSurface::new(slope, &[], vec![b, apart], Vec::new(), 0.4).pad_y(1),
        s.pad_y(2)
    );
}

#[test]
fn the_bridge_clears_its_water() {
    let (roads, paths) = (test_roads(), test_paths());
    let land = make_land();
    let surface = built_surface_of(&world(&roads, &paths), land.clone());
    let (s, y) = surface.profile(0);
    let mut over = 0;
    for k in 0..s.len() {
        let sk = s[k] as f64;
        if sk < CHANNEL[0] || sk > CHANNEL[1] {
            continue;
        }
        over += 1;
        assert!(y[k] as f64 >= WATER + BRIDGE_CLEAR - 1e-4);
    }
    assert!(over > 4);
    assert!(surface.road_y(0, 77.0) >= WATER + BRIDGE_CLEAR + 0.22 - 1e-3);
    let k = 20 * land.cols as usize + 38;
    assert_eq!(surface.conformed[k] as f64, land.h[k] as f64 / 100.0);
}

#[test]
fn the_land_is_graded_between_the_cones_under_a_road_a_little_below_it() {
    let (roads, paths) = (test_roads(), test_paths());
    let surface = built_surface_of(&world(&roads, &paths), make_land());
    let cols = surface.cols;
    let bank = 0.4;
    assert!(close(
        surface.conformed[20 * cols + 10] as f64,
        surface.road_y(0, 20.0) - ROAD_SINK,
        4
    ));
    let mut x = 10.0;
    while x <= 25.0 {
        let behind = surface.conformed[9 * cols + (x / LAND_CELL) as usize] as f64;
        assert!((behind - surface.pad_y(0)).abs() <= RETAIN_MAX + 1e-4);
        x += LAND_CELL;
    }
    let mut z = 46.0;
    while z <= 56.0 {
        let at = surface.conformed[(z / LAND_CELL) as usize * cols + 60] as f64;
        assert!((at - surface.road_y(0, 120.0)).abs() <= bank * (z - 40.0) + 1e-3);
        z += LAND_CELL;
    }
}

#[test]
fn the_land_drawn_between_its_samples_stays_under_a_roads_edges() {
    let (roads, paths) = (test_roads(), test_paths());
    let surface = built_surface_of(&world(&roads, &paths), make_land());
    let near_lot = |x: f64, z: f64| {
        PLOTS.iter().any(|p| {
            x > p[0] - LAND_CELL
                && x < p[0] + p[2] + LAND_CELL
                && z > p[1] - LAND_CELL
                && z < p[1] + p[3] + LAND_CELL
        })
    };
    let (mut worst, mut checked) = (f64::NEG_INFINITY, 0);
    for (road, r) in roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let ls = lengths(&r.points);
        let decks = bridge_spans(r);
        let mut s = 0.0;
        while s <= *ls.last().unwrap() {
            if !decks.iter().any(|&[a, b]| s >= a - 2.0 && s <= b + 2.0) {
                let at = point_at(&r.points, s, &ls);
                for side in [-1.0, 1.0] {
                    let o = side * (r.width / 2.0 - 0.25);
                    let (x, z) = (at.p[0] - at.t[1] * o, at.p[1] + at.t[0] * o);
                    if x < 0.0
                        || z < 0.0
                        || x > W - LAND_CELL
                        || z > D - LAND_CELL
                        || near_lot(x, z)
                        || surface.road_at(x, z).map(|r| r.0) != Some(road)
                    {
                        continue;
                    }
                    worst = worst.max(surface.land_at(x, z) - surface.at(x, z));
                    checked += 1;
                }
            }
            s += 0.5;
        }
    }
    assert!(checked > 500);
    assert!(worst <= 0.005);
}

#[test]
fn at_has_no_jump_along_a_road() {
    let (roads, paths) = (test_roads(), test_paths());
    let surface = built_surface_of(&world(&roads, &paths), make_land());
    for r in &roads {
        if r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let ls = lengths(&r.points);
        let mut last: Option<f64> = None;
        let mut s = 0.0;
        while s <= *ls.last().unwrap() {
            let p = point_at(&r.points, s, &ls).p;
            let y = surface.at(p[0], p[1]);
            if let Some(l) = last {
                assert!((y - l).abs() <= grade(r.kind.unwrap()) * 0.25 + 0.01);
            }
            last = Some(y);
            s += 0.25;
        }
    }
}

#[test]
fn update_after_an_edit_is_the_surface_made_afresh_its_chunks_moved_on() {
    let (roads, paths) = (test_roads(), test_paths());
    let w = world(&roads, &paths);
    let mut before = built_surface_of(&w, make_land());
    let lane = heights(before.profile(1).1);
    let rect = LandRect {
        i0: 10.0,
        j0: 25.0,
        i1: 30.0,
        j1: 45.0,
    };
    let cols = before.cols;
    for j in 25..45 {
        for i in 10..30 {
            before.land.h[j * cols + i] += 400;
        }
    }
    let change = before.update(&rect);
    let fresh = built_surface_of(&w, before.land.clone());
    assert_eq!(before.conformed, fresh.conformed);
    for i in 0..roads.len() {
        assert_eq!(before.profile(i).1, fresh.profile(i).1);
    }
    for i in 0..PLOTS.len() {
        assert_eq!(before.pad_y(i), fresh.pad_y(i));
    }
    assert_eq!(before.graded(), fresh.graded());
    assert!(change.roads.contains(&1));
    let climbed = heights(before.profile(1).1)
        .iter()
        .zip(&lane)
        .map(|(y, l)| y - l)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(climbed > 0.2);
    assert!(change.plots.contains(&1));
    assert!(change.rect.is_some());
    assert_eq!(before.version(chunk_at(30.0, 80.0)), 1);
    assert_eq!(fresh.version(chunk_at(30.0, 80.0)), 0);
    let again = before.update(&rect);
    assert_eq!(
        again,
        SurfaceChange {
            roads: vec![],
            plots: vec![],
            rect: None
        }
    );
    assert_eq!(before.version(chunk_at(30.0, 80.0)), 1);
}

#[test]
fn a_roads_list_of_bridges_is_solved_as_its_own_bridge_is_the_old_one_read_as_one() {
    let (roads, paths) = (test_roads(), test_paths());
    let surface = built_surface_of(&world(&roads, &paths), make_land());
    let mut listed = roads.clone();
    listed[0].bridges = Some(vec![listed[0].bridge.take().unwrap()]);
    let other = built_surface_of(&world(&listed, &paths), make_land());
    assert_eq!(other.profile(0).1, surface.profile(0).1);
    assert_eq!(other.conformed, surface.conformed);
    let mut two = roads[0].clone();
    two.bridges = Some(vec![[100.0, 110.0], [10.0, 5.0]]);
    assert_eq!(
        bridge_spans(&two),
        vec![[5.0, 10.0], [66.0, 88.0], [100.0, 110.0]]
    );
    let mut past = roads[0].clone();
    past.bridge = None;
    past.bridges = Some(vec![[120.0, 200.0]]);
    assert_eq!(bridge_spans(&past), vec![[120.0, 130.0]]);
}

#[test]
fn the_land_raised_under_a_street_is_settled_within_a_cut_of_it_and_a_retaining_edge_of_a_lot() {
    let (roads, paths) = (test_roads(), test_paths());
    let w = world(&roads, &paths);
    let mut s = built_surface_of(&w, make_land());
    let cols = s.cols;
    let rect = LandRect {
        i0: 5.0,
        j0: 12.0,
        i1: 20.0,
        j1: 24.0,
    };
    for j in 12..24 {
        for i in 5..20 {
            s.land.h[j * cols + i] += 1200;
        }
    }
    let before = s.land.h.clone();
    let (more, change) = s.settle_cuts(&rect, SETTLE_PASSES, None);
    assert!(more.is_some());
    assert!(change.roads.contains(&0));
    let edited = s.land.clone();
    let fresh = built_surface_of(&w, edited.clone());
    let mut worst: f64 = 0.0;
    for j in 8..28 {
        for i in 1..24 {
            let k = j * cols + i;
            let off = if wet(&edited, k) {
                0.0
            } else {
                (edited.h[k] as f64 / 100.0 - fresh.conformed[k] as f64).abs()
            };
            worst = worst.max(off);
        }
    }
    assert!(worst <= CUT_MAX + 0.02);
    let far = 20 * cols + 70;
    assert_eq!(edited.h[far], before[far]);
}

#[test]
fn a_surface_made_directly_is_the_one_a_world_gives() {
    let (roads, paths) = (test_roads(), test_paths());
    let w = world(&roads, &paths);
    let direct = BuiltSurface::new(make_land(), &roads, surface_plots(&w), Vec::new(), 0.4);
    assert_eq!(
        direct.conformed,
        built_surface_of(&w, make_land()).conformed
    );
}

#[test]
fn the_land_under_a_decks_dry_reach_lies_under_its_stone() {
    let mut land = blank_land(W, D, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let x = i as f64 * LAND_CELL;
            let k = j * cols + i;
            if (58.0..=72.0).contains(&x) {
                (land.h[k], land.wl[k]) = (-150, 0);
            } else {
                land.h[k] = if x < 40.0 { 400 } else { 40 };
            }
        }
    }
    let deck = [46.0, 74.0];
    let street = [line(
        [0.0, 60.0],
        [140.0, 60.0],
        7.0,
        RoadKind::Country,
        [RoadEnd::Out, RoadEnd::Out],
        Some(deck),
    )];
    let w = SurfaceWorld {
        plots: vec![],
        roads: &street,
        paths: &[],
        facing: None,
        slope: Some(0.4),
        junctions: &[],
    };
    let surface = built_surface_of(&w, land);
    let mut checked = 0;
    let mut i = (deck[0] / LAND_CELL).ceil() as usize + 1;
    while i as f64 * LAND_CELL <= 58.0 - 4.0 {
        let mut j = ((60.0 - 5.5) / LAND_CELL).ceil() as usize;
        while j as f64 * LAND_CELL <= 60.0 + 5.5 {
            assert!(
                (surface.conformed[j * cols + i] as f64)
                    < surface.road_y(0, i as f64 * LAND_CELL) - 0.6
            );
            checked += 1;
            j += 1;
        }
        i += 1;
    }
    assert!(checked > 10);
}

fn off_grain(rise_x: f64, rise_z: f64) -> Land {
    let mut l = blank_land(60.0, 60.0, "follow");
    let cols = l.cols as usize;
    for j in 0..l.rows as usize {
        for i in 0..cols {
            l.h[j * cols + i] =
                js::round((rise_x * i as f64 + rise_z * j as f64) * LAND_CELL * 100.0) as i16;
        }
    }
    l
}
const LOT: [f64; 4] = [11.0, 17.0, 9.0, 19.0];

#[test]
fn the_land_drawn_just_outside_a_lots_edges_meets_its_pad() {
    let gentle = off_grain(0.01, 0.02);
    let s = BuiltSurface::new(
        gentle.clone(),
        &[],
        vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)],
        Vec::new(),
        0.75,
    );
    let pad = s.pad_y(0);
    let out = 0.01;
    let mut t = 0.0;
    while t <= 1.0 {
        let (x, z) = (LOT[0] + LOT[2] * t, LOT[1] + LOT[3] * t);
        assert!((s.land_at(x, LOT[1] - out) - pad).abs() < 0.01);
        assert!((s.land_at(x, LOT[1] + LOT[3] + out) - pad).abs() < 0.01);
        assert!((s.land_at(LOT[0] - out, z) - pad).abs() < 0.01);
        assert!((s.land_at(LOT[0] + LOT[2] + out, z) - pad).abs() < 0.01);
        t += 0.125;
    }
    assert!((height_at(&gentle, 15.0, LOT[1] - out) - pad).abs() > 0.15);
}

#[test]
fn a_cell_further_out_the_land_as_it_lies_stored_and_solved_again_the_same() {
    let gentle = off_grain(0.01, 0.02);
    let the_lot = || vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)];
    let s = BuiltSurface::new(gentle.clone(), &[], the_lot(), Vec::new(), 0.75);
    let cols = gentle.cols as usize;
    assert!(close(
        s.conformed[6 * cols + 7] as f64,
        gentle.h[6 * cols + 7] as f64 / 100.0,
        4
    ));
    let again = BuiltSurface::new(
        Land {
            h: s.graded(),
            ..gentle
        },
        &[],
        the_lot(),
        Vec::new(),
        0.75,
    );
    assert!(close(again.pad_y(0), s.pad_y(0), 2));
    for k in 0..again.conformed.len() {
        assert!((again.conformed[k] - s.conformed[k]).abs() < 0.006);
    }
}

#[test]
fn on_a_steep_slope_the_land_beside_a_lots_edge_meets_its_pad() {
    let steep = off_grain(0.0, 0.1);
    let s = BuiltSurface::new(
        steep.clone(),
        &[],
        vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)],
        Vec::new(),
        0.75,
    );
    let k = 8 * steep.cols as usize + 7;
    let pad = s.pad_y(0);
    assert!((s.conformed[k] as f64 - pad).abs() < 0.01);
    for n in 1..=6 {
        let t = n as f64 / 7.0;
        for (x, z) in [
            (LOT[0] + LOT[2] * t, LOT[1] - 0.01),
            (LOT[0] + LOT[2] * t, LOT[1] + LOT[3] + 0.01),
            (LOT[0] - 0.01, LOT[1] + LOT[3] * t),
            (LOT[0] + LOT[2] + 0.01, LOT[1] + LOT[3] * t),
        ] {
            assert!((s.land_at(x, z) - pad).abs() < 0.01);
        }
    }
}

// ---- profile_of ----

fn profile_land(pond: bool) -> Land {
    let mut land = blank_land(400.0, 200.0, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let k = j * cols + i;
            if pond && (180.0..=220.0).contains(&x) {
                land.wl[k] = 0;
                land.h[k] = -200;
                continue;
            }
            let ridge = 30.0 * (-((x - 300.0) / 25.0).powi(2)).exp();
            land.h[k] = js::round(
                (6.0 * (x / 30.0).sin() + 0.04 * x + 1.5 * (z / 11.0).sin() + ridge) * 100.0,
            ) as i16;
        }
    }
    land
}
fn bend(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let n = 1.0_f64.max(js::round(
        ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt() / 5.0,
    )) as usize;
    (0..=n)
        .map(|k| {
            let f = k as f64 / n as f64;
            [
                a[0] + (b[0] - a[0]) * f,
                a[1] + (b[1] - a[1]) * f + 6.0 * (f * std::f64::consts::PI).sin(),
            ]
        })
        .collect()
}
fn most(cut: &[f64]) -> f64 {
    cut.iter().fold(f64::NEG_INFINITY, |m, c| m.max(c.abs()))
}

#[test]
fn a_road_on_its_own_as_the_surface_solves_it() {
    let land = profile_land(false);
    let points = bend([10.0, 100.0], [250.0, 120.0]);
    for kind in [RoadKind::Street, RoadKind::Lane, RoadKind::Country] {
        let p = profile_of(&points, kind, &land, (None, None));
        let mut road = line(
            [0.0, 0.0],
            [1.0, 0.0],
            7.0,
            kind,
            [RoadEnd::Dead, RoadEnd::Dead],
            None,
        );
        road.points = points.clone();
        let roads = [road];
        let solved = BuiltSurface::new(land.clone(), &roads, vec![], vec![], 0.5);
        let (s, y) = solved.profile(0);
        assert_eq!(p.s.len(), s.len());
        for i in 0..s.len() {
            assert!(close(p.s[i], s[i] as f64, 4));
            assert!((p.y[i] - y[i] as f64).abs() < 0.01);
        }
    }
}

#[test]
fn within_its_grade_its_samples_where_they_stand_its_cut_against_the_land() {
    let land = profile_land(false);
    let p = profile_of(
        &bend([10.0, 100.0], [250.0, 120.0]),
        RoadKind::Street,
        &land,
        (None, None),
    );
    for i in 0..p.s.len() - 1 {
        assert!(
            (p.y[i + 1] - p.y[i]).abs() / (p.s[i + 1] - p.s[i]) <= grade(RoadKind::Street) + 1e-3
        );
    }
    assert!(close(p.x[0], 10.0, 4));
    assert!(close(*p.z.last().unwrap(), 120.0, 4));
    for i in 0..p.s.len() {
        assert!(close(
            p.cut[i],
            p.y[i] - height_at(&land, p.x[i], p.z[i]),
            4
        ));
    }
}

#[test]
fn held_at_its_ends_where_it_joins_a_road() {
    let land = profile_land(false);
    let points = bend([10.0, 100.0], [250.0, 120.0]);
    let free = profile_of(&points, RoadKind::Street, &land, (None, None));
    let (a, b) = (free.y[0] + 1.5, free.y[free.y.len() - 1] - 1.0);
    let p = profile_of(&points, RoadKind::Street, &land, (Some(a), Some(b)));
    assert!(close(p.y[0], a, 4));
    assert!(close(p.y[p.y.len() - 1], b, 4));
    for i in 0..p.s.len() - 1 {
        assert!(
            (p.y[i + 1] - p.y[i]).abs() / (p.s[i + 1] - p.s[i]) <= grade(RoadKind::Street) + 1e-3
        );
    }
}

#[test]
fn over_a_ridge_too_steep_for_a_street_cut_past_cut_max_a_country_road_less() {
    let land = profile_land(false);
    let over = bend([240.0, 60.0], [360.0, 60.0]);
    let street = profile_of(&over, RoadKind::Street, &land, (None, None));
    let country = profile_of(&over, RoadKind::Country, &land, (None, None));
    assert!(most(&street.cut) > CUT_MAX);
    assert!(most(&country.cut) < most(&street.cut));
    let flat = profile_of(
        &bend([20.0, 60.0], [140.0, 60.0]),
        RoadKind::Street,
        &land,
        (None, None),
    );
    assert!(most(&flat.cut) < CUT_MAX);
}

#[test]
fn a_trail_lies_on_the_land_over_water_nothing_is_cut() {
    let land = profile_land(false);
    let trail = profile_of(
        &bend([10.0, 100.0], [250.0, 120.0]),
        RoadKind::Trail,
        &land,
        (None, None),
    );
    for i in 0..trail.s.len() {
        assert!(close(
            trail.y[i],
            height_at(&land, trail.x[i], trail.z[i]),
            4
        ));
        assert_eq!(trail.cut[i], 0.0);
    }
    let wet = profile_land(true);
    let across = profile_of(
        &bend([100.0, 150.0], [300.0, 150.0]),
        RoadKind::Country,
        &wet,
        (None, None),
    );
    let in_pond: Vec<usize> = (0..across.x.len())
        .filter(|&i| across.x[i] > 180.0 + LAND_CELL && across.x[i] < 220.0 - LAND_CELL)
        .collect();
    assert!(in_pond.len() > 5);
    for i in in_pond {
        assert_eq!(across.cut[i], 0.0);
    }
}

#[test]
fn cheap_enough_for_every_pointer_move() {
    let land = profile_land(false);
    let long = bend([5.0, 20.0], [395.0, 180.0]);
    let t0 = std::time::Instant::now();
    for _ in 0..20 {
        profile_of(&long, RoadKind::Street, &land, (None, None));
    }
    // (5 ms each in release; a debug build is slower, so 4 times that here.)
    assert!(t0.elapsed().as_secs_f64() * 1000.0 / 20.0 < 20.0);
}

// ---- the goldens ----

pub(crate) fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap(),
        Value::String(s) if s == "NaN" => f64::NAN,
        Value::String(s) if s == "Infinity" => f64::INFINITY,
        Value::String(s) if s == "-Infinity" => f64::NEG_INFINITY,
        Value::Null => f64::NAN,
        _ => panic!("not a number: {v}"),
    }
}
pub(crate) fn nums(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(num).collect()
}
pub(crate) fn same(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}
/// [`same_all`] against a golden's list, which `BLESS=1` re-records instead (`crate::bless`).
pub(crate) fn same_nums(what: &str, got: &[f64], want: &Value) {
    if !crate::bless::note(want, &serde_json::json!(got)) {
        same_all(what, got, &nums(want));
    }
}
pub(crate) fn same_all(what: &str, got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(same(*g, *w), "{what}[{k}]: {g} != {w}");
    }
}
pub(crate) fn land_of(v: &Value) -> Land {
    let mut land = blank_land(
        num(&v["cols"]) * LAND_CELL,
        num(&v["rows"]) * LAND_CELL,
        "follow",
    );
    land.h = nums(&v["h"]).iter().map(|&h| h as i16).collect();
    land.wl = nums(&v["wl"]).iter().map(|&h| h as i16).collect();
    land
}
fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap()
}
pub(crate) fn golden() -> &'static Value {
    crate::bless::file("surface.json", include_str!("../../goldens/surface.json"))
}
fn plots_of(v: &Value) -> Vec<SurfacePlot> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| SurfacePlot {
            x: num(&p["x"]),
            z: num(&p["z"]),
            w: num(&p["w"]),
            d: num(&p["d"]),
            entry: p.get("entry").filter(|e| !e.is_null()).map(|e| Entry {
                road: num(&e["road"]) as usize,
                s: num(&e["s"]),
            }),
            front: p.get("front").map(|f| [num(&f[0]), num(&f[1])]),
        })
        .collect()
}
fn check_plots(what: &str, got: &[SurfacePlot], want: &Value) {
    let got: Vec<Value> = got
        .iter()
        .map(|p| {
            let entry = p
                .entry
                .as_ref()
                .map(|e| json!({ "road": e.road, "s": e.s }));
            json!({ "x": p.x, "z": p.z, "w": p.w, "d": p.d, "entry": entry, "front": p.front })
        })
        .collect();
    bless::check(what, json!(got), want);
}

/// Everything the golden's `dump` holds, against the surface.
fn check(what: &str, s: &BuiltSurface, want: &Value) {
    let f = |v: &[f32]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    same_nums(
        &format!("{what}.conformed"),
        &f(&s.conformed),
        &want["conformed"],
    );
    same_nums(
        &format!("{what}.graded"),
        &s.graded().iter().map(|&h| h as f64).collect::<Vec<_>>(),
        &want["graded"],
    );
    for (i, p) in want["profiles"].as_array().unwrap().iter().enumerate() {
        let (gs, gy) = s.profile(i);
        same_nums(&format!("{what}.profiles[{i}].s"), &f(gs), &p["s"]);
        same_nums(&format!("{what}.profiles[{i}].y"), &f(gy), &p["y"]);
    }
    same_nums(
        &format!("{what}.pads"),
        &(0..s.plots.len()).map(|i| s.pad_y(i)).collect::<Vec<_>>(),
        &want["pads"],
    );
    same_nums(
        &format!("{what}.entries"),
        &(0..s.plots.len()).map(|i| s.entry_y(i)).collect::<Vec<_>>(),
        &want["entries"],
    );
    let junctions: Vec<Value> = s
        .junction_heights()
        .iter()
        .map(|j| {
            let arms: Vec<Value> = j
                .arms
                .iter()
                .map(|a| json!({ "road": a.road, "from": a.from, "to": a.to }))
                .collect();
            json!({ "x": j.x, "z": j.z, "y": j.y, "arms": arms })
        })
        .collect();
    bless::check(
        &format!("{what}.junctions"),
        json!(junctions),
        &want["junctions"],
    );
    let overpasses: Vec<Value> = s
        .overpasses()
        .iter()
        .map(|o| {
            json!({ "over": o.over, "s": o.s, "under": o.under, "sUnder": o.s_under, "x": o.x, "z": o.z,
                "yOver": o.y_over, "yUnder": o.y_under })
        })
        .collect();
    bless::check(
        &format!("{what}.overpasses"),
        json!(overpasses),
        &want["overpasses"],
    );
    bless::check(
        &format!("{what}.roadsSig"),
        json!(s.roads_sig()),
        &want["roadsSig"],
    );
    let sigs: Vec<f64> = [0.0, 64.0, 128.0]
        .iter()
        .flat_map(|&x| [0.0, 64.0].map(|z| s.chunk_sig(chunk_at(x, z)) as f64))
        .collect();
    same_nums(&format!("{what}.chunkSigs"), &sigs, &want["chunkSigs"]);
}

fn check_probes(what: &str, s: &BuiltSurface, want: &Value, w: f64, d: f64) {
    for (k, p) in want["probes"].as_array().unwrap().iter().enumerate() {
        let (x, z) = (
            ((k as f64 * 37.3) % w) + 0.25,
            ((k as f64 * 23.9) % d) + 0.5,
        );
        let road = s
            .road_at(x, z)
            .map(|(road, s)| json!({ "road": road, "s": s }));
        let got = json!([
            s.at(x, z),
            s.land_at(x, z),
            s.ground_under(x, z),
            s.pad_at(x, z),
            road
        ]);
        bless::check(&format!("{what}.probes[{k}]"), got, p);
    }
}

fn world_of<'a>(
    v: &Value,
    roads: &'a [RoadPlan],
    paths: &'a [PathRect],
    junctions: &'a [JunctionInfo],
) -> SurfaceWorld<'a> {
    SurfaceWorld {
        plots: v["plots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p["x"]), num(&p["z"]), num(&p["w"]), num(&p["d"])])
            .collect(),
        roads,
        paths,
        facing: None,
        slope: v["meta"]["world"]["landscape"]["slope"].as_f64(),
        junctions,
    }
}

#[test]
fn surfaces_match_the_goldens() {
    let g = golden();
    // The test world, an edit, a settle.
    let t = &g["test"];
    let roads: Vec<RoadPlan> = from(&t["world"]["meta"]["roads"]);
    let paths: Vec<PathRect> = from(&t["world"]["meta"]["paths"]);
    let facing = nums(&t["world"]["meta"]["facing"]);
    let mut w = world_of(&t["world"], &roads, &paths, &[]);
    w.facing = Some(&facing);
    check_plots("test.surfacePlots", &surface_plots(&w), &t["surfacePlots"]);
    let mut s = built_surface_of(&w, land_of(&t["land"]));
    check("test", &s, t);
    check_probes("test", &s, t, W, D);
    let rect = LandRect {
        i0: 10.0,
        j0: 25.0,
        i1: 30.0,
        j1: 45.0,
    };
    let cols = s.cols;
    for j in 25..45 {
        for i in 10..30 {
            s.land.h[j * cols + i] += 400;
        }
    }
    let change = s.update(&rect);
    let u = &g["update"];
    let rect = |r: &LandRect| json!({ "i0": r.i0, "j0": r.j0, "i1": r.i1, "j1": r.j1 });
    let changed = |c: &SurfaceChange| json!({ "roads": c.roads, "plots": c.plots, "rect": c.rect.as_ref().map(rect) });
    bless::check("update.change", changed(&change), &u["change"]);
    let versions: Vec<f64> = [
        chunk_at(30.0, 80.0),
        chunk_at(0.0, 0.0),
        chunk_at(64.0, 0.0),
    ]
    .iter()
    .map(|&c| s.version(c) as f64)
    .collect();
    same_nums("update.versions", &versions, &u["versions"]);
    bless::check("update.moves", json!(s.moves()), &u["moves"]);
    check("update", &s, u);
    check_probes("update", &s, u, W, D);
    let mut hilly = built_surface_of(&w, land_of(&t["land"]));
    for j in 12..24 {
        for i in 5..20 {
            hilly.land.h[j * cols + i] += 1200;
        }
    }
    let (more, change) = hilly.settle_cuts(
        &LandRect {
            i0: 5.0,
            j0: 12.0,
            i1: 20.0,
            j1: 24.0,
        },
        SETTLE_PASSES,
        None,
    );
    let st = &g["settle"];
    bless::check(
        "settle.settled.rect",
        json!(more.as_ref().map(rect)),
        &st["settled"]["rect"],
    );
    bless::check(
        "settle.settled.change",
        changed(&change),
        &st["settled"]["change"],
    );
    same_nums(
        "settle.h",
        &hilly.land.h.iter().map(|&h| h as f64).collect::<Vec<_>>(),
        &st["h"],
    );
    check("settle", &hilly, st);

    // The small cases.
    let ss = &g["steepStreet"];
    let street: Vec<RoadPlan> = from(&ss["roads"]);
    let s = BuiltSurface::new(
        land_of(&ss["land"]),
        &street,
        plots_of(&ss["lots"]),
        vec![],
        0.4,
    );
    check("steepStreet", &s, ss);
    check_probes("steepStreet", &s, ss, 120.0, 60.0);
    let tc = &g["touching"];
    let s = BuiltSurface::new(
        land_of(&tc["land"]),
        &[],
        plots_of(&tc["lots"]),
        vec![],
        0.4,
    );
    check("touching", &s, tc);
    let dk = &g["deck"];
    let roads: Vec<RoadPlan> = from(&dk["world"]["meta"]["roads"]);
    let s = built_surface_of(
        &world_of(&dk["world"], &roads, &[], &[]),
        land_of(&dk["land"]),
    );
    check("deck", &s, dk);
    check_probes("deck", &s, dk, W, D);
    for (n, og) in g["offGrain"].as_array().unwrap().iter().enumerate() {
        let s = BuiltSurface::new(
            land_of(&og["land"]),
            &[],
            plots_of(&og["lots"]),
            vec![],
            0.75,
        );
        check(&format!("offGrain[{n}]"), &s, og);
        check_probes(&format!("offGrain[{n}]"), &s, og, 60.0, 60.0);
    }

    // The big world: motorway pair, overpass, ramp, towns apart, ring, junctions.
    let b = &g["big"];
    let roads: Vec<RoadPlan> = from(&b["world"]["meta"]["roads"]);
    let paths: Vec<PathRect> = from(&b["world"]["meta"]["paths"]);
    let facing = nums(&b["world"]["meta"]["facing"]);
    let junctions: Vec<JunctionInfo> = from(&b["world"]["junctions"]);
    let mut w = world_of(&b["world"], &roads, &paths, &junctions);
    w.facing = Some(&facing);
    check_plots("big.surfacePlots", &surface_plots(&w), &b["surfacePlots"]);
    let s = built_surface_of(&w, land_of(&b["land"]));
    check("big", &s, b);
    check_probes("big", &s, b, 400.0, 320.0);
    w.facing = None;
    check_plots("bigFronts", &surface_plots(&w), &g["bigFronts"]);
    bless::done();
}

#[test]
fn profiles_match_the_goldens() {
    let g = golden();
    let p = &g["profiles"];
    let land = land_of(&p["land"]);
    for (n, c) in p["cases"].as_array().unwrap().iter().enumerate() {
        let points: Vec<[f64; 2]> = from(&c["points"]);
        let kind: RoadKind = from(&c["kind"]);
        let ends = (c["ends"]["start"].as_f64(), c["ends"]["end"].as_f64());
        let got = profile_of(&points, kind, &land, ends);
        for key in ["s", "x", "z", "y", "cut"] {
            let v = match key {
                "s" => &got.s,
                "x" => &got.x,
                "z" => &got.z,
                "y" => &got.y,
                _ => &got.cut,
            };
            same_nums(&format!("profiles[{n}].{key}"), v, &c["out"][key]);
        }
    }
    bless::done();
}

#[test]
fn profile_child_samples_a_line_every_profile_step_and_reads_heights_along_it() {
    let mut p = profile::sample_line(&[[0.0, 0.0], [10.0, 0.0]], &[0.0, 10.0], 0.1);
    assert_eq!(p.s.len(), 6);
    assert_eq!(p.x[5], 10.0);
    p.y = (0..6).map(|i| i as f32).collect();
    assert!(close(profile::profile_y(&p, 5.0), 2.5, 6));
    assert_eq!(profile::profile_y(&p, 99.0), 5.0);
}

#[test]
fn curved_narrow_roads_and_adjoining_raised_plots_stay_above_graded_land() {
    let curve: Vec<[f64; 2]> = (0..=24)
        .map(|k| {
            let a = (k as f64 / 24.0) * std::f64::consts::FRAC_PI_2;
            [30.0 + a.cos() * 24.0, 30.0 + a.sin() * 24.0]
        })
        .collect();
    let mut r = line(
        [0.0, 0.0],
        [10.0, 0.0],
        3.3,
        RoadKind::Lane,
        [RoadEnd::Out, RoadEnd::Out],
        None,
    );
    r.points = curve.clone();
    let roads = vec![r];
    let mut land = blank_land(96.0, 96.0, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            land.h[j * cols + i] = js::round((10.0 + 0.08 * x + 0.04 * z) * 100.0) as i16;
        }
    }
    let w = SurfaceWorld {
        plots: vec![[52.0, 28.0, 16.0, 16.0]],
        roads: &roads,
        paths: &[],
        facing: None,
        slope: Some(0.4),
        junctions: &[],
    };
    let surface = built_surface_of(&w, land);
    let ls = lengths(&curve);
    let mut s = 0.0;
    while s <= *ls.last().unwrap() {
        let at = point_at(&curve, s, &ls);
        let ry = surface.road_y(0, s);
        for off in [-1.55, 0.0, 1.55] {
            let (x, z) = (at.p[0] - at.t[1] * off, at.p[1] + at.t[0] * off);
            let lh = surface.land_at(x, z);
            assert!(
                lh <= ry + 0.005,
                "terrain {lh} pokes above road {ry} at ({x:.2}, {z:.2}) s={s:.2}"
            );
        }
        s += 0.5;
    }
}
