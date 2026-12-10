//! The land brushes' cases that need the editor (those on the brushes alone are in `land_brush.rs`).
use super::*;
use crate::land::{blank_land, flow_of, height_at, wet_at};
use crate::land_brush::{POINT, settle_water};
use client_base::noise::fbm;
use client_base::protocol_town::RoadEnd;

const PRICES: LandPrices = LandPrices {
    earth: 3.0,
    mountain: 0.02,
    water: 2.0,
    woods: 6.0,
    meadow: 1.0,
    fields: 2.0,
    clear: 1.5,
};
const FREE: fn(f64, f64) -> f64 = |_, _| 1.0;

fn land_of(size: f64, fill: impl Fn(f64, f64) -> f64) -> Land {
    let mut land = blank_land(size, size, "drawn");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            land.h[j * cols + i] =
                js::round(fill(i as f64 * LAND_CELL, j as f64 * LAND_CELL) * 100.0) as i16;
        }
    }
    land
}
fn flat(size: f64) -> Land {
    land_of(size, |_, _| 0.0)
}
fn editor(land: Land) -> LandEditor {
    LandEditor::new(land, Box::new(FREE), LandEditorOptions::default())
}
#[derive(Clone, PartialEq, Debug)]
struct Bytes(Vec<i16>, Vec<i16>, Vec<u8>);
fn bytes(land: &Land) -> Bytes {
    Bytes(land.h.clone(), land.wl.clone(), land.cover.clone())
}
fn at(land: &Land, x: f64, z: f64) -> usize {
    (js::round(z / LAND_CELL) * land.cols + js::round(x / LAND_CELL)) as usize
}
fn brush(tool: LandTool, radius: f64, strength: f64) -> Brush {
    Brush {
        tool,
        radius,
        strength,
        height: None,
    }
}
fn stroke(e: &mut LandEditor, b: Brush, points: &[[f64; 2]]) -> Option<u64> {
    e.begin(b, points[0][0], points[0][1]);
    for p in &points[1..] {
        e.move_to(p[0], p[1], 1.0 / 60.0);
    }
    e.end()
}
fn line(a: [f64; 2], b: [f64; 2], n: usize) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|k| {
            [
                a[0] + ((b[0] - a[0]) * k as f64) / n as f64,
                a[1] + ((b[1] - a[1]) * k as f64) / n as f64,
            ]
        })
        .collect()
}
fn hold(p: [f64; 2], seconds: f64) -> Vec<[f64; 2]> {
    vec![p; js::round(seconds * 60.0) as usize]
}
fn wet_k(land: &Land, k: usize) -> bool {
    let c = land.cols as usize;
    wet_at(land, (k % c) as f64, (k / c) as f64)
}
fn way(land: &Land, x: f64, z: f64) -> [f64; 2] {
    flow_of(land.flow.as_ref().unwrap()[at(land, x, z)]).unwrap()
}

// ---- shape tools ----

#[test]
fn raise_lifts_the_middle_most_and_leaves_the_land_past_the_radius_lower_takes_it_down() {
    let mut e = editor(flat(256.0));
    stroke(
        &mut e,
        brush(LandTool::Raise, 20.0, 0.5),
        &hold([128.0, 128.0], 1.0),
    );
    let l = &e.land;
    let middle = l.h[at(l, 128.0, 128.0)];
    assert!(middle > 300);
    assert!(l.h[at(l, 138.0, 128.0)] > 0);
    assert!(l.h[at(l, 138.0, 128.0)] < middle);
    assert_eq!(l.h[at(l, 150.0, 128.0)], 0);
    stroke(
        &mut e,
        brush(LandTool::Lower, 20.0, 0.5),
        &hold([128.0, 128.0], 2.0),
    );
    assert!(e.land.h[at(&e.land, 128.0, 128.0)] < -200);
}

#[test]
fn smooth_evens_rough_land_flatten_brings_it_to_the_height_at_the_press_level_takes_a_peak_down() {
    let spread = |land: &Land| {
        let (mut sum, mut sq, mut n) = (0.0, 0.0, 0.0);
        let mut z = 110.0;
        while z <= 146.0 {
            let mut x = 110.0;
            while x <= 146.0 {
                let v = land.h[at(land, x, z)] as f64;
                (sum, sq, n) = (sum + v, sq + v * v, n + 1.0);
                x += 2.0;
            }
            z += 2.0;
        }
        (sq / n - (sum / n) * (sum / n)).sqrt()
    };
    let mut rough = editor(land_of(256.0, |x, z| {
        fbm(x / 6.0, z / 6.0, 3.0, 3, 0.0) * 8.0
    }));
    let before = spread(&rough.land);
    stroke(
        &mut rough,
        brush(LandTool::Smooth, 30.0, 1.0),
        &hold([128.0, 128.0], 1.0),
    );
    assert!(spread(&rough.land) < before * 0.5);

    let mut slope = editor(land_of(256.0, |x, _| x / 20.0));
    let mut pts = vec![[128.0, 128.0]];
    pts.extend(line([128.0, 128.0], [140.0, 128.0], 20));
    pts.extend(hold([140.0, 128.0], 1.0));
    stroke(&mut slope, brush(LandTool::Flatten, 24.0, 1.0), &pts);
    for x in [124.0, 128.0, 134.0, 140.0] {
        assert!((slope.land.h[at(&slope.land, x, 128.0)] as i32 - 640).abs() <= 2);
    }

    let mut peak = editor(land_of(256.0, |x, z| {
        0.0_f64.max(20.0 - ((x - 128.0).powi(2) + (z - 128.0).powi(2)).sqrt() / 2.0)
    }));
    stroke(
        &mut peak,
        brush(LandTool::Level, 40.0, 1.0),
        &hold([128.0, 128.0], 2.0),
    );
    assert!(peak.land.h[at(&peak.land, 128.0, 128.0)] < 1400);
}

// ---- water tools ----

#[test]
fn a_lake_sits_level_at_the_ground_at_the_press_less_10_cm_its_bed_dug_a_bank_round_it() {
    let land = land_of(256.0, |x, _| 10.0 + x / 25.0);
    let press = js::round(height_at(&land, 128.0, 128.0) * 100.0) as i16;
    let mut e = editor(land);
    stroke(
        &mut e,
        brush(LandTool::Lake, 16.0, 0.5),
        &line([128.0, 128.0], [150.0, 128.0], 10),
    );
    let l = &e.land;
    let mut levels = HashSet::new();
    let mut wet = 0;
    for k in 0..l.h.len() {
        if l.wl[k] == NONE {
            continue;
        }
        levels.insert(l.wl[k]);
        assert!(l.wl[k] > l.h[k]);
        wet += 1;
    }
    assert_eq!(levels, HashSet::from([press - 10]));
    assert!(wet > 150);
    assert_eq!(l.wl[at(l, 128.0, 128.0)] - l.h[at(l, 128.0, 128.0)], 225);
    assert!(l.h[at(l, 128.0 - 18.0, 128.0)] > press - 10);
}

fn with_sea(mut land: Land) -> Land {
    for k in 0..land.h.len() {
        if land.h[k] < SEA_CM {
            land.wl[k] = SEA_CM;
        }
    }
    land
}

#[test]
fn a_lake_begun_on_the_sea_pushes_the_sea_inland() {
    let mut e = editor(with_sea(land_of(
        256.0,
        |x, _| if x < 60.0 { -2.0 } else { 0.5 },
    )));
    stroke(
        &mut e,
        brush(LandTool::Lake, 12.0, 0.5),
        &line([56.0, 128.0], [100.0, 128.0], 20),
    );
    assert!(wet_at(&e.land, 45.0, 64.0));
    assert_eq!(e.land.wl[at(&e.land, 90.0, 128.0)], SEA_CM);
}

