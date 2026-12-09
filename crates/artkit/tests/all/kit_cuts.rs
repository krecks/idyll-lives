//! `kit::recessed_box`, which no shipped family calls (the shipped models are held byte for byte by `cargo art
//! --all --check`): an oven's carcass with its cavity reaching out of the front.

use artkit::kit::{self, RecessedBox};
use artkit::materials::Mat;
use artkit::place::GameFrame;
use artkit::scene;

#[test]
fn a_recessed_box_is_hollowed_and_lined() {
    scene::reset();
    let body = Mat::new("body", "#FFFFFF", "satin");
    let lining = Mat::new("lining", "#202020", "matte");
    let made = kit::recessed_box(
        &GameFrame::new(0.0),
        "carcass",
        0.6,
        0.8,
        0.6,
        (0.0, 0.4, 0.0),
        body,
        (0.5, 0.4, 0.5),
        (0.0, 0.45, 0.1),
        RecessedBox {
            lining: Some(lining),
            ..RecessedBox::default()
        },
    );
    let mesh = made.read(|o| o.mesh.clone());
    assert_eq!(mesh.mats.len(), 2);
    // The cavity's back corners lie inside the box on every axis.
    let (lo, hi) = mesh
        .verts
        .iter()
        .fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
            let p = [p[0] as f64, p[1] as f64, p[2] as f64];
            (
                [0, 1, 2].map(|k| lo[k].min(p[k])),
                [0, 1, 2].map(|k| hi[k].max(p[k])),
            )
        });
    let inside = mesh
        .verts
        .iter()
        .filter(|p| (0..3).all(|k| (p[k] as f64) > lo[k] + 1e-4 && (p[k] as f64) < hi[k] - 1e-4))
        .count();
    assert_eq!(inside, 4, "points inside the box: {inside}");
}
