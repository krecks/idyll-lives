//! The nature tests: relief, the land survey (the cases that need the landscape), farmland (the ground's own colour),
//! grass and the job's render data, with a golden (`golden.json`).

mod bake;
mod farmland;
mod golden;
mod grass;
mod relief;
mod render_data;

use client_base::testing::lands as fixtures;

#[test]
fn woods_sectors_name_a_square_or_a_slice_round_the_town() {
    use crate::nature::layout::Sectors;
    assert_eq!(Sectors::Squares(10.0).sector(25.0, -5.0), "2:-1");
    let round = Sectors::Round { cx: 0.0, cz: 0.0 };
    assert_eq!(round.sector(1.0, 0.0), round.sector(5.0, 0.0));
    assert_ne!(round.sector(1.0, 0.0), round.sector(-1.0, 0.0));
}