#[test]
fn a_river_dragged_downhill_steps_down_with_the_land_and_takes_the_seas_level_where_it_meets_it() {
    let mut e = editor(with_sea(land_of(512.0, |x, _| {
        if x < 40.0 {
            -3.0
        } else {
            0.5 + (x - 40.0) / 30.0 + fbm(x / 20.0, 3.0, 5.0, 2, 0.0) * 2.0
        }
    })));
    let path = line([400.0, 256.0], [20.0, 260.0], 120);
    stroke(&mut e, brush(LandTool::River, 6.0, 0.4), &path);
    let mut last = i16::MAX;
    for &[x, z] in &path {
        let k = at(&e.land, x, z);
        assert!(wet_k(&e.land, k));
        assert!(e.land.wl[k] <= last);
        last = e.land.wl[k];
    }
    assert_eq!(last, SEA_CM);
    assert!(e.hint.is_none());
}

#[test]
fn a_river_dragged_uphill_is_made_all_the_way() {
    let up = land_of(512.0, |x, _| x / 10.0);
    let was = up.h.clone();
    let mut e = editor(up);
    stroke(
        &mut e,
        brush(LandTool::River, 6.0, 0.4),
        &line([100.0, 256.0], [300.0, 256.0], 80),
    );
    assert!(e.hint.is_none());
    let l = &e.land;
    let mut last = l.wl[at(l, 100.0, 256.0)];
    let mut x = 100.0;
    while x <= 300.0 {
        let k = at(l, x, 256.0);
        assert_ne!(l.wl[k], NONE, "{x}");
        assert!(l.wl[k] >= last);
        assert!(l.wl[k] - last <= 130);
        assert!(l.wl[k] <= was[k] - 40);
        last = l.wl[k];
        assert!(
            flow_of(l.flow.as_ref().unwrap()[k]).unwrap()[0] < -0.9,
            "{x}"
        );
        x += 2.0;
    }
    assert!(last > 2700);
}

#[test]
fn a_river_cuts_a_gorge_through_a_narrow_ridge_over_a_high_one_it_climbs_and_runs_down_both_sides()
{
    let level = |x: f64, land: &Land| land.wl[at(land, x, 256.0)];
    let mut low = editor(land_of(512.0, |x, _| {
        5.0 + 4.0 * 0.0_f64.max(1.0 - (x - 200.0).abs() / 12.0)
    }));
    stroke(
        &mut low,
        brush(LandTool::River, 6.0, 0.4),
        &line([60.0, 256.0], [340.0, 256.0], 100),
    );
    let mut x = 60.0;
    while x <= 340.0 {
        assert_eq!(level(x, &low.land), 460, "{x}");
        x += 2.0;
    }
    assert!(low.land.h[at(&low.land, 200.0, 256.0)] < 460);
    let mut high = editor(land_of(512.0, |x, _| {
        5.0 + 20.0 * 0.0_f64.max(1.0 - (x - 200.0).abs() / 30.0)
    }));
    stroke(
        &mut high,
        brush(LandTool::River, 6.0, 0.4),
        &line([60.0, 256.0], [340.0, 256.0], 100),
    );
    let mut x = 60.0;
    while x <= 340.0 {
        assert_ne!(level(x, &high.land), NONE, "{x}");
        x += 2.0;
    }
    assert!(level(200.0, &high.land) > 1500);
    let w = |x: f64| way(&high.land, x, 256.0)[0];
    for x in [180.0, 190.0] {
        assert!(w(x) < -0.9);
    }
    for x in [210.0, 220.0] {
        assert!(w(x) > 0.9);
    }
    assert!(w(100.0) < -0.9);
    assert!(w(300.0) > 0.9);
}

#[test]
fn a_river_cross_on_hilly_land_both_rivers_made_from_edge_to_edge() {
    let hills = land_of(512.0, |x, z| {
        20.0 + fbm(x / 90.0, z / 90.0, 11.0, 3, 0.0) * 40.0
    });
    let was = hills.h.clone();
    let mut e = editor(hills);
    stroke(
        &mut e,
        brush(LandTool::River, 12.0, 0.5),
        &line([4.0, 256.0], [508.0, 256.0], 250),
    );
    stroke(
        &mut e,
        brush(LandTool::River, 12.0, 0.5),
        &line([256.0, 4.0], [256.0, 508.0], 250),
    );
    assert!(e.hint.is_none());
    let l = &e.land;
    let mut s = 4.0;
    while s <= 508.0 {
        for [x, z] in [[s, 256.0], [256.0, s]] {
            assert!(wet_at(l, x / LAND_CELL, z / LAND_CELL), "{x}, {z}");
        }
        s += 2.0;
    }
    let (mut downhill, mut uphill) = (0, 0);
    let mut s = 20.0;
    while s <= 490.0 {
        for (x, z, ax) in [(s, 256.0, 0), (256.0, s, 1)] {
            let k = at(l, x, z);
            let k2 = at(
                l,
                x + if ax == 1 { 0.0 } else { 6.0 },
                z + if ax == 1 { 6.0 } else { 0.0 },
            );
            assert!(was[k] as i32 - l.wl[k] as i32 <= 600 + 300, "{x}, {z}");
            if (x - 256.0).abs() < 30.0 && (z - 256.0).abs() < 30.0 {
                continue;
            }
            let fall = l.wl[k] as i32 - l.wl[k2] as i32;
            if fall.abs() < 20 {
                continue;
            }
            let v = flow_of(l.flow.as_ref().unwrap()[k]).unwrap()[ax];
            if if fall > 0 { v > 0.5 } else { v < -0.5 } {
                downhill += 1;
            } else {
                uphill += 1;
            }
        }
        s += 2.0;
    }
    assert!(downhill > 50);
    assert!((uphill as f64) < downhill as f64 * 0.1);
}

#[test]
fn dry_takes_the_water_away_and_fills_its_bed() {
    let mut e = editor(land_of(256.0, |_, _| 5.0));
    stroke(&mut e, brush(LandTool::Lake, 16.0, 0.5), &[[128.0, 128.0]]);
    assert!(wet_at(&e.land, 64.0, 64.0));
    stroke(&mut e, brush(LandTool::Dry, 24.0, 1.0), &[[128.0, 128.0]]);
    assert!(e.land.wl.iter().all(|&w| w == NONE));
    assert!(e.land.h[at(&e.land, 128.0, 128.0)] >= 490);
}

#[test]
fn a_river_runs_along_the_drag_round_a_bend_too_a_lake_dry_and_raised_ground_take_its_way_away() {
    let mut e = editor(land_of(256.0, |_, _| 3.0));
    let mut path = line([30.0, 64.0], [200.0, 64.0], 60);
    path.extend(line([200.0, 64.0], [200.0, 200.0], 50).into_iter().skip(1));
    stroke(&mut e, brush(LandTool::River, 6.0, 0.4), &path);
    {
        let l = &e.land;
        let flow = l.flow.as_ref().unwrap();
        for (k, &f) in flow.iter().enumerate() {
            if wet_k(l, k) {
                assert_ne!(f, 0);
            }
        }
        for x in [40.0, 80.0, 120.0, 160.0] {
            for dz in [-4.0, 0.0, 4.0] {
                assert!(way(l, x, 64.0 + dz)[0] > 0.95);
            }
        }
        for z in [110.0, 150.0, 190.0] {
            for dx in [-4.0, 0.0, 4.0] {
                assert!(way(l, 200.0 + dx, z)[1] > 0.95);
            }
        }
        let bend = way(l, 196.0, 68.0);
        assert!(bend[0] > 0.1);
        assert!(bend[1] > 0.1);
        for k in 0..l.h.len() {
            if l.wl[k] == NONE {
                assert_eq!(flow[k], 0);
            }
        }
    }
    stroke(&mut e, brush(LandTool::Lake, 10.0, 0.4), &[[80.0, 64.0]]);
    assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 80.0, 64.0)], 0);
    assert!(way(&e.land, 140.0, 64.0)[0] > 0.95);
    stroke(&mut e, brush(LandTool::Dry, 8.0, 1.0), &[[140.0, 64.0]]);
    assert_eq!(e.land.wl[at(&e.land, 140.0, 64.0)], NONE);
    assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 140.0, 64.0)], 0);
    stroke(
        &mut e,
        brush(LandTool::Raise, 8.0, 1.0),
        &hold([200.0, 150.0], 1.0),
    );
    assert_eq!(e.land.wl[at(&e.land, 200.0, 150.0)], NONE);
    assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 200.0, 150.0)], 0);
}

