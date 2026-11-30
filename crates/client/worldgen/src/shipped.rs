//! The shipped content, house templates and palettes, for the tests of the crates built on this one (feature
//! `test-support`): what `loadContent`, `templatesOf` and `AssetRegistry.load(manifest, [])` give the TS tests.

use std::sync::OnceLock;

use client_base::content_index::Content;
use client_base::testing;

use crate::housegen_types::object_infos;
use crate::household::Palettes;
use crate::town_types::Templates;

/// The shipped content, made once.
pub fn content() -> &'static Content {
    static C: OnceLock<Content> = OnceLock::new();
    C.get_or_init(|| Content::new(testing::merged_content()).expect("the shipped content"))
}

/// The shipped house templates (houses.json, housegen.json) with the content's object infos and tiles (`templatesOf`).
pub fn templates() -> &'static Templates {
    static T: OnceLock<Templates> = OnceLock::new();
    T.get_or_init(|| {
        let c = content();
        let mut t: Templates = serde_json::from_str(&testing::public_file("content/houses.json"))
            .expect("houses.json");
        t.r#gen = Some(
            serde_json::from_str(&testing::public_file("content/housegen.json"))
                .expect("housegen.json"),
        );
        t.info = Some(object_infos(c));
        t.lamp_tiles = Some(c.lamp_tiles);
        t.window_tiles = Some(c.window_tiles);
        t
    })
}

/// The base manifest's palettes (`AssetRegistry.load(manifest, [])`).
pub fn palettes() -> &'static Palettes {
    static P: OnceLock<Palettes> = OnceLock::new();
    P.get_or_init(|| {
        let m: serde_json::Value =
            serde_json::from_str(&testing::public_file("assets/manifest.json"))
                .expect("the manifest");
        let one = |k: &str| -> Vec<String> {
            m["entries"][k]["colors"]
                .as_array()
                .map_or(vec!["#CCCCCC".into()], |a| {
                    a.iter()
                        .map(|c| c.as_str().expect("a colour").to_string())
                        .collect()
                })
        };
        Palettes {
            skin: one("palette.skin"),
            hair: one("palette.hair"),
            eyes: one("palette.eyes"),
            outfit: one("palette.outfit"),
        }
    })
}
