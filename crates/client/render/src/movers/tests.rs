//! `signalHeads.test.ts`: the traffic lights' draws.

use super::*;
use client_base::testing::sim_layout;
use std::cell::Cell;
use std::rc::Rc;

/// Two heads, the first showing `first` (the sim's state), the second red.
fn snapshot(layout: &SnapshotLayout, first: f64) -> Vec<f32> {
    let f = layout.light.as_ref().unwrap();
    let mut snap = vec![0.0f32; layout.capacity as usize];
    snap[layout.header.light_count.unwrap() as usize] = 2.0;
    for (k, [x, z, state]) in [[10.0, 20.0, first], [30.0, 40.0, f.states.red]].into_iter().enumerate() {
        let o = (layout.light_base.unwrap() + k as f64 * layout.light_stride.unwrap()) as usize;
        for (at, v) in [(f.shown, 1.0), (f.x, x), (f.z, z), (f.yaw, 0.0), (f.state, state)] {
            snap[o + at as usize] = v as f32;
        }
    }
    snap
}

#[test]
fn a_lamp_changing_lights_the_glow_where_its_pole_stands_not_looking_the_ground_up_again() {
    let layout = sim_layout();
    let states = layout.light.as_ref().unwrap().states.clone();
    let mut signals = Signals::new();
    // (The model as `load` builds it: no far version, no pedestrians' head.)
    signals.set_model(false, false);
    let looks = Rc::new(Cell::new(0));
    let l = looks.clone();
    signals.set_ground(Some(Box::new(move |x, _| {
        l.set(l.get() + 1);
        x / 10.0
    })));
    assert!(signals.update(&snapshot(&layout, states.green), &layout, false));
    assert_eq!(looks.get(), 2);
    looks.set(0);
    assert!(signals.update(&snapshot(&layout, states.amber), &layout, false));
    assert_eq!(looks.get(), 0);
    // The first head's amber glow where its pole stands, on the ground there (1 m up at x 10).
    let d = &signals.draws;
    assert_eq!(d.glows[usize::from(client_scene::street::signals::AMBER)], vec![d.near[0]]);
    assert!((d.near[0][13] - 1.0).abs() < 1e-6);
}
