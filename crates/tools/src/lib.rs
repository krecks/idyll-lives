//! The repo's command-line tools, one binary each under `src/bin/` (run them through the cargo
//! aliases in `.cargo/config.toml`, e.g. `cargo characters build`). Nothing here is shipped.

/// The checkout's root: this crate sits two below it.
pub fn repo_root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).unwrap_or(root)
}

// The light commands' modules the tools here use too (`crates/dev`).
pub use ll_dev::{download, fp16};

pub mod art;
pub mod blendanalysis;
pub mod built;
pub mod characters;
pub mod checkglb;
pub mod clipcheck;
pub mod colours;
pub mod content;
pub mod edges;
pub mod envconv;
pub mod facets;
pub mod housesample;
pub mod mlpack;
pub mod mltts;
pub mod ordered;
pub mod pbr;
pub mod pcg64;
pub mod review;
pub mod shots;
pub mod simtick;
pub mod sounds;
pub mod species;
#[cfg(feature = "game")]
pub mod state;
pub mod tex;
pub mod texels;
pub mod transitions;
pub(crate) mod vec3;
pub mod worldmap;
pub mod worldsample;
