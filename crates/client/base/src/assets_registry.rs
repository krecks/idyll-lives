//! The manifest stack: a port of web/src/assets/registry.ts (W0-018).
//!
//! No fetch and no module state: the caller hands over the manifests (already in `fetchManifests`' order: a manifest,
//! then its packs, depth first) and the text of `optimized.json`. `console.warn` goes to `warnings`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::assets_build::BuildQuery;
use crate::assets_types::{AssetEntry, AssetType, IconEntry, IconMode, Manifest, MaterialEntry};
use crate::url::Url;

/// `type` as the manifest writes it.
fn type_name(t: AssetType) -> &'static str {
    match t {
        AssetType::Model => "model",
        AssetType::Material => "material",
        AssetType::Icon => "icon",
        AssetType::Image => "image",
        AssetType::Sprite => "sprite",
        AssetType::Palette => "palette",
        AssetType::Character => "character",
    }
}

/// Resolves asset keys to entries. Manifests stack: later packs override earlier keys,
/// so new art can be dropped in without changing code or the base manifest.
#[derive(Debug, Default)]
pub struct AssetRegistry {
    /// Insertion order (a key set again keeps its place, as a `Map` does).
    entries: Vec<(String, AssetEntry)>,
    index: HashMap<String, usize>,
    warned: RefCell<HashSet<String>>,
    /// What `console.warn` was given, in order.
    warnings: RefCell<Vec<String>>,
}

impl AssetRegistry {
    /// `AssetRegistry.load` without the fetching: `manifests` in `fetchManifests`' order, the base manifest's first.
    pub fn from_manifests(build: &BuildQuery, manifests: &[(Url, Manifest)]) -> AssetRegistry {
        let mut registry = AssetRegistry::default();
        for (url, manifest) in manifests {
            for (key, entry) in manifest.entries.entries() {
                let below = registry.index.get(key).map(|&at| &registry.entries[at].1);
                let entry = extended(below, resolve_urls(build, entry, url));
                match registry.index.get(key) {
                    Some(&at) => registry.entries[at].1 = entry,
                    None => {
                        registry
                            .index
                            .insert(key.to_string(), registry.entries.len());
                        registry.entries.push((key.to_string(), entry));
                    }
                }
            }
        }
        // A model without a file draws nothing (a placed object, a box): said once per key, here.
        let mut said = Vec::new();
        for (key, entry) in &registry.entries {
            if let AssetEntry::Model(model) = entry
                && model.url.as_deref().is_none_or(str::is_empty)
            {
                said.push(format!("[assets] '{key}' has no model file"));
            }
        }
        registry.warnings.borrow_mut().extend(said);
        registry
    }

    /// The entry of `key` when it has type `t`; else a warning (once per key) and None.
    pub fn get(&self, key: &str, t: AssetType) -> Option<&AssetEntry> {
        let entry = self.index.get(key).map(|&at| &self.entries[at].1);
        if let Some(entry) = entry
            && entry.asset_type() == t
        {
            return Some(entry);
        }
        self.warn_once(
            key,
            &match entry {
                Some(e) => format!(
                    "is a {}, expected {}",
                    type_name(e.asset_type()),
                    type_name(t)
                ),
                None => "is missing".to_string(),
            },
        );
        None
    }

    /// Whether `key` exists with type `t` (no warning; for optional variants such as `model.sofa@modern`).
    pub fn has(&self, key: &str, t: AssetType) -> bool {
        self.index
            .get(key)
            .is_some_and(|&at| self.entries[at].1.asset_type() == t)
    }

    /// Every key with type `t` (the dev benches list models with it).
    pub fn keys(&self, t: AssetType) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, e)| e.asset_type() == t)
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Icons never fail: a missing key yields a neutral placeholder so the UI stays intact.
    pub fn icon(&self, key: &str) -> IconEntry {
        match self.get(key, AssetType::Icon) {
            Some(AssetEntry::Icon(icon)) => icon.clone(),
            _ => IconEntry {
                url: FALLBACK_ICON.to_string(),
                mode: Some(IconMode::Mask),
            },
        }
    }

    /// What `console.warn` was given so far, in order.
    pub fn warnings(&self) -> Vec<String> {
        self.warnings.borrow().clone()
    }

    /// Says `problem` about `key` once (a lookup made every frame would otherwise fill the console).
    fn warn_once(&self, key: &str, problem: &str) {
        if !self.warned.borrow_mut().insert(key.to_string()) {
            return;
        }
        self.warnings
            .borrow_mut()
            .push(format!("[assets] '{key}' {problem}"));
    }
}

