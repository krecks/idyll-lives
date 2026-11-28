//! Engine-free scene logic ported from web/src/render/shared: geometry, cameras, light by the hour, land and model data. No GPU code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).
// A port keeps the TS's shape: NaN-aware negated compares and min/max chains (clamp and `!(a < b)` differ on
// NaN), index loops over parallel arrays, and the TS's argument lists.
#![allow(
    clippy::manual_clamp,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::manual_range_contains
)]

pub mod birds;
pub mod box_grid;
pub mod build_fx;
pub mod camera;
pub mod camera_rig;
pub mod cars;
pub mod char_layout;
pub mod char_socials;
pub mod char_sway;
pub mod char_vehicles;
pub mod characters;
pub mod contact_shadow;
pub mod doors;
pub mod environment;
pub mod farmland;
pub mod flat_lids;
pub mod focus;
pub mod frame_clock;
pub mod geometry;
pub mod gltf_accessors;
pub mod ground_shade;
pub mod house;
pub mod idle;
pub mod image_processing;
pub mod items;
pub mod lamp_shadows;
pub mod land_bake;
pub mod land_veil;
pub mod lawn;
pub mod look;
pub mod math;
pub mod model_clips;
pub mod model_entry;
pub mod model_files;
pub mod model_parts_a;
pub mod model_parts_b;
pub mod nature;
pub mod object_motion;
pub mod objects;
pub mod orbit;
pub mod overview_camera;
pub mod pacing;
pub mod parked;
pub mod refresh;
pub mod roads;
pub mod room_light;
pub mod sky_map;
pub mod street;
pub mod template_cache;
pub mod town_camera;
pub mod town_view;
pub mod tune;
pub mod water_flow;
pub mod zones;
