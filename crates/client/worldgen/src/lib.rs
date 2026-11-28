//! World and town generation and the editors' rules, ported from web/src/game. Deterministic to the last bit. No browser code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).

pub mod country_cells;
pub mod edit_history;
pub mod floorings;
pub mod footprints;
pub mod garage;
pub mod housegen_types;
pub mod junctions;
pub mod land;
pub mod land_brush;
pub mod land_masks;
pub mod land_pieces;
pub mod oneway;
pub mod open_draft;
pub mod porch;
pub mod road_hierarchy_fixture;
pub mod roads;
pub mod roads_basics;
pub mod roads_index;
pub mod roads_query;
pub mod roads_shapes;
pub mod surfaces;
pub mod town_types;
pub mod uses;
pub mod wealth;
pub mod world_code;
pub mod world_options;
