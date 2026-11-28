//! What the ported tests share: the game's files as they ship. Built for this crate's own tests and, for the other
//! client crates' tests, with the `test-support` feature (their dev-dependency turns it on).

use std::path::PathBuf;
use std::sync::OnceLock;

/// A file under `web/public`, as text: `public_file("content/housegen.json")`.
pub fn public_file(path: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public")
        .join(path);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// The shipped content, `content/base.json` merged with the files it includes: the JSON text the content index is
/// made from (`web/tests/support/content.ts` `loadContent`). Merged by the simulation's own merge, which sorts every
/// object's keys: a test that depends on the order of the keys of a content object cannot use it.
pub fn merged_content() -> &'static str {
    static MERGED: OnceLock<String> = OnceLock::new();
    MERGED.get_or_init(|| {
        let base = public_file("content/base.json");
        let includes: Vec<String> = serde_json::from_str::<serde_json::Value>(&base)
            .ok()
            .and_then(|file| file.get("include").cloned())
            .and_then(|list| serde_json::from_value(list).ok())
            .unwrap_or_default();
        let parts: Vec<String> = includes
            .iter()
            .map(|name| public_file(&format!("content/{name}")))
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        sim_core::pack::merge_content(&base, &parts).expect("the shipped content merges")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_content_merges() {
        let content: serde_json::Value = serde_json::from_str(merged_content()).unwrap();
        assert!(
            content["needs"]
                .as_array()
                .is_some_and(|needs| !needs.is_empty())
        );
        assert!(
            content["objects"]
                .as_array()
                .is_some_and(|objects| objects.len() > 100)
        );
        assert!(content.get("include").is_none());
    }
}
