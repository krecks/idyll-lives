//! The artkit tests, in one binary: each file here is a module of them, `common` their shared fixtures.
//! Run one file's tests with a filter, `cargo test -p artkit --test all api_cut::`.

mod common;

mod api_cut;
mod api_family;
mod api_macros;
mod api_misc;
mod bevel;
mod botany;
mod botany_plants;
mod carve;
mod clips;
mod decimate;
mod eased;
mod forms_object_of;
mod glb_no_material;
mod glb_read;
mod kit_cuts;
mod kit_packs;
mod numbers;
mod place;
mod soft;
mod unit_normals;
mod validate;
mod weld;
