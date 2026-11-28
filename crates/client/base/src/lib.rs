//! The client's shared ground: exact maths, wire and content shapes, settings and save rules. No browser code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).

pub mod assets_build;
pub mod assets_registry;
pub mod assets_types;
pub mod chunks;
pub mod content_index;
pub mod content_types_a;
pub mod content_types_b;
pub mod household_types;
pub mod js;
pub mod lens;
pub mod noise;
pub mod pmath;
pub mod protocol_build;
pub mod protocol_command;
pub mod protocol_town;
pub mod protocol_ui;
pub mod protocol_world;
pub mod protocol_worker;
pub mod quality;
pub mod render_types;
pub mod resolution;
pub mod road_kinds;
pub mod saves_rules;
pub mod settings;
pub mod snapshot_layout;
pub mod storeys;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod url;
pub mod voices;