/// The build's index of compressed copies (`optimized.json`; there is none on the dev server).
#[derive(Debug, Default)]
pub struct Optimized {
    /// Absolute source URL -> absolute URL of its compressed copy (both without the build query).
    optimized: HashMap<String, String>,
    /// Absolute source URL (without the build query) -> a hash of its contents (as the build encoded it).
    hashes: HashMap<String, String>,
}

/// `new URL(text, base).href`; the text itself where JavaScript would throw.
fn href(text: &str, base: &Url) -> String {
    Url::parse(text, Some(base)).map_or_else(|| text.to_string(), |u| u.href())
}

impl Optimized {
    /// `loadOptimized` over the text of `optimized.json` next to `base`; no index (or one that is not JSON) leaves
    /// both maps empty: everything loads from its source file.
    pub fn new(index_json: &str, base: &Url) -> Optimized {
        let mut out = Optimized::default();
        let Ok(serde_json::Value::Object(index)) = serde_json::from_str(index_json) else {
            return out;
        };
        if let Some(serde_json::Value::Object(files)) = index.get("files") {
            for (file, copy) in files {
                if let Some(copy) = copy.as_str() {
                    out.optimized.insert(href(file, base), href(copy, base));
                }
            }
        }
        if let Some(serde_json::Value::Object(hashes)) = index.get("hashes") {
            for (file, hash) in hashes {
                if let Some(hash) = hash.as_str() {
                    out.hashes.insert(href(file, base), hash.to_string());
                }
            }
        }
        out
    }

    /// The file to fetch for an asset URL: its compressed copy when the build made one.
    pub fn optimized_url(&self, build: &BuildQuery, url: &str) -> String {
        match self
            .optimized
            .get(&build.without_build(&href(url, &build.page)))
        {
            Some(copy) => build.with_build(copy),
            None => url.to_string(),
        }
    }

    /// A hash of the contents of the file at `url` (a source asset), as the build encoded it: the same
    /// from release to release while the file doesn't change. None where there's none (the dev server, a
    /// modder's pack, a file the build doesn't encode).
    pub fn content_hash(&self, build: &BuildQuery, url: &str) -> Option<String> {
        self.hashes
            .get(&build.without_build(&href(url, &build.page)))
            .cloned()
    }
}

/// A material's texture files, absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialTextures {
    pub texture: String,
    pub normal: Option<String>,
    pub arm: Option<String>,
}

/// A material's texture files: its albedo (`texture`) and the normal and ARM maps beside it, made
/// absolute (the manifest gives those relative to the albedo); None without a texture.
pub fn material_textures(entry: &MaterialEntry) -> Option<MaterialTextures> {
    let texture = entry.texture.as_deref().filter(|t| !t.is_empty())?;
    let base = Url::parse(texture, None);
    // `normal && new URL(normal, texture).href`: an empty text stays empty.
    let beside = |name: &Option<String>| {
        name.as_ref().map(|n| match (n.is_empty(), &base) {
            (false, Some(base)) => href(n, base),
            _ => n.clone(),
        })
    };
    Some(MaterialTextures {
        texture: texture.to_string(),
        normal: beside(&entry.normal),
        arm: beside(&entry.arm),
    })
}

/// A pack's model entry over the one it overrides: it keeps that one's `vary` unless it gives its
/// own, so packs needn't copy it (or let it go stale).
fn extended(below: Option<&AssetEntry>, entry: AssetEntry) -> AssetEntry {
    match (below, entry) {
        (Some(AssetEntry::Model(below)), AssetEntry::Model(mut model)) => {
            model.vary = model.vary.or(below.vary);
            AssetEntry::Model(model)
        }
        (_, entry) => entry,
    }
}

