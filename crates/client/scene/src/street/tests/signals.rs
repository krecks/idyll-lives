//! web/tests/signals.test.ts, the same cases and values: the signal-head rows as sim-core writes them, read with what
//! changed, the lamps and walk shown, the pedestrians' head as drawn, and which poles get one.

use super::world;
use crate::street::signals::*;
use client_base::snapshot_layout::SnapshotLayout;
use serde_json::json;
use sim_core::snapshot as s;

fn layout() -> SnapshotLayout {
    let json = json!({
        "capacity": s::CAPACITY, "headerLen": s::HEADER_LEN, "simStride": s::SIM_STRIDE, "maxSims": sim_core::world::MAX_SIMS,
        "header": { "tick": 0, "day": 1, "minute": 2, "speed": 3, "simCount": 4, "structureVersion": 5, "carCount": s::header::CAR_COUNT, "lightCount": s::header::LIGHT_COUNT },
        "lightBase": s::LIGHT_BASE, "lightStride": s::LIGHT_STRIDE, "maxLights": s::MAX_LIGHTS,
        "light": { "shown": s::light::SHOWN, "x": s::light::X, "z": s::light::Z, "yaw": s::light::YAW, "state": s::light::STATE, "states": { "red": s::light::RED, "amber": s::light::AMBER, "green": s::light::GREEN, "walk": s::light::WALK } },
    });
    serde_json::from_value(json).unwrap()
}

#[derive(Clone, Copy)]
struct Row {
    shown: f32,
    x: f32,
    z: f32,
    yaw: f32,
    state: f32,
}

fn row(x: f32, z: f32, yaw: f32, state: f64) -> Row {
    Row {
        shown: 1.0,
        x,
        z,
        yaw,
        state: state as f32,
    }
}

fn snapshot(l: &SnapshotLayout, rows: &[Row]) -> Vec<f32> {
    let f = l.light.as_ref().unwrap();
    let mut snap = vec![0f32; l.capacity as usize];
    snap[l.header.light_count.unwrap() as usize] = rows.len() as f32;
    for (k, r) in rows.iter().enumerate() {
        let o = (l.light_base.unwrap() + k as f64 * l.light_stride.unwrap()) as usize;
        snap[o + f.shown as usize] = r.shown;
        snap[o + f.x as usize] = r.x;
        snap[o + f.z as usize] = r.z;
        snap[o + f.yaw as usize] = r.yaw;
        snap[o + f.state as usize] = r.state;
    }
    snap
}

fn junction(l: &SnapshotLayout) -> Vec<Row> {
    let st = &l.light.as_ref().unwrap().states;
    let pi = std::f32::consts::PI;
    vec![
        row(101.2, 47.5, 0.0, st.green),
        row(108.5, 51.2, pi / 2.0, st.red),
        row(104.8, 58.5, pi, st.red),
        row(97.5, 54.8, -pi / 2.0, st.red),
    ]
}

fn at(l: &SnapshotLayout, k: usize, field: f64) -> usize {
    (l.light_base.unwrap() + k as f64 * l.light_stride.unwrap() + field) as usize
}

#[test]
fn are_laid_out_as_sim_core_writes_them() {
    let l = layout();
    let f = l.light.as_ref().unwrap();
    // (Right after the cars' rows; the fields fit the row; the header's count is in the header.)
    assert_eq!(
        s::LIGHT_BASE,
        s::CAR_BASE + sim_core::cars::MAX_CARS * s::CAR_STRIDE
    );
    assert!(
        [f.shown, f.x, f.z, f.yaw, f.state]
            .iter()
            .copied()
            .fold(0.0, f64::max)
            < l.light_stride.unwrap()
    );
    assert!(l.header.light_count.unwrap() < s::HEADER_LEN as f64);
    let states: std::collections::HashSet<i64> =
        [f.states.red, f.states.amber, f.states.green, f.states.walk]
            .iter()
            .map(|v| *v as i64)
            .collect();
    assert_eq!(states.len(), 4);
    assert_eq!(MOST_SIGNALS, s::MAX_LIGHTS);
}