#[test]
fn a_river_drawn_into_another_runs_on_into_it_and_the_other_keeps_its_way() {
    let mut e = editor(land_of(256.0, |_, _| 3.0));
    stroke(
        &mut e,
        brush(LandTool::River, 6.0, 0.4),
        &line([20.0, 128.0], [236.0, 128.0], 80),
    );
    stroke(
        &mut e,
        brush(LandTool::River, 4.0, 0.4),
        &line([128.0, 20.0], [128.0, 118.0], 50),
    );
    for z in [40.0, 80.0, 110.0, 118.0] {
        assert!(way(&e.land, 128.0, z)[1] > 0.9);
    }
    for x in [100.0, 124.0, 128.0, 132.0, 160.0] {
        assert!(way(&e.land, x, 128.0)[0] > 0.95);
    }
}

#[test]
fn a_river_drawn_back_over_another_from_dry_land_turns_it_round_one_begun_in_its_water_leaves_its_way()
 {
    let mut e = editor(land_of(256.0, |_, _| 3.0));
    stroke(
        &mut e,
        brush(LandTool::River, 6.0, 0.4),
        &line([30.0, 128.0], [226.0, 128.0], 80),
    );
    for x in [60.0, 128.0, 200.0] {
        assert!(way(&e.land, x, 128.0)[0] > 0.95);
    }
    stroke(
        &mut e,
        brush(LandTool::River, 6.0, 0.4),
        &line([128.0, 128.0], [40.0, 128.0], 40),
    );
    for x in [60.0, 100.0] {
        for dz in [-4.0, 0.0, 4.0] {
            assert!(way(&e.land, x, 128.0 + dz)[0] > 0.95);
        }
    }
    stroke(
        &mut e,
        brush(LandTool::River, 6.0, 0.4),
        &line([240.0, 128.0], [40.0, 128.0], 90),
    );
    for x in [60.0, 100.0, 160.0, 200.0] {
        for dz in [-4.0, 0.0, 4.0] {
            assert!(way(&e.land, x, 128.0 + dz)[0] < -0.95);
        }
    }
}

#[test]
fn the_water_settles_raised_sea_dries_out_ground_lowered_by_the_sea_fills_from_it() {
    let mut e = editor(with_sea(land_of(
        128.0,
        |x, _| if x < 40.0 { -2.0 } else { 0.2 },
    )));
    stroke(
        &mut e,
        brush(LandTool::Raise, 10.0, 1.0),
        &hold([20.0, 64.0], 1.0),
    );
    assert!(!wet_at(&e.land, 10.0, 32.0));
    assert_eq!(e.land.wl[at(&e.land, 20.0, 64.0)], NONE);
    stroke(
        &mut e,
        brush(LandTool::Lower, 10.0, 1.0),
        &hold([46.0, 100.0], 1.0),
    );
    assert_eq!(e.land.wl[at(&e.land, 46.0, 100.0)], SEA_CM);
    stroke(
        &mut e,
        brush(LandTool::Lower, 10.0, 1.0),
        &hold([100.0, 100.0], 1.0),
    );
    assert_eq!(e.land.wl[at(&e.land, 100.0, 100.0)], NONE);
    let all = LandRect {
        i0: 0.0,
        j0: 0.0,
        i1: e.land.cols,
        j1: e.land.rows,
    };
    assert_eq!(settle_water(&mut e.land, &all, None), all);
}

// ---- cover and mountains ----

#[test]
fn the_cover_tools_paint_4_m_cells_where_the_falloff_is_over_a_half() {
    let mut e = editor(flat(256.0));
    stroke(&mut e, brush(LandTool::Woods, 20.0, 1.0), &[[128.0, 128.0]]);
    let cw = cover_span(e.land.cols) as usize;
    let cell = |l: &Land, x: f64, z: f64| {
        l.cover[(z / 4.0).floor() as usize * cw + (x / 4.0).floor() as usize]
    };
    assert_eq!(cell(&e.land, 128.0, 128.0), COVER.woods);
    assert_eq!(cell(&e.land, 138.0, 128.0), COVER.woods);
    assert_eq!(cell(&e.land, 146.0, 128.0), COVER.open);
    stroke(&mut e, brush(LandTool::Fields, 8.0, 1.0), &[[128.0, 128.0]]);
    assert_eq!(cell(&e.land, 128.0, 128.0), COVER.fields);
    stroke(&mut e, brush(LandTool::Clear, 40.0, 1.0), &[[128.0, 128.0]]);
    assert!(e.land.cover.iter().all(|&c| c == COVER.open));
}

#[test]
fn a_peak_and_a_range_go_up_on_release_with_a_ghost_while_dragging() {
    let mut e = editor(flat(512.0));
    e.begin(
        Brush {
            tool: LandTool::Peak,
            radius: 60.0,
            strength: 1.0,
            height: Some(50.0),
        },
        200.0,
        200.0,
    );
    e.move_to(256.0, 256.0, 0.1);
    let ghost = e.ghost(4.0).unwrap();
    assert!(ghost.lift.iter().cloned().fold(f32::NEG_INFINITY, f32::max) > 25.0);
    assert!(e.land.h.iter().all(|&h| h == 0));
    assert!(e.end().is_some());
    let l = &e.land;
    assert!(l.h[at(l, 256.0, 256.0)] >= 2990);
    assert!(l.h[at(l, 256.0, 256.0)] <= 5000);
    assert_eq!(l.h[at(l, 256.0 + 62.0, 256.0)], 0);

    let mut e2 = editor(flat(512.0));
    stroke(
        &mut e2,
        Brush {
            tool: LandTool::Range,
            radius: 40.0,
            strength: 1.0,
            height: Some(30.0),
        },
        &line([100.0, 256.0], [400.0, 256.0], 30),
    );
    for x in [120.0, 200.0, 300.0, 380.0] {
        assert!(e2.land.h[at(&e2.land, x, 256.0)] > 1500);
    }
    assert_eq!(e2.land.h[at(&e2.land, 250.0, 256.0 + 45.0)], 0);
    assert!(
        e2.stroke(
            brush(LandTool::Raise, 10.0, 1.0),
            &[[50.0, 50.0], [60.0, 50.0], [70.0, 50.0]],
            1.0 / 60.0
        )
        .is_some()
    );
    assert!(
        e2.stroke(brush(LandTool::Raise, 10.0, 1.0), &[], 1.0 / 60.0)
            .is_none()
    );
}

// ---- undo ----