/// Makes file references (`url`, `far`, `texture`) absolute relative to the manifest that declared them, with the
/// query this build fetches them by (`with_build`).
fn resolve_urls(build: &BuildQuery, entry: &AssetEntry, base: &Url) -> AssetEntry {
    let fix = |text: &mut String| *text = build.with_build(&href(text, base));
    let mut out = entry.clone();
    match &mut out {
        AssetEntry::Model(m) => {
            m.url.iter_mut().for_each(fix);
            m.far.iter_mut().for_each(fix);
        }
        AssetEntry::Material(m) => m.texture.iter_mut().for_each(fix),
        AssetEntry::Icon(e) => fix(&mut e.url),
        AssetEntry::Image(e) => fix(&mut e.url),
        AssetEntry::Sprite(e) => fix(&mut e.url),
        AssetEntry::Character(e) => fix(&mut e.url),
        AssetEntry::Palette(_) => {}
    }
    out
}

/// The icon a missing key gets: a ring, as a `data:` URL (`encodeURIComponent` of the SVG).
pub const FALLBACK_ICON: &str = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%2024%2024%22%3E%3Ccircle%20cx%3D%2212%22%20cy%3D%2212%22%20r%3D%227%22%20fill%3D%22none%22%20stroke%3D%22%23000%22%20stroke-width%3D%222%22%2F%3E%3C%2Fsvg%3E";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::public_file;

    fn build() -> BuildQuery {
        BuildQuery::new(
            Some("b1".to_string()),
            Url::parse("http://localhost/", None).unwrap(),
        )
    }

    fn manifest(json: &str) -> Manifest {
        serde_json::from_str(json).unwrap()
    }

    fn base() -> Url {
        Url::parse("http://localhost/assets/manifest.json", None).unwrap()
    }

    #[test]
    fn fallback_icon_is_the_encoded_svg() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"7\" fill=\"none\" stroke=\"#000\" stroke-width=\"2\"/></svg>";
        let mut enc = String::from("data:image/svg+xml,");
        for b in svg.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                enc.push(b as char);
            } else {
                enc.push_str(&format!("%{b:02X}"));
            }
        }
        assert_eq!(FALLBACK_ICON, enc);
    }

    #[test]
    fn later_packs_override_and_keep_vary_and_order() {
        let m1 = manifest(
            r##"{"version":1,"entries":{"a":{"type":"model","url":"a.glb","far":"a.far.glb","vary":0.2},"b":{"type":"icon","url":"b.svg"},"n":{"type":"model"}}}"##,
        );
        let m2 = manifest(
            r##"{"version":1,"entries":{"a":{"type":"model","url":"p/a2.glb"},"c":{"type":"material","color":"#fff","texture":"t.png"}}}"##,
        );
        let url2 = Url::parse("http://localhost/assets/packs/x/manifest.json", None).unwrap();
        let r = AssetRegistry::from_manifests(&build(), &[(base(), m1), (url2, m2)]);
        let Some(AssetEntry::Model(a)) = r.get("a", AssetType::Model) else {
            panic!()
        };
        assert_eq!(
            a.url.as_deref(),
            Some("http://localhost/assets/packs/x/p/a2.glb?v=b1")
        );
        assert_eq!(a.vary, Some(0.2));
        assert_eq!(a.far, None);
        assert_eq!(r.keys(AssetType::Model), vec!["a", "n"]);
        let Some(AssetEntry::Material(c)) = r.get("c", AssetType::Material) else {
            panic!()
        };
        assert_eq!(
            c.texture.as_deref(),
            Some("http://localhost/assets/packs/x/t.png?v=b1")
        );
        assert_eq!(r.warnings(), vec!["[assets] 'n' has no model file"]);
        assert!(r.has("b", AssetType::Icon) && !r.has("b", AssetType::Model));
    }

    #[test]
    fn warns_once_per_key_and_icon_falls_back() {
        let r = AssetRegistry::from_manifests(&build(), &[]);
        assert!(r.get("x", AssetType::Model).is_none());
        assert!(r.get("x", AssetType::Model).is_none());
        assert_eq!(r.icon("x").url, FALLBACK_ICON);
        assert_eq!(r.warnings(), vec!["[assets] 'x' is missing"]);
    }

    #[test]
    fn optimized_index() {
        let b = build();
        let o = Optimized::new(
            r##"{"files":{"models/a.glb":"opt/a.glb"},"hashes":{"models/a.glb":"abc"}}"##,
            &base(),
        );
        let src = "http://localhost/assets/models/a.glb?v=b1";
        assert_eq!(
            o.optimized_url(&b, src),
            "http://localhost/assets/opt/a.glb?v=b1"
        );
        assert_eq!(o.content_hash(&b, src).as_deref(), Some("abc"));
        assert_eq!(o.optimized_url(&b, "other.glb"), "other.glb");
        assert_eq!(o.content_hash(&b, "other.glb"), None);
        assert_eq!(
            Optimized::new("<html>", &base()).content_hash(&b, src),
            None
        );
    }

    #[test]
    fn material_textures_resolve_beside_the_albedo() {
        let m: MaterialEntry = serde_json::from_str(r##"{"color":"#fff","texture":"http://localhost/t/a.png","normal":"a_n.png","arm":"../b/a_arm.png"}"##).unwrap();
        assert_eq!(
            material_textures(&m),
            Some(MaterialTextures {
                texture: "http://localhost/t/a.png".into(),
                normal: Some("http://localhost/t/a_n.png".into()),
                arm: Some("http://localhost/b/a_arm.png".into()),
            })
        );
        let none: MaterialEntry = serde_json::from_str(r##"{"color":"#fff"}"##).unwrap();
        assert_eq!(material_textures(&none), None);
    }

    /// The manifest and its packs, depth first, as `fetchManifests` gives them.
    fn stack(url: Url, out: &mut Vec<(Url, Manifest)>) {
        let path = url.pathname().trim_start_matches("/").to_string();
        let m: Manifest = serde_json::from_str(&public_file(&path)).unwrap();
        let packs = m.packs.clone().unwrap_or_default();
        out.push((url.clone(), m));
        for pack in packs {
            stack(Url::parse(&pack, Some(&url)).unwrap(), out);
        }
    }

    /// Values from `bun -e` (`AssetRegistry.load` over web/public, page http://localhost/, build `b1`).
    #[test]
    fn the_real_manifest_stacks() {
        let mut manifests = Vec::new();
        stack(base(), &mut manifests);
        let r = AssetRegistry::from_manifests(&build(), &manifests);
        for (t, n, first, last) in [
            (
                AssetType::Model,
                734,
                "model.tree",
                "model.fields.fingerpost",
            ),
            (
                AssetType::Icon,
                184,
                "icon.need.hunger",
                "icon.emotion.relaxed",
            ),
            (
                AssetType::Material,
                58,
                "material.wall",
                "material.window.clear",
            ),
            (AssetType::Palette, 6, "palette.skin", "palette.shoes"),
        ] {
            let keys = r.keys(t);
            assert_eq!(
                (keys.len(), keys[0].as_str(), keys[n - 1].as_str()),
                (n, first, last),
                "{t:?}"
            );
        }
        let model = |k: &str| match r.get(k, AssetType::Model) {
            Some(AssetEntry::Model(m)) => m.clone(),
            _ => panic!("{k}"),
        };
        let at = "http://localhost/assets/models/";
        let bush = model("model.bush");
        assert_eq!(
            bush.url.as_deref(),
            Some(&*format!("{at}plants/bush.glb?v=b1"))
        );
        assert_eq!(
            bush.far.as_deref(),
            Some(&*format!("{at}plants/bush.far.glb?v=b1"))
        );
        assert_eq!(bush.vary, Some(0.12));
        for (k, url) in [
            ("model.fridgeFrenchDoor", "kitchen/fridgeFrenchDoor.glb"),
            ("model.standMixer", "tabletop/standMixer.glb"),
            ("model.fields.fingerpost", "fields/fingerpost.glb"),
            ("model.sofa", "living/sofa.glb"),
        ] {
            let m = model(k);
            assert_eq!(m.url.as_deref(), Some(&*format!("{at}{url}?v=b1")), "{k}");
            assert_eq!(m.far, None, "{k}");
        }
        for (k, tex) in [
            ("material.wall", "wall_plaster"),
            ("material.floor", "floor_laminate"),
        ] {
            let Some(AssetEntry::Material(m)) = r.get(k, AssetType::Material) else {
                panic!("{k}")
            };
            assert_eq!(
                m.texture.as_deref(),
                Some(&*format!(
                    "http://localhost/assets/textures/{tex}/albedo.jpg?v=b1"
                ))
            );
            assert_eq!(m.normal.as_deref(), Some("normal.jpg"));
        }
        assert_eq!(
            r.icon("icon.need.hunger").url,
            "http://localhost/assets/icons/hunger.svg?v=b1"
        );
    }
}
