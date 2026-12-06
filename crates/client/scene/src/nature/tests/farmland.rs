//! Ported from web/tests/farmland.test.ts, the case that needs the landscape (`farmland.rs` has the rest): no crop's
//! colour on the ground where the town builds or a road runs.

use super::fixtures::plain;
use crate::environment::RGB;
use crate::farmland::{Crop, MARGIN};
use crate::nature::{Growth, LandscapeLayout};
use client_base::protocol_town::RoadPlan;
use serde_json::json;

#[test]
fn no_crop_or_hedge_shade_on_what_is_built_or_a_roads_verge() {
    // (The fixture's town with a country road along the edge of its fields, a band z 320 to 380 m.)
    let mut world = plain();
    let road: RoadPlan = serde_json::from_value(json!({ "points": [[250, 326], [530, 326]], "width": 7, "ends": ["join", "out"], "kind": "country" })).unwrap();
    world
        .meta
        .as_mut()
        .unwrap()
        .roads
        .as_mut()
        .unwrap()
        .push(road);
    let land = LandscapeLayout::new(&world, Growth::default());
    let painter = land.painter();
    // (The same land with no fields at all: its painter without a patchwork.)
    let bare = painter.without_fields();
    let pw = painter.patchwork().expect("fields");
    let (mut a, mut b) = (RGB::default(), RGB::default());
    let (mut verge, mut crop) = (0, 0);
    let mut x = 260.0;
    while x < 520.0 {
        let mut z = 316.0;
        while z < 380.0 {
            let at = pw.at(x, z);
            if pw.included(at.row, at.col) {
                let h = land.height_at(x, z);
                let lawn = [
                    painter.terrain_colour(x, z, h, &mut a),
                    bare.terrain_colour(x, z, h, &mut b),
                ];
                if (z - 326.0).abs() < 3.5 + 2.5 {
                    verge += 1;
                    assert!((lawn[0] - lawn[1]).abs() < 5e-7);
                    assert_eq!(a, b);
                } else if at.farmed
                    && at.crop != Crop::Pasture
                    && at.edge > MARGIN + 4.0
                    && land.distance_to_town(x, z) > 3.0
                {
                    crop += 1;
                    assert!((a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() > 0.01);
                }
            }
            z += 0.9;
        }
        x += 1.7;
    }
    assert!(verge > 100, "{verge}");
    assert!(crop > 100, "{crop}");
}