#[test]
fn undo_and_redo_give_back_a_rivers_way_byte_for_byte_over_a_hill_it_climbs_too_reset_stills_it() {
    let land = land_of(256.0, |x, z| {
        4.0 + fbm(x / 30.0, z / 30.0, 9.0, 3, 0.0) * 3.0
            + 0.0_f64.max(14.0 - ((x - 125.0).powi(2) + (z - 120.0).powi(2)).sqrt() / 4.0)
    });
    let mut e = editor(land);
    let before = (
        e.land.h.clone(),
        e.land.wl.clone(),
        e.land.flow.clone().unwrap(),
    );
    stroke(
        &mut e,
        brush(LandTool::River, 8.0, 0.5),
        &line([20.0, 40.0], [230.0, 200.0], 90),
    );
    let after = e.land.flow.clone().unwrap();
    assert!(after.iter().any(|&v| v != 0));
    assert!(
        after
            .iter()
            .any(|&v| v != 0 && flow_of(v).unwrap()[0] < -0.5)
    );
    stroke(
        &mut e,
        brush(LandTool::River, 5.0, 0.5),
        &line([20.0, 220.0], [120.0, 120.0], 50),
    );
    let twice = e.land.flow.clone().unwrap();
    e.undo();
    assert_eq!(e.land.flow.as_ref().unwrap(), &after);
    e.undo();
    assert_eq!(e.land.flow.as_ref().unwrap(), &before.2);
    assert_eq!(e.land.h, before.0);
    assert_eq!(e.land.wl, before.1);
    e.redo();
    e.redo();
    assert_eq!(e.land.flow.as_ref().unwrap(), &twice);
    e.reset();
    assert!(e.land.flow.as_ref().unwrap().iter().all(|&v| v == 0));
    e.undo();
    assert_eq!(e.land.flow.as_ref().unwrap(), &twice);
}

#[test]
fn undo_gives_back_every_byte_redo_puts_the_stroke_back_reset_goes_back_to_the_survey() {
    let mut land = land_of(512.0, |x, z| fbm(x / 80.0, z / 80.0, 9.0, 3, 0.0) * 20.0);
    for k in 0..land.h.len() {
        if land.h[k] < 600 {
            land.wl[k] = 600;
        }
    }
    let mut e = editor(land);
    let mut states = vec![bytes(&e.land)];
    let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
        (
            brush(LandTool::Raise, 30.0, 0.7),
            line([100.0, 100.0], [300.0, 200.0], 40),
        ),
        (
            brush(LandTool::Lake, 20.0, 0.5),
            line([300.0, 300.0], [340.0, 320.0], 40),
        ),
        (
            brush(LandTool::River, 5.0, 0.5),
            line([450.0, 50.0], [200.0, 400.0], 60),
        ),
        (
            brush(LandTool::Woods, 40.0, 1.0),
            line([50.0, 400.0], [200.0, 450.0], 40),
        ),
        (
            brush(LandTool::Smooth, 25.0, 1.0),
            line([100.0, 100.0], [400.0, 400.0], 40),
        ),
        (
            Brush {
                tool: LandTool::Peak,
                radius: 60.0,
                strength: 1.0,
                height: Some(40.0),
            },
            vec![[250.0, 250.0]],
        ),
        (
            brush(LandTool::Dry, 30.0, 1.0),
            line([300.0, 300.0], [320.0, 320.0], 40),
        ),
    ];
    for (b, points) in &strokes {
        stroke(&mut e, *b, points);
        states.push(bytes(&e.land));
    }
    assert!(e.land.edited);
    for n in (0..strokes.len()).rev() {
        assert!(e.undo().is_some());
        assert_eq!(bytes(&e.land), states[n]);
    }
    assert!(e.undo().is_none());
    assert!(!e.land.edited);
    for state in states.iter().skip(1) {
        e.redo();
        assert_eq!(&bytes(&e.land), state);
    }
    assert!(e.reset().is_some());
    assert_eq!(bytes(&e.land), states[0]);
    assert!(!e.land.edited);
    e.undo();
    assert_eq!(bytes(&e.land), states[strokes.len()]);
    e.undo();
    stroke(&mut e, brush(LandTool::Raise, 10.0, 1.0), &[[10.0, 10.0]]);
    assert!(!e.can_redo());
}

#[test]
fn it_keeps_the_last_32_strokes_and_no_more_than_16_mb_of_them() {
    let mut e = editor(flat(1024.0));
    for n in 0..40 {
        stroke(
            &mut e,
            brush(LandTool::Raise, 10.0, 1.0),
            &[[20.0 + n as f64 * 20.0, 500.0]],
        );
    }
    assert_eq!(e.stats().undo, 32);
    for _ in 0..20 {
        stroke(
            &mut e,
            Brush {
                tool: LandTool::Peak,
                radius: 2000.0,
                strength: 1.0,
                height: Some(10.0),
            },
            &[[512.0, 512.0]],
        );
    }
    assert!(e.stats().bytes <= 16 * 1024 * 1024);
    assert!(e.stats().undo < 20);
}

// ---- the built land ----

fn built() -> BuiltLand {
    let road = RoadPlan {
        points: line([0.0, 200.0], [256.0, 200.0], 32),
        width: 7.0,
        ends: [RoadEnd::Out, RoadEnd::Out],
        kind: Some(client_base::protocol_town::RoadKind::Country),
        bridge: Some([40.0, 80.0]),
        ..crate::built_surface::tests::line(
            [0.0, 0.0],
            [1.0, 0.0],
            1.0,
            client_base::protocol_town::RoadKind::Street,
            [RoadEnd::Out, RoadEnd::Out],
            None,
        )
    };
    BuiltLand {
        width: 256.0,
        depth: 256.0,
        plots: vec![[100.0, 100.0, 20.0, 30.0]],
        roads: vec![road],
    }
}

#[test]
fn the_brushes_leave_the_lots_and_roads_and_fade_in_clear_of_them() {
    let mut e = LandEditor::for_world(
        flat(256.0),
        built(),
        Generated::default(),
        false,
        None,
        false,
    );
    stroke(
        &mut e,
        brush(LandTool::Raise, 40.0, 1.0),
        &hold([110.0, 115.0], 1.0),
    );
    let mut z = 100.0;
    while z <= 130.0 {
        let mut x = 100.0;
        while x <= 120.0 {
            assert_eq!(e.land.h[at(&e.land, x, z)], 0);
            x += 2.0;
        }
        z += 2.0;
    }
    assert!(e.land.h[at(&e.land, 110.0, 145.0)] > 0);
    stroke(
        &mut e,
        brush(LandTool::Raise, 30.0, 1.0),
        &hold([150.0, 200.0], 1.0),
    );
    assert_eq!(e.land.h[at(&e.land, 150.0, 200.0)], 0);
    assert!(e.land.h[at(&e.land, 150.0, 186.0)] > 0);
    let guard = Protection::new(e.land.cols as usize, e.land.rows as usize, Some(&built()));
    assert_eq!(guard.free(62.0, 57.0), 0.0);
    assert_eq!(
        guard.free(js::round(136.0 / 2.0), js::round(115.0 / 2.0)),
        1.0
    );
}

