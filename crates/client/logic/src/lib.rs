//! Small game and interface logic ported from web/src/game and web/src/ui. No browser code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).

pub mod bench_flags;
pub mod buy_catalog;
pub mod creator;
pub mod flat_build;
pub mod format;
pub mod game_controls;
pub mod game_state;
pub mod homes;
pub mod keys;
pub mod land_tools;
pub mod map_view;
pub mod new_game;
pub mod new_game_report;
pub mod open_lots;
pub mod place;
pub mod planner;
pub mod room_overlay;
pub mod speed;
pub mod stream_plan;
pub mod tag_layout;
pub mod town_small;
pub mod ui_updates;
pub mod walk_rules;

#[cfg(test)]
mod flow_tests;
