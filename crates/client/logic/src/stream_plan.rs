//! What to download first.

use std::collections::{HashMap, HashSet};

use client_base::assets_build::BuildQuery;
use client_base::assets_registry::{AssetRegistry, Optimized, material_textures};
use client_base::assets_types::{AssetEntry, AssetType};
use client_base::content_index::Content;
use client_base::pmath;
use client_base::protocol_build::ObjectPlacement;

/// The browser's globals the plan reads: `location.href` and `__BUILD_ID__` (`build`), and `optimized.json` (`optimized`).
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub build: &'a BuildQuery,
    pub optimized: &'a Optimized,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The birds' model keys (`model.bird.<species>`): fetched with the house.
const BIRD_MODELS: [&str; 5] = [
    "model.bird.blueTit",
    "model.bird.chaffinch",
    "model.bird.warbler",
    "model.bird.blackbird",
    "model.bird.collaredDove",
];

/// Garden dressing `natureDecor` may pick.
const NATURE: [&str; 16] = [
    "model.tree",
    "model.tree.maple",
    "model.tree.blossom",
    "model.tree.fruit",
    "model.tree.birch",
    "model.tree.magnolia",
    "model.tree.japaneseMaple",
    "model.tree.willow",
    "model.bush",
    "model.bush.flowering",
    "model.bush.small",
    "model.hedge",
    "model.garden.hydrangea",
    "model.garden.rosebush",
    "model.garden.lavender",
    "model.garden.boxwood",
];

/// Street props.
const STREET: [&str; 11] = [
    "model.street.bench",
    "model.street.planter",
    "model.street.flowerTub",
    "model.street.sign",
    "model.street.taxiSign",
    "model.street.parkingSign",
    "model.busStop",
    "model.street.pot",
    "model.street.pathLight",
    "model.litterBin",
    "model.street.flowers",
];

fn in_view(o: &ObjectPlacement, view: Option<&Rect>) -> bool {
    let Some(view) = view else { return true };
    let x = o.x + o.w / 2.0;
    let z = o.z + o.d / 2.0;
    x >= view.x && z >= view.z && x <= view.x + view.w && z <= view.z + view.d
}

/// A model's file as its entry names it (what a build loads); None if there's none (an empty text counts as none, as
/// every caller tests it for truth).
fn model_file(assets: &AssetRegistry, key: &str) -> Option<String> {
    if !assets.has(key, AssetType::Model) {
        return None;
    }
    match assets.get(key, AssetType::Model) {
        Some(AssetEntry::Model(m)) => m.url.clone().filter(|u| !u.is_empty()),
        _ => None,
    }
}

/// A model's file as it's downloaded.
fn model_url(files: Files, assets: &AssetRegistry, key: &str) -> Option<String> {
    model_file(assets, key).map(|url| files.optimized.optimized_url(files.build, &url))
}

/// The model key of an object's def.
fn def_model(content: &Content, def: &str) -> String {
    content
        .object(def)
        .map_or_else(|| format!("model.{def}"), |d| d.model.clone())
}

/// An insertion-ordered set of URLs.
#[derive(Default)]
struct UrlSet {
    list: Vec<String>,
    seen: HashSet<String>,
}

impl UrlSet {
    fn add(&mut self, url: &str) {
        if self.seen.insert(url.to_string()) {
            self.list.push(url.to_string());
        }
    }
}

/// Every game's files, whatever its world: surfaces, the garden, the street, the residents and the catalog's and held items' models.
pub fn game_data_urls(files: Files, content: &Content, assets: &AssetRegistry) -> Vec<String> {
    let (home, rest) = game_asset_plan(files, content, assets, &[], None, &[]);
    [home, rest].concat()
}

/// The viewed house's files, and everything else this session may fetch (`(home, rest)`). `warm`: the lots the
/// renderer's warm-up builds behind the loading screen: their things come with
/// the house too, fetched together rather than one lot's after another's as each is built.
pub fn game_asset_plan(
    files: Files,
    content: &Content,
    assets: &AssetRegistry,
    objects: &[ObjectPlacement],
    view: Option<&Rect>,
    warm: &[Rect],
) -> (Vec<String>, Vec<String>) {
    let mut home = UrlSet::default();
    let mut all = UrlSet::default();

    let add_home = |home: &mut UrlSet, all: &mut UrlSet, url: Option<String>| {
        if let Some(url) = url.filter(|u| !u.is_empty()) {
            all.add(&url);
            home.add(&url);
        }
    };

    // Surfaces (walls, floors, furniture finishes) and the residents. Normal and ARM maps sit
    // next to the albedo (`materialTextures`), as the renderer loads them.
    for key in assets.keys(AssetType::Material) {
        let Some(AssetEntry::Material(m)) = assets.get(&key, AssetType::Material) else {
            continue;
        };
        let Some(textures) = material_textures(m) else {
            continue;
        };
        for url in [Some(textures.texture), textures.normal, textures.arm]
            .into_iter()
            .flatten()
        {
            if url.is_empty() {
                continue;
            }
            let file = files
                .optimized
                .optimized_url(files.build, &files.build.with_build(&url));
            all.add(&file);
            home.add(&file);
        }
    }
    for key in NATURE.iter().chain(&STREET).chain(&BIRD_MODELS) {
        add_home(&mut home, &mut all, model_url(files, assets, key));
    }
    // The rig and every character set are `character` entries, not models (`model.sim` is one too).
    for key in assets.keys(AssetType::Character) {
        let url = match assets.get(&key, AssetType::Character) {
            Some(AssetEntry::Character(c)) => Some(c.url.clone()),
            _ => None,
        };
        add_home(&mut home, &mut all, url);
    }

    // Furniture in the viewed lot and the lots warmed up (the rest of the town streams after Play).
    for o in objects {
        let Some(url) = model_url(files, assets, &def_model(content, &o.def)) else {
            continue;
        };
        all.add(&url);
        if in_view(o, view) || warm.iter().any(|lot| in_view(o, Some(lot))) {
            home.add(&url);
        }
    }

    // The catalog's pictures are built from these models after the stream settles, and cooking
    // brings held items in from theirs.
    for def in &content.shop {
        if let Some(url) = model_url(files, assets, &def.model) {
            all.add(&url);
        }
    }
    for item in &content.items {
        if let Some(model) = &item.model
            && !model.is_empty()
            && let Some(url) = model_url(files, assets, model)
        {
            all.add(&url);
        }
    }

    let rest = all
        .list
        .into_iter()
        .filter(|url| !home.seen.contains(url))
        .collect();
    (home.list, rest)
}

