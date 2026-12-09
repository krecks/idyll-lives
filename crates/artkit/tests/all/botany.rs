//! The perches: spreading none keeps none.

use artkit::math::V3;
use artkit::perch;

#[test]
fn spreading_no_perches_keeps_none() {
    let points = [V3::new(0.0, 0.0, 1.0), V3::new(1.0, 0.0, 0.0)];
    assert!(perch::spread(&points, 0, 0.45).is_empty());
}