#[test]
fn reads_each_head_where_its_pole_stands_which_way_it_faces_the_lamp_it_shows() {
    let l = layout();
    let mut rows = SignalRows::default();
    let j = junction(&l);
    rows.read(&snapshot(&l, &j), &l);
    assert_eq!(rows.count, 4);
    for (k, r) in j.iter().enumerate() {
        assert!((rows.x[k] - r.x).abs() < 5e-5);
        assert!((rows.z[k] - r.z).abs() < 5e-5);
        assert!((rows.yaw[k] - r.yaw).abs() < 5e-6);
    }
    assert_eq!(rows.lamp[..4], [GREEN, RED, RED, RED]);
}

#[test]
fn shows_traffic_red_for_walk_and_for_a_state_it_does_not_know_amber_and_green_as_they_are() {
    let l = layout();
    let st = &l.light.as_ref().unwrap().states;
    assert_eq!(lamp_of(st.red, st), RED);
    assert_eq!(lamp_of(st.amber, st), AMBER);
    assert_eq!(lamp_of(st.green, st), GREEN);
    assert_eq!(lamp_of(st.walk, st), RED);
    assert_eq!(lamp_of(7.0, st), RED);
}

#[test]
fn shows_those_on_foot_walk_only_for_walk_else_do_not_walk() {
    let l = layout();
    let st = &l.light.as_ref().unwrap().states;
    assert!(walk_of(st.walk, st));
    for state in [st.red, st.amber, st.green, 7.0] {
        assert!(!walk_of(state, st));
    }
}

#[test]
fn reads_the_walk_phase_every_head_red_to_traffic_and_walk_to_those_on_foot_and_back() {
    let l = layout();
    let f = l.light.clone().unwrap();
    let mut rows = SignalRows::default();
    let mut snap = snapshot(&l, &junction(&l));
    rows.read(&snap, &l);
    assert_eq!(rows.walk[..4], [0, 0, 0, 0]);
    for k in 0..4 {
        snap[at(&l, k, f.state)] = f.states.walk as f32;
    }
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: false,
            lit: true
        }
    );
    assert_eq!(rows.lamp[..4], [RED, RED, RED, RED]);
    assert_eq!(rows.walk[..4], [1, 1, 1, 1]);
    for k in 0..4 {
        snap[at(&l, k, f.state)] = f.states.red as f32;
    }
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: false,
            lit: true
        }
    );
    assert_eq!(rows.walk[..4], [0, 0, 0, 0]);
}

#[test]
fn the_pedestrians_head_hangs_on_the_pole_below_the_traffic_head_its_figures_facing_across_the_road()
 {
    let h = pedestrian_head();
    for g in [&h.housing, &h.walk, &h.dont_walk] {
        assert!(!g.empty());
        for p in g.pos().chunks(3) {
            assert!(p[0] >= 0.0);
            assert!(p[1] > 1.3);
            assert!(p[1] < 1.96);
        }
    }
    for g in [&h.walk, &h.dont_walk] {
        for n in g.nor().chunks(3) {
            assert_eq!(n[0], 1.0);
        }
    }
    let top = |g: &crate::geometry::Geo| {
        g.pos()
            .chunks(3)
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max)
    };
    assert!(top(&h.dont_walk) > top(&h.walk));
}

#[test]
fn leaves_out_the_rows_not_shown() {
    let l = layout();
    let j = junction(&l);
    let mut rows = SignalRows::default();
    rows.read(&snapshot(&l, &[j[0], Row { shown: 0.0, ..j[1] }, j[2]]), &l);
    assert_eq!(rows.count, 2);
    assert!((rows.x[1] - j[2].x).abs() < 5e-5);
}

#[test]
fn says_what_changed_the_heads_placed_a_lamp_changed_or_nothing() {
    let l = layout();
    let f = l.light.clone().unwrap();
    let mut rows = SignalRows::default();
    let mut snap = snapshot(&l, &junction(&l));
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: true,
            lit: true
        }
    );
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: false,
            lit: false
        }
    );
    snap[at(&l, 0, f.state)] = f.states.amber as f32;
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: false,
            lit: true
        }
    );
    assert_eq!(rows.lamp[0], AMBER);
    snap[at(&l, 0, f.state)] = f.states.red as f32;
    snap[at(&l, 1, f.state)] = f.states.green as f32;
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: false,
            lit: true
        }
    );
    assert_eq!(rows.lamp[..4], [RED, GREEN, RED, RED]);
    snap[at(&l, 0, f.x)] += 3.0;
    assert!(rows.read(&snap, &l).placed);
    snap[l.header.light_count.unwrap() as usize] = 3.0;
    assert!(rows.read(&snap, &l).placed);
    assert_eq!(rows.count, 3);
    rows.clear();
    assert_eq!(
        rows.read(&snap, &l),
        SignalChange {
            placed: true,
            lit: true
        }
    );
}