/// How soon each model file of the town's things should stream in, by where the camera is (the open
/// world's priorities): 0 for the focus lot's (`view`), 1 and up
/// for those in the chunks streamed in round the camera (`watch`), 2 and up for the rest, nearer
/// first within each. Keyed as the stream keys its files (without the build's query). `objects`: the world's, in order.
pub fn stream_ranks<'a>(
    files: Files,
    content: &Content,
    assets: &AssetRegistry,
    objects: impl IntoIterator<Item = &'a ObjectPlacement>,
    view: Option<&Rect>,
    watch: Option<&Rect>,
) -> HashMap<String, f64> {
    let mut ranks: HashMap<String, f64> = HashMap::new();
    let (cx, cz) = match (watch, view) {
        (Some(w), _) => (w.x + w.w / 2.0, w.z + w.d / 2.0),
        (None, Some(v)) => (v.x + v.w / 2.0, v.z + v.d / 2.0),
        _ => (0.0, 0.0),
    };
    let mut urls: HashMap<&str, Option<String>> = HashMap::new();
    for o in objects {
        let url = urls
            .entry(o.def.as_str())
            .or_insert_with(|| model_url(files, assets, &def_model(content, &o.def)));
        let Some(url) = url else { continue };
        let d = pmath::hypot(o.x - cx, o.z - cz) / 10_000.0;
        let rank = if view.is_some() && in_view(o, view) {
            0.0
        } else if watch.is_some() && in_view(o, watch) {
            1.0 + d
        } else {
            2.0 + d
        };
        let k = files.build.without_build(url);
        if rank < ranks.get(&k).copied().unwrap_or(f64::INFINITY) {
            ranks.insert(k, rank);
        }
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::assets_types::Manifest;
    use client_base::url::Url;

    fn setup() -> (BuildQuery, Optimized, AssetRegistry, Content) {
        let page = Url::parse("https://game.test/", None).unwrap();
        let build = BuildQuery::new(None, page.clone());
        let mut keys: Vec<String> = ["chair", "table", "bed", "lamp", "sofa"]
            .iter()
            .map(|d| format!("model.{d}"))
            .collect();
        keys.extend(BIRD_MODELS.iter().map(|k| k.to_string()));
        let entries: Vec<String> = keys
            .iter()
            .map(|k| {
                format!(r#""{k}":{{"type":"model","url":"https://game.test/assets/{k}.glb"}}"#)
            })
            .collect();
        let manifest: Manifest = serde_json::from_str(&format!(
            r#"{{"version":1,"entries":{{{}}}}}"#,
            entries.join(",")
        ))
        .unwrap();
        let assets = AssetRegistry::from_manifests(&build, &[(page, manifest)]);
        let mut content = Content::new(client_base::testing::merged_content()).unwrap();
        content.shop.clear();
        content.items.clear();
        (build, Optimized::default(), assets, content)
    }

    fn at(def: &str, x: f64, z: f64) -> ObjectPlacement {
        serde_json::from_str(&format!(
            r#"{{"id":0,"def":"{def}","x":{x},"z":{z},"rot":0,"w":1,"d":1,"quality":1,"sellValue":null}}"#
        ))
        .unwrap()
    }

    fn file(def: &str) -> String {
        format!("https://game.test/assets/model.{def}.glb")
    }

    #[test]
    fn the_garden_birds_models_come_with_the_house() {
        let (build, optimized, assets, content) = setup();
        let files = Files {
            build: &build,
            optimized: &optimized,
        };
        let (home, _) = game_asset_plan(files, &content, &assets, &[], None, &[]);
        for key in BIRD_MODELS {
            assert!(home.contains(&format!("https://game.test/assets/{key}.glb")));
        }
    }

    #[test]
    fn the_warm_up_lots_things_come_with_the_house_the_rest_after() {
        let (build, optimized, assets, content) = setup();
        let files = Files {
            build: &build,
            optimized: &optimized,
        };
        let objects = [
            at("chair", 1.0, 1.0),
            at("table", 50.0, 50.0),
            at("bed", 200.0, 5.0),
        ];
        let view = Rect {
            x: 0.0,
            z: 0.0,
            w: 10.0,
            d: 10.0,
        };
        let (home, rest) = game_asset_plan(files, &content, &assets, &objects, Some(&view), &[]);
        assert!(home.contains(&file("chair")));
        assert!(rest.contains(&file("table")) && rest.contains(&file("bed")));
        let warm = [Rect {
            x: 45.0,
            z: 45.0,
            w: 10.0,
            d: 10.0,
        }];
        let (home, rest) = game_asset_plan(files, &content, &assets, &objects, Some(&view), &warm);
        assert!(home.contains(&file("chair")) && home.contains(&file("table")));
        assert_eq!(rest, vec![file("bed")]);
    }
}