#[test]
fn on_a_land_its_town_follows_the_earth_tools_shape_built_land_too_settled_at_the_end_into_the_same_patch()
 {
    let settled = Rc::new(std::cell::RefCell::new(Vec::<LandRect>::new()));
    let log = settled.clone();
    let settle: SettleFn = Box::new(move |land, rect, _| {
        log.borrow_mut().push(*rect);
        let k = at(land, 200.0, 20.0);
        land.h[k] -= 50;
        Some(LandRect {
            i0: 100.0,
            j0: 10.0,
            i1: 101.0,
            j1: 11.0,
        })
    });
    let mut e = LandEditor::for_world(
        flat(256.0),
        built(),
        Generated::default(),
        true,
        Some(settle),
        false,
    );
    let patch = stroke(
        &mut e,
        brush(LandTool::Raise, 40.0, 1.0),
        &hold([110.0, 115.0], 1.0),
    )
    .unwrap();
    assert!(e.land.h[at(&e.land, 110.0, 115.0)] > 0);
    assert_eq!(settled.borrow().len(), 1);
    assert!(e.patch(patch).unwrap().rect.i1 >= 101.0);
    assert!(e.patch(patch).unwrap().rect.j0 <= 10.0);
    let paid = e.cost(patch, &PRICES);
    let k = at(&e.land, 200.0, 20.0);
    e.land.h[k] -= 1000;
    assert_eq!(e.cost(patch, &PRICES), paid);
    e.land.h[k] += 1000;
    e.undo();
    assert_eq!(e.cost(patch, &PRICES), -paid);
    assert_eq!(e.land.h[k], 0);
    assert_eq!(e.land.h[at(&e.land, 110.0, 115.0)], 0);
    assert!(!e.refuses(LandTool::Raise, 110.0, 115.0));
    assert!(e.refuses(LandTool::Woods, 110.0, 115.0));
    stroke(
        &mut e,
        brush(LandTool::Woods, 10.0, 1.0),
        &hold([110.0, 115.0], 1.0),
    );
    assert_eq!(settled.borrow().len(), 1);
}

#[test]
fn water_keeps_3_m_off_a_lot_and_clear_of_a_road_and_says_why() {
    let land = land_of(256.0, |_, _| 1.0);
    let guard = Rc::new(Protection::new(
        land.cols as usize,
        land.rows as usize,
        Some(&built()),
    ));
    let g = guard.clone();
    let mut e = LandEditor::new(
        land,
        Box::new(FREE),
        LandEditorOptions {
            wettable: Some(Box::new(move |i, j| g.wettable(i, j))),
            world: Some(built()),
            ..Default::default()
        },
    );
    stroke(
        &mut e,
        brush(LandTool::Lake, 20.0, 0.5),
        &line([110.0, 150.0], [110.0, 190.0], 10),
    );
    assert!(e.hint.as_deref().unwrap().contains("Water keeps"));
    let cols = e.land.cols as usize;
    for k in 0..e.land.h.len() {
        if wet_k(&e.land, k) {
            assert!(guard.wettable((k % cols) as f64, (k / cols) as f64));
        }
    }
    assert!(wet_at(&e.land, 55.0, 85.0));
    assert!(!guard.wettable(55.0, 66.0));
    assert!(!guard.wettable(55.0, 98.0));
    assert!(guard.wettable(55.0, 96.0));
}

#[test]
fn the_sims_water_the_generators_with_the_lands_changes_the_bridges_deck_dry() {
    let mut land = land_of(256.0, |_, _| 1.0);
    let mut base = vec![0_u8; 256 * 256];
    for z in 0..256 {
        for x in 50..70 {
            base[z * 256 + x] = 1;
        }
    }
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 25..=35 {
            (land.h[j * cols + i], land.wl[j * cols + i]) = (-100, SEA_CM);
        }
    }
    let mut e = LandEditor::new(
        land,
        Box::new(FREE),
        LandEditorOptions {
            world: Some(built()),
            water: Some(rle(&base)),
            ..Default::default()
        },
    );
    stroke(&mut e, brush(LandTool::Lake, 10.0, 0.5), &[[180.0, 60.0]]);
    let mask = unrle(&e.water(None), 256 * 256);
    assert_eq!(mask[60 * 256 + 180], 1);
    assert_eq!(mask[60 * 256 + 60], 1);
    assert_eq!(mask[100 * 256 + 51], 1);
    assert_eq!(mask[200 * 256 + 60], 0);
    let r = LandRect {
        i0: 20.0,
        j0: 90.0,
        i1: 40.0,
        j1: 110.0,
    };
    let tiles = e.water_tiles(&r);
    assert_eq!(tiles.len(), 40 * 40);
    assert_eq!(tiles[20 * 40 + 20], 0);
    assert_eq!(tiles[20], 1);
    assert_eq!(
        e.tile_rect(&r),
        TileRect {
            x0: 40.0,
            z0: 180.0,
            x1: 80.0,
            z1: 220.0
        }
    );
}

#[test]
fn the_zones_the_lands_own_water_and_cover_where_they_changed_the_rest_the_generators() {
    let hill = WorldZone {
        kind: ZoneKind::Hill,
        poly: vec![[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]],
    };
    let woods = WorldZone {
        kind: ZoneKind::Woods,
        poly: vec![[300.0, 300.0], [350.0, 300.0], [350.0, 350.0]],
    };
    let mut e = LandEditor::new(
        land_of(512.0, |_, _| 2.0),
        Box::new(FREE),
        LandEditorOptions {
            zones: Some(vec![hill.clone(), woods]),
            ..Default::default()
        },
    );
    stroke(
        &mut e,
        brush(LandTool::Meadow, 30.0, 1.0),
        &[[100.0, 100.0]],
    );
    let zones = e.zones_of(None);
    assert!(
        zones
            .iter()
            .filter(|z| z.kind == ZoneKind::Meadow)
            .any(|z| inside(&z.poly, 100.0, 100.0))
    );
    assert!(!zones.iter().any(|z| z.kind == ZoneKind::Woods));
    assert_eq!(
        zones
            .iter()
            .filter(|z| z.kind == ZoneKind::Hill)
            .cloned()
            .collect::<Vec<_>>(),
        vec![hill]
    );
    stroke(&mut e, brush(LandTool::Lake, 20.0, 0.5), &[[400.0, 100.0]]);
    let zones = e.zones_of(None);
    let water: Vec<&WorldZone> = zones.iter().filter(|z| z.kind == ZoneKind::Water).collect();
    assert_eq!(water.len(), 1);
    assert!(inside(&water[0].poly, 400.0, 100.0));
    assert!(!inside(&water[0].poly, 400.0, 125.0));
    let sea = with_sea(land_of(256.0, |x, _| if x < 30.0 { -2.0 } else { 1.0 }));
    let sea = Land {
        wl: sea
            .h
            .iter()
            .map(|&h| if h < 0 { SEA_CM } else { NONE })
            .collect(),
        ..sea
    };
    let shore = &land_zones(&sea, true, false)[0];
    assert!(shore.poly.iter().fold(f64::INFINITY, |m, p| m.min(p[0])) < -40.0);
    assert_eq!(wet_tiles(&sea, 256, 256)[100 * 256 + 10], 1);
}

#[test]
fn a_straight_cross_of_rivers_the_waters_outline_keeps_to_its_tiles_at_the_corners() {
    let mut land = land_of(512.0, |_, _| 3.0);
    let cols = land.cols as usize;
    let wet2 = |x: f64, z: f64| (x - 256.0).abs() < 15.0 || (z - 256.0).abs() < 15.0;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            if wet2(i as f64 * LAND_CELL, j as f64 * LAND_CELL) {
                (land.h[j * cols + i], land.wl[j * cols + i]) = (0, 150);
            }
        }
    }
    let water: Vec<Vec<[f64; 2]>> = land_zones(&land, true, false)
        .into_iter()
        .map(|z| z.poly)
        .collect();
    let tiles = wet_tiles(&land, 512, 512);
    let in_water = |x: i64, z: i64| {
        water
            .iter()
            .any(|poly| inside(poly, x as f64 + 0.5, z as f64 + 0.5))
    };
    let near = |x: i64, z: i64, wet: u8| {
        for dz in -2_i64..=2 {
            for dx in -2_i64..=2 {
                if ((dx * dx + dz * dz) as f64).sqrt() <= 2.0
                    && tiles[((z + dz) * 512 + x + dx) as usize] == wet
                {
                    return true;
                }
            }
        }
        false
    };
    let mut checked = 0;
    for (cx, cz) in [(241, 241), (271, 241), (241, 271), (271, 271)] {
        for z in cz - 40..cz + 40 {
            for x in cx - 40..cx + 40 {
                let wet = tiles[(z * 512 + x) as usize];
                if near(x, z, if wet != 0 { 0 } else { 1 }) {
                    continue;
                }
                assert_eq!(in_water(x, z), wet == 1, "{x}, {z}");
                checked += 1;
            }
        }
    }
    assert!(checked > 20000);
}

