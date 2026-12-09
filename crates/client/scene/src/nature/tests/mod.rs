//! The nature tests: relief, the land survey (the cases that need the landscape), farmland (the ground's own colour),
//! grass and the job's render data, with a golden (`golden.json`).

mod bake;
mod farmland;
mod golden;
mod grass;
mod relief;
mod render_data;

use client_base::testing::lands as fixtures;
