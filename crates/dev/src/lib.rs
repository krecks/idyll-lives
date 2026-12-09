//! The repo's light commands, one binary each under `src/bin/` (run them through the cargo aliases in
//! `.cargo/config.toml`, e.g. `cargo serve`): nothing here builds on the simulation or the client's crates, so an
//! edit to those builds none of them again. The heavier tools are ll-tools (`crates/tools`). Nothing here is shipped.

/// The checkout's root: this crate sits two below it.
pub fn repo_root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).unwrap_or(root)
}

pub mod assets;
pub mod download;
pub mod fp16;
pub mod int8;
pub mod licenses;
pub mod llmfetch;
pub mod llmslim;
pub mod nbits;
pub mod pins;
pub mod serve;
pub mod site;
pub mod version;
pub mod voicefetch;

/// The JPEG codec `cargo assets` decodes with (ll-tools' texture scripts encode with it too).
pub mod tex {
    pub mod jpeg;
}