#[test]
fn a_draft_takes_the_land_once_it_is_shaped() {
    let draft = NeighbourhoodDraft {
        name: "x".into(),
        size: None,
        width: 256.0,
        depth: 256.0,
        slots: vec![],
        roads: vec![],
        greens: vec![],
        households: vec![],
        shells: None,
        residents_most: None,
        seed: None,
        world: None,
        open: Some(crate::open_draft::OpenWorldDraft {
            areas: vec![],
            zones: vec![],
            water: vec![256.0 * 256.0, 0.0],
            pads: Default::default(),
            parking: vec![],
            car_parks: None,
            places: None,
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land: None,
            plan: None,
            site: None,
            gentle: None,
            uses: None,
        }),
        diagnostics: None,
    };
    let mut e = editor(land_of(256.0, |_, _| 1.0));
    assert!(apply_land(&draft, &e).open.unwrap().land.is_none());
    stroke(&mut e, brush(LandTool::Lake, 20.0, 0.5), &[[128.0, 128.0]]);
    let shaped = apply_land(&draft, &e);
    let open = shaped.open.unwrap();
    assert_eq!(open.land.as_ref(), Some(&e.land));
    assert_eq!(unrle(&open.water, 256 * 256)[128 * 256 + 128], 1);
    assert!(open.zones.iter().any(|z| z.kind == ZoneKind::Water));
    assert_eq!(draft.open.unwrap().water, vec![256.0 * 256.0, 0.0]);
}

// ---- cost ----

#[test]
fn earth_by_the_cubic_metre_water_and_cover_by_the_square_metre_mountains_cheap_undo_a_refund() {
    let mut e = editor(flat(256.0));
    let raised = stroke(
        &mut e,
        brush(LandTool::Raise, 20.0, 1.0),
        &hold([128.0, 128.0], 0.5),
    )
    .unwrap();
    let moved: f64 = e.land.h.iter().map(|&h| h as f64).sum();
    let volume = (moved / 100.0) * 4.0;
    assert_eq!(e.cost(raised, &PRICES), js::round(volume * 3.0));
    let back = e.undo().unwrap();
    assert_eq!(e.cost(back, &PRICES), -js::round(volume * 3.0));
    let again = e.redo().unwrap();
    assert_eq!(e.cost(again, &PRICES), js::round(volume * 3.0));

    let lake = stroke(&mut e, brush(LandTool::Lake, 10.0, 0.5), &[[60.0, 60.0]]).unwrap();
    let wet = (0..e.land.h.len())
        .filter(|&k| e.land.wl[k] != NONE && e.land.wl[k] > e.land.h[k])
        .count() as f64;
    assert_eq!(e.cost(lake, &PRICES), js::round(wet * 4.0 * 2.0));

    let woods = stroke(&mut e, brush(LandTool::Woods, 20.0, 1.0), &[[200.0, 200.0]]).unwrap();
    let cells = e.land.cover.iter().filter(|&&c| c == COVER.woods).count() as f64;
    assert_eq!(e.cost(woods, &PRICES), js::round(cells * 16.0 * 6.0));

    e.begin(brush(LandTool::Woods, 10.0, 1.0), 40.0, 200.0);
    e.move_to(60.0, 200.0, 0.1);
    let sofar = e.running(&PRICES);
    assert!(sofar > 0.0);
    let done = e.end().unwrap();
    assert_eq!(e.cost(done, &PRICES), sofar);
    e.begin(
        Brush {
            tool: LandTool::Peak,
            radius: 60.0,
            strength: 1.0,
            height: Some(40.0),
        },
        128.0,
        128.0,
    );
    let ghost = e.running(&PRICES);
    let peak = e.end().unwrap();
    assert!((e.cost(peak, &PRICES) - ghost).abs() <= 2.0);
    assert!(e.cost(peak, &PRICES) > 0.0);
    assert!(e.cost(peak, &PRICES) < e.cost(raised, &PRICES));
}

#[test]
fn a_reset_refunds_what_the_strokes_cost_its_undo_charges_it_back() {
    let mut land = flat(256.0);
    land.cover.fill(COVER.woods);
    let mut e = editor(land);
    let first = stroke(&mut e, brush(LandTool::Clear, 20.0, 1.0), &[[128.0, 128.0]]).unwrap();
    let mut funds = -e.cost(first, &PRICES);
    let paid = -funds;
    assert!(paid > 0.0);
    e.reset();
    e.undo();
    let id = e.redo().unwrap();
    funds -= e.cost(id, &PRICES);
    assert_eq!(funds, 0.0);
    let id = e.undo().unwrap();
    funds -= e.cost(id, &PRICES);
    assert_eq!(funds, -paid);
    let id = e.redo().unwrap();
    funds -= e.cost(id, &PRICES);
    assert_eq!(funds, 0.0);
}

// ---- the point brush ----

struct Changes {
    h: Vec<usize>,
    wet: Vec<usize>,
    cover: Vec<usize>,
}
fn changes(land: &Land, before: &Bytes) -> Changes {
    Changes {
        h: (0..land.h.len())
            .filter(|&k| land.h[k] != before.0[k] || land.wl[k] != before.1[k])
            .collect(),
        wet: (0..land.wl.len())
            .filter(|&k| (land.wl[k] != NONE) != (before.1[k] != NONE))
            .collect(),
        cover: (0..land.cover.len())
            .filter(|&k| land.cover[k] != before.2[k])
            .collect(),
    }
}
const OFFSETS: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [0.3, 0.0],
    [-0.7, 0.4],
    [0.99, -0.99],
    [-0.49, 0.95],
    [0.6, 0.6],
];

#[test]
fn four_m_and_under_is_a_point_brush() {
    assert!(is_point(POINT / 2.0));
    assert!(!is_point(POINT / 2.0 + 0.01));
    assert_eq!(
        aim_of(&brush(LandTool::Raise, 0.5, 1.0), 101.0, 98.9),
        [102.0, 98.0]
    );
    assert_eq!(
        aim_of(&brush(LandTool::Woods, 2.0, 1.0), 101.0, 99.9),
        [102.0, 98.0]
    );
    assert_eq!(
        aim_of(&brush(LandTool::Woods, 2.0, 1.0), 100.1, 100.1),
        [102.0, 102.0]
    );
    assert_eq!(
        aim_of(&brush(LandTool::Raise, 3.0, 1.0), 101.0, 98.9),
        [101.0, 98.9]
    );
}

