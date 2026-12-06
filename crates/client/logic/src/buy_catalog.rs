//! What a catalog item is worth: a port of web/src/ui/buy/catalog.ts (W0-115).
//!
//! What a catalog item is worth to a household, distilled from its content definition:
//! the needs it fills, the skills it trains, the feelings it can give and what each use
//! costs. (The TS caches a summary per object; here `summarize` computes it each time.)

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use client_base::assets_registry::AssetRegistry;
use client_base::assets_types::{AssetEntry, AssetType};
use client_base::content_index::Content;
use client_base::content_types_a::NeedDef;
use client_base::content_types_a::{InteractionDef, ObjectDef};
use client_base::content_types_b::TraitDef;
use client_base::js::{self, Record};
use client_base::protocol_build::PartColors;
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq)]
pub struct NeedBoost {
    pub need: NeedDef,
    /// Need gained over one use (0..1 of the bar). Negative for drains.
    pub per_use: f64,
    /// The same gain per hour of use.
    pub per_hour: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeelingInfo {
    pub id: String,
    pub label: String,
    /// Emotion icon asset key, if the feeling carries an emotion.
    pub icon: Option<String>,
    /// Skill needed to get it (with `min_skill`), if any.
    pub skill: Option<String>,
    pub min_skill: f64,
    /// Interaction that gives it.
    pub from: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActionInfo {
    pub label: String,
    pub minutes: f64,
    pub cost: f64,
    pub skill: Option<String>,
}

/// `{ skill, perHour }`.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillTrain {
    pub skill: String,
    pub per_hour: f64,
}

/// `{ min, max }`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseCost {
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemSummary {
    /// Needs it fills, strongest first (best interaction per need).
    pub boosts: Vec<NeedBoost>,
    /// Needs it drains (e.g. a workout costs hygiene).
    pub drains: Vec<NeedBoost>,
    /// Skills it trains, levels per hour, strongest first.
    pub trains: Vec<SkillTrain>,
    /// Skills that make it better (bigger gains per level).
    pub better_with: Vec<String>,
    pub feelings: Vec<FeelingInfo>,
    pub actions: Vec<ActionInfo>,
    /// Lowest and highest per-use cost of its paid interactions; None if all are free.
    pub use_cost: Option<UseCost>,
    pub slots: f64,
    /// Lower-case text the search box matches against.
    pub haystack: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FeelingDef {
    pub id: String,
    pub label: String,
    pub emotion: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawEffects {
    tag_preference: Option<HashMap<String, f64>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawTrait {
    id: String,
    effects: Option<RawEffects>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawContent {
    feelings: Option<Vec<FeelingDef>>,
    traits: Option<Vec<RawTrait>>,
}

#[derive(Default)]
struct RawIndex {
    source: Option<String>,
    /// Where the indexed text was (address, length): the same `Content` again skips comparing its megabytes (Build
    /// mode's catalog asks for every tile it builds). shortcut: another text of the same length at a freed text's
    /// address is taken as that text; compare a content generation instead if contents ever change in a page.
    at: (usize, usize),
    feelings: HashMap<String, FeelingDef>,
    likes: HashMap<String, HashMap<String, f64>>,
}

thread_local! {
    static RAW: RefCell<RawIndex> = RefCell::new(RawIndex::default());
}

/// Indexes what the `Content` class doesn't: feelings, and trait tag preferences (packs patched in).
fn raw<R>(content: &Content, f: impl FnOnce(&RawIndex) -> R) -> R {
    RAW.with(|cell| {
        let mut index = cell.borrow_mut();
        let at = (content.json.as_ptr() as usize, content.json.len());
        if index.at != at && index.source.as_deref() != Some(content.json.as_str()) {
            index.source = Some(content.json.clone());
            match serde_json::from_str::<RawContent>(&content.json) {
                Ok(file) => {
                    // A Map keeps the last of a repeated key.
                    index.feelings = file
                        .feelings
                        .unwrap_or_default()
                        .into_iter()
                        .map(|m| (m.id.clone(), m))
                        .collect();
                    index.likes = file
                        .traits
                        .unwrap_or_default()
                        .into_iter()
                        .map(|t| {
                            (
                                t.id,
                                t.effects.and_then(|e| e.tag_preference).unwrap_or_default(),
                            )
                        })
                        .collect();
                }
                Err(_) => {
                    index.feelings = HashMap::new();
                    index.likes = HashMap::new();
                }
            }
        }
        index.at = at;
        f(&index)
    })
}

/// Feeling definitions from the raw content.
pub fn feeling_def(content: &Content, id: &str) -> Option<FeelingDef> {
    raw(content, |r| r.feelings.get(id).cloned())
}

/// How much a resident with these traits is drawn to an item (best interaction; 1 = neutral).
pub fn appeal(content: &Content, def: &ObjectDef, traits: &[String]) -> f64 {
    raw(content, |r| {
        let mut best: f64 = 1.0;
        for it in &def.interactions {
            let mut pull = 1.0;
            for t in traits {
                let Some(prefs) = r.likes.get(t) else {
                    continue;
                };
                // (As sim-core `Modifiers::preference`: the product over its tags, each once, of every trait's preference.)
                let mut seen: HashSet<&str> = HashSet::new();
                for tag in it.tags.iter().flatten() {
                    if seen.insert(tag.as_str()) {
                        pull *= prefs.get(tag).copied().unwrap_or(1.0);
                    }
                }
            }
            best = best.max(pull);
        }
        best
    })
}

/// From this pull on, a resident "loves" an item (their traits make it at least twice as tempting).
pub const LOVES: f64 = 2.0;

/// A resident as `loversOf` reads one: `{ name, traits }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Resident {
    pub name: String,
    pub traits: Vec<String>,
}

/// First names of the residents who love an item: it comes from one of their personalities'
/// collections, or their traits make it far more tempting than usual.
pub fn lovers_of(content: &Content, def: &ObjectDef, residents: &[Resident]) -> Vec<String> {
    let collection = collection_of(content, def).map(|t| t.id.as_str());
    residents
        .iter()
        .filter(|r| {
            collection.is_some_and(|c| r.traits.iter().any(|t| t == c))
                || appeal(content, def, &r.traits) >= LOVES
        })
        .map(|r| r.name.split(' ').next().unwrap_or("").to_string())
        .collect()
}

/// The personality collection an item comes from (`bookworm.readingNook` → Bookworm), if any.
pub fn collection_of<'a>(content: &'a Content, def: &ObjectDef) -> Option<&'a TraitDef> {
    match def.id.find('.') {
        Some(dot) if dot > 0 => content.trait_(&def.id[..dot]),
        _ => None,
    }
}

/// Whether the player can give an item colours of their own: its model has parts to paint (`paint`).
pub fn paintable(assets: &AssetRegistry, def: &ObjectDef) -> bool {
    match assets.get(&def.model, AssetType::Model) {
        Some(AssetEntry::Model(m)) => m.paint.as_ref().is_some_and(|p| !p.is_empty()),
        _ => false,
    }
}

/// `/^#[0-9a-f]{6}$/i`.
fn is_hex_colour(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Colours as commands send them (0xRRGGBB by part) from `#rrggbb`; what isn't a colour is left out.
pub fn color_values(colors: Option<&PartColors>) -> Record<f64> {
    let mut out = Record::new();
    if let Some(colors) = colors {
        for (part, hex) in colors.entries() {
            if is_hex_colour(hex) {
                out.set(part, js::parse_int(&hex[1..], 16));
            }
        }
    }
    out
}

/// `colors` with `part` as `color` (None: as made); None when nothing is left coloured.
pub fn with_color(
    colors: Option<&PartColors>,
    part: &str,
    color: Option<&str>,
) -> Option<PartColors> {
    let mut next = colors.cloned().unwrap_or_default();
    match color {
        Some(c) if !c.is_empty() => next.set(part, c.to_string()),
        _ => {
            next.remove(part);
        }
    }
    if next.is_empty() { None } else { Some(next) }
}

/// How long one use takes: a recipe's steps (it has no `minutes` of its own), or fetching food and eating it.
fn minutes_of(content: &Content, it: &InteractionDef) -> f64 {
    if let Some(recipe) = it.recipe.as_deref().filter(|r| !r.is_empty()) {
        return content
            .recipes
            .iter()
            .find(|r| r.id == recipe)
            .map(|r| r.steps.iter().fold(0.0, |t, s| t + s.minutes))
            .unwrap_or(0.0);
    }
    it.minutes + it.eat.as_ref().map_or(0.0, |e| e.minutes)
}

/// Sets `id` in an insertion-ordered list of `(id, value)`; a key set again keeps its place.
fn set_boost(list: &mut Vec<(String, NeedBoost)>, id: &str, entry: NeedBoost) {
    match list.iter_mut().find(|(k, _)| k == id) {
        Some(slot) => slot.1 = entry,
        None => list.push((id.to_string(), entry)),
    }
}

pub fn summarize(content: &Content, def: &ObjectDef) -> ItemSummary {
    let mut best: Vec<(String, NeedBoost)> = Vec::new();
    let mut worst: Vec<(String, NeedBoost)> = Vec::new();
    let mut trains: Vec<(String, f64)> = Vec::new();
    let mut better_with: Vec<String> = Vec::new();
    let mut feelings: Vec<FeelingInfo> = Vec::new();
    let mut costs: Vec<f64> = Vec::new();
    for it in &def.interactions {
        let hours = minutes_of(content, it).max(1.0) / 60.0;
        for (id, &v) in it.effects.iter().flatten() {
            let Some(need) = content.needs.iter().find(|n| &n.id == id) else {
                continue;
            };
            if v == 0.0 {
                continue;
            }
            let entry = NeedBoost {
                need: need.clone(),
                per_use: v,
                per_hour: v / hours,
            };
            let best_use = best
                .iter()
                .find(|(k, _)| k == id)
                .map_or(0.0, |(_, b)| b.per_use);
            if v > 0.0 && v > best_use {
                set_boost(&mut best, id, entry.clone());
            }
            let worst_use = worst
                .iter()
                .find(|(k, _)| k == id)
                .map_or(0.0, |(_, b)| b.per_use);
            if v < 0.0 && v < worst_use {
                set_boost(&mut worst, id, entry);
            }
        }
        for (s, &v) in it.skills.iter().flatten() {
            if v > 0.0 {
                match trains.iter_mut().find(|(k, _)| k == s) {
                    Some(slot) => slot.1 = slot.1.max(v),
                    None => trains.push((s.clone(), 0.0f64.max(v))),
                }
            }
        }
        if let Some(skill) = it.skill.as_deref().filter(|s| !s.is_empty())
            && !better_with.iter().any(|b| b == skill)
        {
            better_with.push(skill.to_string());
        }
        if let Some(cost) = it.cost
            && cost > 0.0
        {
            costs.push(cost);
        }
        if let Some(feeling) = it.feeling.as_deref().filter(|f| !f.is_empty())
            && !feelings.iter().any(|f| f.id == feeling)
        {
            let m = feeling_def(content, feeling);
            let min_skill = it.feeling_min_skill.unwrap_or(0.0);
            let icon = m
                .as_ref()
                .and_then(|m| m.emotion.as_deref())
                .filter(|e| !e.is_empty())
                .and_then(|e| content.emotion(Some(e)))
                .map(|e| e.icon.clone())
                .filter(|i| !i.is_empty());
            feelings.push(FeelingInfo {
                id: feeling.to_string(),
                label: m
                    .as_ref()
                    .map(|m| m.label.clone())
                    .unwrap_or_else(|| feeling.to_string()),
                icon,
                skill: if min_skill != 0.0 && !min_skill.is_nan() {
                    it.skill.clone()
                } else {
                    None
                },
                min_skill,
                from: it.label.clone(),
            });
        }
    }

    let skill_label = |id: &str| -> String {
        content
            .skill(id)
            .map_or_else(|| id.to_string(), |s| s.label.clone())
    };
    let category = content
        .buy_categories
        .iter()
        .find(|c| Some(&c.id) == def.category.as_ref())
        .map(|c| c.label.clone())
        .unwrap_or_default();
    let collection = collection_of(content, def)
        .map(|t| t.label.clone())
        .unwrap_or_default();

    let mut boosts: Vec<NeedBoost> = best.into_iter().map(|(_, b)| b).collect();
    boosts.sort_by(|a, b| {
        (b.per_use - a.per_use)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut drains: Vec<NeedBoost> = worst.into_iter().map(|(_, b)| b).collect();
    drains.sort_by(|a, b| {
        (a.per_use - b.per_use)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    trains.sort_by(|a, b| {
        (b.1 - a.1)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let trains: Vec<SkillTrain> = trains
        .into_iter()
        .map(|(skill, per_hour)| SkillTrain { skill, per_hour })
        .collect();

    let mut parts: Vec<String> = vec![
        def.name.clone(),
        def.description.clone().unwrap_or_default(),
        category,
        collection,
    ];
    parts.extend(boosts.iter().map(|b| b.need.label.clone()));
    parts.extend(trains.iter().map(|t| skill_label(&t.skill)));
    parts.extend(better_with.iter().map(|s| skill_label(s)));
    parts.extend(feelings.iter().map(|f| f.label.clone()));
    parts.extend(def.interactions.iter().map(|it| it.label.clone()));

    ItemSummary {
        boosts,
        drains,
        trains,
        better_with,
        feelings,
        actions: def
            .interactions
            .iter()
            .map(|it| ActionInfo {
                label: it.label.clone(),
                minutes: minutes_of(content, it),
                cost: it.cost.unwrap_or(0.0),
                skill: it.skill.clone(),
            })
            .collect(),
        use_cost: if costs.is_empty() {
            None
        } else {
            Some(UseCost {
                min: costs.iter().copied().fold(f64::INFINITY, f64::min),
                max: costs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            })
        },
        slots: def.slots.unwrap_or(1.0),
        haystack: parts.join(" ").to_lowercase(),
    }
}

/// "45 min", "1 h", "8 h".
pub fn duration(minutes: f64) -> String {
    if minutes < 60.0 {
        return format!("{} min", js::number_to_string(js::round(minutes)));
    }
    let h = minutes / 60.0;
    let text = if h.is_finite() && h.fract() == 0.0 {
        js::number_to_string(h)
    } else {
        js::to_fixed(h, 1)
    };
    format!("{text} h")
}

/// Need gain as a percentage of the bar: "+85%".
pub fn percent(v: f64) -> String {
    format!(
        "{}{}%",
        if v > 0.0 { '+' } else { '\u{2212}' },
        js::number_to_string(js::round(v.abs() * 100.0))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing::merged_content;

    fn content() -> Content {
        Content::new(merged_content()).expect("the shipped content loads")
    }

    #[test]
    fn an_object_without_interactions_has_none() {
        let content = content();
        assert!(
            content
                .object("countryside.dryStoneWall")
                .expect("the wall")
                .interactions
                .is_empty()
        );
    }

    #[test]
    fn a_foodie_loves_a_stove_the_traits_preferences_multiply_over_its_tags_as_in_the_sim() {
        let content = content();
        let stove = content
            .object_list
            .iter()
            .find(|d| {
                d.interactions.iter().any(|it| {
                    it.tags.as_ref().is_some_and(|t| {
                        t.len() == 2
                            && t.iter().any(|x| x == "food")
                            && t.iter().any(|x| x == "cooking")
                    })
                })
            })
            .expect("a stove");
        // (food 1.6 × cooking 1.8: loved, where the larger of the two alone is not.)
        assert!(appeal(&content, stove, &["foodie".to_string()]) >= LOVES);
    }

    #[test]
    fn every_item_for_sale_is_summed_up_and_its_lovers_found() {
        let content = content();
        let resident = Resident {
            name: "Ada Lovelace".to_string(),
            traits: content.traits.iter().map(|t| t.id.clone()).collect(),
        };
        for def in &content.shop {
            summarize(&content, def);
            lovers_of(&content, def, std::slice::from_ref(&resident));
        }
    }
}
