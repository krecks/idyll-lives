//! World and town generation and the editors' rules, ported from web/src/game. Deterministic to the last bit. No browser code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).

pub mod bridges;
pub mod build;
pub mod built_surface;
pub mod centre;
pub mod country_cells;
pub mod country_router;
pub mod dense;
pub mod edit;
pub mod edit_history;
pub mod flats;
pub mod floorings;
pub mod footprints;
pub mod garage;
pub mod garden_fences;
pub mod housegen;
pub mod housegen_types;
pub mod household;
pub mod junctions;
#[cfg(any(test, feature = "test-support"))]
pub mod junctions_derive;
pub mod land;
pub mod land_bridges;
pub mod land_brush;
pub mod land_edit;
pub mod land_follow;
pub mod land_masks;
pub mod land_pieces;
pub mod macro_;
pub mod motorway;
pub mod oneway;
pub mod open_draft;
pub mod parking;
pub mod people;
pub mod place_lots;
pub mod places;
pub mod porch;
pub mod price;
pub mod proposal;
#[cfg(any(test, feature = "test-support"))]
pub mod shipped;
pub mod road_hierarchy_fixture;
pub mod roads;
pub mod roads_basics;
pub mod roads_index;
pub mod roads_query;
pub mod roads_shapes;
pub mod staff;
pub mod surfaces;
pub mod town;
pub mod town_check;
pub mod town_preview;
pub mod town_rides;
pub mod town_types;
pub mod uses;
pub mod wealth;
pub mod world;
pub mod world_code;
pub mod world_options;