#[test]
fn a_shape_tool_at_1_to_4_m_changes_exactly_the_sample_nearest_the_pointer() {
    let rough = |x: f64, z: f64| fbm(x / 6.0, z / 6.0, 3.0, 3, 0.0) * 4.0;
    for tool in [
        LandTool::Raise,
        LandTool::Lower,
        LandTool::Smooth,
        LandTool::Flatten,
    ] {
        for size in [1.0, 2.0, 3.0, 4.0] {
            for [dx, dz] in OFFSETS {
                let mut e = editor(land_of(128.0, rough));
                let press = if tool == LandTool::Flatten {
                    [60.0 + dx, 64.0 + dz]
                } else {
                    [64.0 + dx, 64.0 + dz]
                };
                e.begin(brush(tool, size / 2.0, 1.0), press[0], press[1]);
                let before = bytes(&e.land);
                e.move_to(64.0 + dx, 64.0 + dz, 0.05);
                e.move_to(64.0 + dx, 64.0 + dz, 0.05);
                e.end();
                let changed = changes(&e.land, &before).h;
                if tool == LandTool::Flatten {
                    assert_eq!(
                        changed,
                        vec![at(&e.land, 62.0, 64.0), at(&e.land, 64.0, 64.0)]
                    );
                    continue;
                }
                assert_eq!(changed, vec![at(&e.land, 64.0, 64.0)]);
            }
        }
    }
    let mut e = editor(flat(128.0));
    stroke(
        &mut e,
        brush(LandTool::Raise, 0.5, 1.0),
        &hold([64.6, 63.5], 1.0),
    );
    assert!(e.land.h[at(&e.land, 64.0, 64.0)] > 700);
    assert_eq!(e.land.h.iter().filter(|&&v| v != 0).count(), 1);
}

#[test]
fn a_2_m_lake_is_one_sample_of_water_dry_at_2_m_takes_one_away() {
    for [dx, dz] in OFFSETS {
        let mut e = editor(land_of(128.0, |_, _| 3.0));
        let before = bytes(&e.land);
        stroke(
            &mut e,
            brush(LandTool::Lake, 1.0, 0.5),
            &[[64.0 + dx, 64.0 + dz]],
        );
        let c = changes(&e.land, &before);
        let mid = at(&e.land, 64.0, 64.0);
        assert_eq!(c.wet, vec![mid]);
        assert_eq!(e.land.wl[mid], 290);
        assert!(e.land.h[mid] < 290);
        assert_eq!(c.h.len(), 9);
        for k in c.h {
            if k != mid {
                assert_eq!(e.land.h[k], 315);
            }
        }
    }
    let mut e = editor(land_of(128.0, |_, _| 3.0));
    stroke(&mut e, brush(LandTool::Lake, 12.0, 0.5), &[[64.0, 64.0]]);
    let before = bytes(&e.land);
    stroke(&mut e, brush(LandTool::Dry, 1.0, 1.0), &[[63.2, 64.9]]);
    assert_eq!(changes(&e.land, &before).wet, vec![at(&e.land, 64.0, 64.0)]);
}

#[test]
fn cover_at_4_m_paints_the_one_4_m_cell_under_the_pointer() {
    let cw = cover_span(64.0) as usize;
    let mut offsets = OFFSETS.to_vec();
    offsets.extend([[1.9, 1.9], [-1.9, -1.9]]);
    for [dx, dz] in offsets {
        let mut e = editor(flat(128.0));
        let before = bytes(&e.land);
        stroke(
            &mut e,
            brush(LandTool::Woods, 2.0, 1.0),
            &[[66.0 + dx, 66.0 + dz]],
        );
        assert_eq!(changes(&e.land, &before).cover, vec![16 * cw + 16]);
        assert_eq!(e.land.cover[16 * cw + 16], COVER.woods);
    }
    let mut e = editor(flat(128.0));
    stroke(&mut e, brush(LandTool::Meadow, 2.5, 1.0), &[[64.1, 64.1]]);
    assert_eq!(e.land.cover[16 * cw + 16], COVER.meadow);
}

#[test]
fn dragged_it_stamps_each_sample_it_crosses_once_side_by_side_held_still_it_goes_on() {
    let mut e = editor(flat(128.0));
    e.begin(brush(LandTool::Lake, 1.0, 0.5), 20.3, 20.4);
    e.move_to(60.2, 40.1, 1.0 / 60.0);
    e.move_to(100.9, 61.0, 1.0 / 60.0);
    let s = e.current().unwrap();
    assert_eq!(s.stamps, 1 + 40 + 21);
    let points: HashSet<String> = s.path.iter().map(|[x, z]| format!("{x},{z}")).collect();
    assert_eq!(points.len(), s.path.len());
    for k in 1..s.path.len() {
        assert_eq!(
            (s.path[k][0] - s.path[k - 1][0]).abs() + (s.path[k][1] - s.path[k - 1][1]).abs(),
            LAND_CELL
        );
    }
    e.end();
    let cols = e.land.cols as usize;
    let wet: HashSet<usize> = (0..e.land.wl.len())
        .filter(|&k| e.land.wl[k] != NONE)
        .collect();
    assert_eq!(wet.len(), 62);
    let mut seen = vec![at(&e.land, 20.0, 20.0)];
    let mut n = 0;
    while n < seen.len() {
        let k = seen[n];
        for m in [k.wrapping_sub(1), k + 1, k.wrapping_sub(cols), k + cols] {
            if wet.contains(&m) && !seen.contains(&m) {
                seen.push(m);
            }
        }
        n += 1;
    }
    assert_eq!(seen.len(), 62);

    let mut e2 = editor(flat(128.0));
    e2.begin(brush(LandTool::Woods, 2.0, 1.0), 10.0, 10.0);
    e2.move_to(50.0, 10.0, 1.0 / 60.0);
    assert_eq!(e2.current().unwrap().stamps, 1 + 10);
    e2.end();
    assert_eq!(
        e2.land.cover.iter().filter(|&&c| c == COVER.woods).count(),
        11
    );

    let mut e3 = editor(flat(128.0));
    e3.begin(brush(LandTool::Raise, 0.5, 0.0), 64.0, 64.0);
    for _ in 0..30 {
        e3.move_to(64.4, 63.8, 1.0 / 30.0);
    }
    e3.end();
    assert!(e3.land.h[at(&e3.land, 64.0, 64.0)] > 40);
    assert_eq!(e3.land.h.iter().filter(|&&v| v != 0).count(), 1);
}

#[test]
fn undo_gives_back_every_byte_of_point_strokes() {
    let mut land = land_of(256.0, |x, z| fbm(x / 40.0, z / 40.0, 9.0, 3, 0.0) * 10.0);
    for k in 0..land.h.len() {
        if land.h[k] < 300 {
            land.wl[k] = 300;
        }
    }
    let mut e = editor(land);
    let mut states = vec![bytes(&e.land)];
    let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
        (
            brush(LandTool::Raise, 0.5, 1.0),
            line([30.3, 40.7], [90.1, 70.2], 30),
        ),
        (
            brush(LandTool::Lower, 2.0, 0.4),
            line([50.5, 50.5], [52.0, 90.0], 10),
        ),
        (
            brush(LandTool::Smooth, 1.5, 1.0),
            line([30.0, 30.0], [120.0, 120.0], 20),
        ),
        (
            brush(LandTool::Lake, 1.0, 0.5),
            line([140.4, 140.6], [180.3, 150.9], 12),
        ),
        (
            brush(LandTool::River, 2.0, 0.5),
            line([200.0, 40.0], [120.0, 200.0], 50),
        ),
        (
            brush(LandTool::Dry, 1.0, 1.0),
            line([140.4, 140.6], [160.0, 146.0], 8),
        ),
        (
            brush(LandTool::Fields, 2.0, 1.0),
            line([10.0, 200.0], [90.0, 230.0], 20),
        ),
    ];
    for (b, points) in &strokes {
        stroke(&mut e, *b, points);
        states.push(bytes(&e.land));
    }
    for n in (0..strokes.len()).rev() {
        e.undo();
        assert_eq!(bytes(&e.land), states[n]);
    }
    for state in states.iter().skip(1) {
        e.redo();
        assert_eq!(&bytes(&e.land), state);
    }
}

