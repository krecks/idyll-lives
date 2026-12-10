//! The children's entry points, called through their paths.
use super::*;

#[test]
fn infill_marks_one_spot_in_the_middle_of_a_lone_painted_cell() {
    let spots = infill::infill_spots(&[code(UseKind::Homes)], 1, 1, &[]);
    assert_eq!(spots, vec![fill::cell_mid(0, 1)]);
    assert!(infill::infill_spots(&[code(UseKind::Homes)], 1, 1, &[vec![0]]).is_empty());
}
