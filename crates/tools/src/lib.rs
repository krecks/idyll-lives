//! The repo's command-line tools, one binary each under `src/bin/` (run them through the cargo
//! aliases in `.cargo/config.toml`, e.g. `cargo characters build`). Nothing here is shipped.

/// The checkout's root: this crate sits two below it.
pub fn repo_root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).unwrap_or(root)
}

pub mod art;
pub mod assets;
pub mod blendanalysis;
pub mod built;
pub mod characters;
pub mod checkglb;
pub mod chunks;
pub mod clipcheck;
pub mod colours;
pub mod content;
pub mod decoders;
pub mod download;
pub mod edges;
pub mod envconv;
pub mod facets;
pub mod fp16;
pub mod housesample;
pub mod int8;
pub mod licenses;
pub mod llmfetch;
pub mod llmslim;
pub mod mlpack;
pub mod mltts;
pub mod nbits;
pub mod ordered;
pub mod pbr;
pub mod pcg64;
pub mod pins;
pub mod review;
pub mod serve;
pub mod shots;
pub mod simtick;
pub mod site;
pub mod sounds;
pub mod species;
#[cfg(feature = "game")]
pub mod state;
pub mod tex;
pub mod texels;
pub mod transitions;
pub(crate) mod vec3;
pub mod version;
pub mod voicefetch;
pub mod wasmopt;
pub mod worldmap;
pub mod worldsample;