#[test]
fn reads_no_heads_from_a_layout_without_them_nor_past_the_room_for_them() {
    let l = layout();
    let mut rows = SignalRows::default();
    let mut old = l.clone();
    (
        old.light,
        old.light_base,
        old.light_stride,
        old.header.light_count,
    ) = (None, None, None, None);
    assert_eq!(
        rows.read(&snapshot(&l, &junction(&l)), &old),
        SignalChange {
            placed: false,
            lit: false
        }
    );
    assert_eq!(rows.count, 0);
    let j = junction(&l);
    let ten: Vec<Row> = [&j[..], &j[..], &j[..2]]
        .concat()
        .into_iter()
        .enumerate()
        .map(|(k, r)| Row {
            x: r.x + k as f32,
            ..r
        })
        .collect();
    let mut snap = snapshot(&l, &ten);
    snap[l.header.light_count.unwrap() as usize] = 10_000.0;
    let mut few = SignalRows::new(8);
    few.read(&snap, &l);
    assert_eq!(few.count, 8);
}

#[test]
fn reads_each_heads_row_so_its_pole_is_known_by_the_structures_junctions() {
    let l = layout();
    let j = junction(&l);
    let mut rows = SignalRows::default();
    rows.read(&snapshot(&l, &[j[0], Row { shown: 0.0, ..j[1] }, j[2]]), &l);
    assert_eq!(rows.row[..2], [0, 2]);
}

fn signal_world(junctions: serde_json::Value) -> client_base::protocol_world::WorldStructure {
    let road = |kind: &str| json!({ "points": [[0, 0], [50, 0]], "width": 7, "kind": kind, "ends": ["join", "join"] });
    let mut v = json!({ "width": 100, "depth": 100, "plots": [], "rooms": [], "meta": { "roads": [road("street"), road("lane"), road("country"), road("street")] } });
    if !junctions.is_null() {
        v["junctions"] = junctions;
    }
    world(&v)
}
fn arm(road: f64, light: Option<f64>) -> serde_json::Value {
    json!({ "road": road, "dir": [1, 0], "width": 4.3, "walkFrom": 6, "walkTo": 9, "stop": 9.5, "light": light })
}

#[test]
fn hang_only_on_poles_by_a_crosswalk_a_streets_or_a_lanes_arm_not_a_country_roads_nor_a_roundabouts()
 {
    let rows = crosswalk_rows(&signal_world(json!([
        { "x": 10, "z": 10, "arms": [arm(0.0, Some(0.0)), arm(2.0, Some(1.0)), arm(0.0, Some(2.0))] },
        { "x": 60, "z": 10, "arms": [arm(1.0, Some(3.0)), arm(3.0, Some(4.0)), arm(1.0, Some(5.0)), arm(3.0, Some(6.0))] },
        { "x": 90, "z": 90, "roundabout": true, "arms": [arm(0.0, Some(7.0)), arm(3.0, Some(8.0)), arm(1.0, Some(9.0))] },
    ])));
    assert_eq!(rows, Some(vec![1, 0, 1, 1, 1, 1, 1, 0, 0, 0]));
}

#[test]
fn as_the_simulation_says_where_it_says_no_zebra_no_pedestrians_head() {
    let mut a0 = arm(0.0, Some(0.0));
    a0["crosswalk"] = json!(false);
    let mut a1 = arm(1.0, Some(1.0));
    a1["crosswalk"] = json!(true);
    let rows = crosswalk_rows(&signal_world(
        json!([{ "x": 10, "z": 10, "arms": [a0, a1, arm(3.0, Some(2.0))] }]),
    ));
    assert_eq!(rows, Some(vec![0, 1, 1]));
}

#[test]
fn hang_on_every_pole_for_a_structure_that_says_nothing_of_its_junctions() {
    assert_eq!(crosswalk_rows(&signal_world(serde_json::Value::Null)), None);
}