#[test]
fn a_30_m_brush_stamps_on_a_1024_m_land_in_well_under_a_frame() {
    let mut land = land_of(1024.0, |x, z| fbm(x / 120.0, z / 120.0, 4.0, 4, 0.0) * 30.0);
    for k in 0..land.h.len() {
        if land.h[k] < 800 {
            land.wl[k] = 800;
        }
    }
    let mut e = editor(land.clone());
    let mut times: Vec<(LandTool, f64)> = Vec::new();
    for tool in [
        LandTool::Raise,
        LandTool::Smooth,
        LandTool::Flatten,
        LandTool::Level,
        LandTool::Lake,
        LandTool::River,
        LandTool::Dry,
        LandTool::Woods,
    ] {
        let b = brush(tool, 30.0, 0.6);
        let mut s = stroke_of(b, Some(&land), None);
        let n = 100;
        let t0 = std::time::Instant::now();
        for k in 0..n {
            stamp(
                &mut land,
                &b,
                &crate::land_brush::Stamp {
                    x: 200.0 + k as f64 * 6.0,
                    z: 200.0 + k as f64 * 5.0,
                    dt: 1.0 / 60.0,
                },
                &mut s,
                &FREE,
                None,
            );
        }
        times.push((tool, t0.elapsed().as_secs_f64() * 1000.0 / n as f64));
        e.begin(b, 200.0, 600.0);
        for k in 1..=n {
            e.move_to(200.0 + k as f64 * 6.0, 600.0 - k as f64 * 3.0, 1.0 / 60.0);
        }
        e.end();
    }
    e.undo();
    e.zones_of(None);
    // (10 ms in release; a debug build runs some 5 times slower.)
    for (tool, ms) in times {
        assert!(ms < 50.0, "{tool:?}: {ms} ms");
    }
}

// ---- the goldens ----

#[test]
fn the_editor_matches_the_golden() {
    use crate::built_surface::tests::{nums, same_nums};
    use serde_json::Value;
    let g = crate::bless::file("edit.json", include_str!("../../goldens/edit.json"));
    let from = |v: &Value| -> Vec<f64> { nums(v) };
    let b = &g["built"];
    let roads: Vec<RoadPlan> = serde_json::from_value(b["roads"].clone()).unwrap();
    let plots = b["plots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            [
                p["x"].as_f64().unwrap(),
                p["z"].as_f64().unwrap(),
                p["w"].as_f64().unwrap(),
                p["d"].as_f64().unwrap(),
            ]
        })
        .collect();
    let built = BuiltLand {
        width: 256.0,
        depth: 256.0,
        plots,
        roads,
    };
    let guard = Protection::new(128, 128, Some(&built));
    same_nums(
        "dist",
        &guard.dist.iter().map(|&d| d as f64).collect::<Vec<_>>(),
        &g["dist"],
    );
    same_nums(
        "dry",
        &guard.dry.iter().map(|&d| d as f64).collect::<Vec<_>>(),
        &g["dry"],
    );
    same_nums(
        "dryLots",
        &guard.dry_lots.iter().map(|&d| d as f64).collect::<Vec<_>>(),
        &g["dryLots"],
    );
    let mut land = blank_land(256.0, 256.0, "drawn");
    land.h = from(&g["start"]["h"]).iter().map(|&h| h as i16).collect();
    land.wl = from(&g["start"]["wl"]).iter().map(|&h| h as i16).collect();
    let hill = WorldZone {
        kind: ZoneKind::Hill,
        poly: vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]],
    };
    let mut e = LandEditor::for_world(
        land,
        built,
        Generated {
            water: None,
            zones: Some(vec![hill]),
        },
        false,
        None,
        false,
    );
    let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
        (
            brush(LandTool::Raise, 24.0, 0.8),
            vec![
                [60.0, 60.0],
                [70.0, 64.0],
                [90.0, 80.0],
                [90.0, 80.0],
                [90.0, 80.0],
            ],
        ),
        (
            brush(LandTool::Lake, 14.0, 0.5),
            vec![[200.0, 60.0], [210.0, 70.0]],
        ),
        (
            brush(LandTool::Woods, 20.0, 1.0),
            vec![[40.0, 160.0], [80.0, 170.0]],
        ),
        (
            brush(LandTool::River, 5.0, 0.5),
            (0..30)
                .map(|k| [20.0 + k as f64 * 7.0, 240.0 - k as f64 * 2.0])
                .collect(),
        ),
        (
            Brush {
                tool: LandTool::Peak,
                radius: 40.0,
                strength: 1.0,
                height: Some(20.0),
            },
            vec![[180.0, 180.0]],
        ),
        (
            brush(LandTool::Flatten, 2.0, 1.0),
            vec![[30.4, 120.2], [36.9, 125.1], [50.0, 125.0]],
        ),
    ];
    let mut costs = Vec::new();
    for (b, pts) in &strokes {
        let id = e.stroke(*b, pts, 1.0 / 60.0);
        costs.push(id.map_or(f64::NAN, |id| e.cost(id, &PRICES)));
    }
    let back = e.undo().unwrap();
    costs.push(e.cost(back, &PRICES));
    e.reset();
    let undone = e.undo().unwrap();
    costs.push(e.cost(undone, &PRICES));
    same_nums("costs", &costs, &g["costs"]);
    let a = &g["after"];
    same_nums(
        "h",
        &e.land.h.iter().map(|&v| v as f64).collect::<Vec<_>>(),
        &a["h"],
    );
    same_nums(
        "wl",
        &e.land.wl.iter().map(|&v| v as f64).collect::<Vec<_>>(),
        &a["wl"],
    );
    same_nums(
        "cover",
        &e.land.cover.iter().map(|&v| v as f64).collect::<Vec<_>>(),
        &a["cover"],
    );
    same_nums(
        "flow",
        &e.land
            .flow
            .as_ref()
            .unwrap()
            .iter()
            .map(|&v| v as f64)
            .collect::<Vec<_>>(),
        &a["flow"],
    );
    same_nums("water", &e.water(None), &g["water"]);
    let json = |v| serde_json::to_value(v).unwrap();
    crate::bless::check("zones", json(e.zones_of(None)), &g["zones"]);
    crate::bless::check(
        "allZones",
        json(land_zones(&e.land, true, true)),
        &g["allZones"],
    );
    let tiles = e.water_tiles(&LandRect {
        i0: 15.0,
        j0: 90.0,
        i1: 45.0,
        j1: 110.0,
    });
    same_nums(
        "tiles",
        &tiles.iter().map(|&v| v as f64).collect::<Vec<_>>(),
        &g["tiles"],
    );
    let st = e.stats();
    crate::bless::check(
        "stats",
        serde_json::json!({ "undo": st.undo, "redo": st.redo, "bytes": st.bytes, "edited": st.edited }),
        &g["stats"],
    );
    crate::bless::done();
}

#[test]
fn zones_child_reads_the_lake_a_stroke_made_as_wet_tiles() {
    assert!(!zones::wet_tile(&flat(256.0), 128.0, 128.0));
    let mut e = editor(flat(256.0));
    stroke(
        &mut e,
        brush(LandTool::Lake, 16.0, 0.5),
        &line([128.0, 128.0], [150.0, 128.0], 10),
    );
    assert!(zones::wet_tile(&e.land, 128.0, 128.0));
}
