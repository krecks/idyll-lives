//! The content index and its rules: a port of web/src/content/content.ts:755-1075,1195-1203 (W0-015).

use std::collections::{HashMap, HashSet};

use crate::content_types_a::*;
use crate::content_types_b::*;
use crate::js::number_to_string;

pub use crate::content_types_a::Json;

/// The content, indexed: lookups by id and the rules the simulation keeps (see `Content::new`).
#[derive(Clone, Debug)]
pub struct Content {
    pub needs: Vec<NeedDef>,
    pub traits: Vec<TraitDef>,
    pub perks: Vec<PerkDef>,
    pub rules: CharacterRules,
    pub names: Names,
    pub genders: Vec<GenderDef>,
    pub emotions: Vec<EmotionDef>,
    pub socials: Vec<SocialDef>,
    pub career_categories: Vec<CareerCategory>,
    /// The grades every career's titles are, in order.
    pub career_grades: Vec<CareerGrade>,
    /// The bodies households' cars come in, in the renderer's order.
    pub car_bodies: Vec<CarBodyDef>,
    /// The age residents retire at (their job becomes a pension).
    pub retire_at: f64,
    pub skills: Vec<SkillDef>,
    pub object_colors: Vec<ObjectColorDef>,
    pub buy_categories: Vec<BuyCategory>,
    /// Build mode looks; a wall face's covering is an index into `wall_coverings` + 1 (0: automatic).
    pub wall_coverings: Vec<WallCoveringDef>,
    /// A floor tile's covering is an index into `floor_coverings` + 1 (0: automatic, by room).
    pub floor_coverings: Vec<FloorCoveringDef>,
    pub door_styles: Vec<DoorStyleDef>,
    pub fence_styles: Vec<FenceStyleDef>,
    pub roof_styles: Vec<RoofStyleDef>,
    pub roof_colors: Vec<RoofColorDef>,
    pub room_kinds: Vec<RoomKindDef>,
    pub accidents: Vec<AccidentDef>,
    /// Life stages, youngest first.
    pub life_stages: Vec<LifeStageDef>,
    /// When pupils are at school (None: no school in this content).
    pub school: Option<SchoolDef>,
    /// What adopting costs (None: no adoption).
    pub adoption_cost: Option<f64>,
    decor_by_category: Rec<f64>,
    /// Tiles one lamp lights fully at night (`roomRules.lampTiles`, as the simulation scores rooms).
    pub lamp_tiles: f64,
    /// Tiles one window lights fully by day (`roomRules.windowTiles`).
    pub window_tiles: f64,
    pub window_styles: Vec<WindowStyleDef>,
    pub economy: Economy,
    /// Animation tags, in the order the snapshot's `sim.action` indexes them.
    pub animations: Vec<String>,
    /// Objects for sale, in content order.
    pub shop: Vec<ObjectDef>,
    /// In file order.
    pub bond_presets: Vec<String>,
    /// Story-feed templates with `{a}`, `{b}`, `{c}` placeholders.
    pub event_texts: Rec<String>,
    /// What routine blocks can be for; life goals; planner limits.
    pub activities: Vec<ActivityDef>,
    pub goals: Vec<GoalDef>,
    pub planner: PlannerRules,
    /// Object id to its place in `object_list` (the last one of an id).
    objects: HashMap<String, usize>,
    /// Every object, in the order the simulation numbers them (story events name them by index).
    pub object_list: Vec<ObjectDef>,
    /// Spoken lines from content packs per language, laid over `content/voice/<lang>.json`.
    pub voice: Rec<Json>,
    /// The language model's words from content packs per language, laid over `content/talk/<lang>.json`.
    pub talk: Rec<Json>,
    /// Cooking rules, and the items and recipes in the order the snapshot's `sim.held` / `sim.recipe` index them.
    pub cooking: CookingRules,
    pub items: Vec<ItemDef>,
    pub recipes: Vec<RecipeDef>,
    /// What residents do on their phones, in the order phone commands index them.
    pub phone_actions: Vec<PhoneActionDef>,
    /// Interaction tags that count as sleep (`dayRhythm.sleepTags`; sim-core `DayRhythm::sleep_tags`): a bed is what has one.
    pub sleep_tags: Vec<String>,
    item_by_id: HashMap<String, usize>,
    free_rotation: HashSet<String>,
    /// Raw JSON, forwarded unchanged to the simulation.
    pub json: String,
}

/// `Content::adult_stages`' test: grown up, by `adult` or else unless `baby` or `school`.
fn stage_is_adult(s: &LifeStageDef) -> bool {
    s.adult
        .unwrap_or(!s.baby.unwrap_or(false) && !s.school.unwrap_or(false))
}

impl Content {
    /// The constructor (`new Content(json)`): the content file's text, kept as `json`. (An error where the TS throws.)
    /// Not `load` (fetch and `location`); the content packs' merge is the caller's.
    pub fn new(json: &str) -> Result<Content, serde_json::Error> {
        let file: ContentFile = serde_json::from_str(json)?;
        let life = file.life.unwrap_or_default();
        let room_rules = file.room_rules.unwrap_or_default();
        let economy = file.economy.unwrap_or_default();
        let planner = file.planner.unwrap_or_default();
        let mut animations: Vec<String> = Vec::new();
        for a in file.animations.unwrap_or_default() {
            if !animations.contains(&a) {
                animations.push(a);
            }
        }
        let shop = file
            .objects
            .iter()
            .filter(|o| o.price.is_some())
            .cloned()
            .collect();
        let items = file.items.unwrap_or_default();
        Ok(Content {
            needs: file.needs,
            traits: file.traits,
            perks: file.perks,
            rules: file.rules,
            names: file.names,
            genders: file.genders,
            emotions: file.emotions,
            socials: file.socials,
            career_categories: file.career_categories.unwrap_or_default(),
            career_grades: file.grades.unwrap_or_default(),
            car_bodies: file.car_bodies.unwrap_or_default(),
            retire_at: life.retire_at.unwrap_or(65.0),
            skills: file.skills.unwrap_or_default(),
            object_colors: file.object_colors.unwrap_or_default(),
            buy_categories: file.buy_categories.unwrap_or_default(),
            wall_coverings: file.wall_coverings.unwrap_or_default(),
            floor_coverings: file.floor_coverings.unwrap_or_default(),
            door_styles: file.door_styles.unwrap_or_default(),
            window_styles: file.window_styles.unwrap_or_default(),
            fence_styles: file.fence_styles.unwrap_or_default(),
            roof_styles: file.roof_styles.unwrap_or_default(),
            roof_colors: file.roof_colors.unwrap_or_default(),
            room_kinds: file.room_kinds.unwrap_or_default(),
            accidents: file.accidents.unwrap_or_default(),
            life_stages: life.stages.unwrap_or_default(),
            school: life.school,
            adoption_cost: life.adoption.map(|a| a.cost),
            decor_by_category: room_rules.decor_by_category.unwrap_or_default(),
            lamp_tiles: room_rules.lamp_tiles.unwrap_or(10.0),
            window_tiles: room_rules.window_tiles.unwrap_or(6.0),
            economy: Economy {
                starting_funds: economy.starting_funds.unwrap_or(0.0),
                empty_lot_funds: economy.empty_lot_funds,
                currency: economy.currency.unwrap_or_else(|| "$".to_string()),
                rent: economy.rent,
                home_price: economy.home_price,
                savings: economy.savings,
            },
            animations,
            shop,
            bond_presets: file
                .bond_presets
                .entries()
                .map(|(k, _)| k.to_string())
                .collect(),
            event_texts: file.events,
            activities: file.activities.unwrap_or_default(),
            goals: file.goals.unwrap_or_default(),
            planner: PlannerRules {
                max_minutes: planner.max_minutes.unwrap_or(240.0),
                max_sleep_minutes: planner.max_sleep_minutes.unwrap_or(720.0),
                max_goals: planner.max_goals.unwrap_or(10.0),
            },
            objects: file
                .objects
                .iter()
                .enumerate()
                .map(|(i, o)| (o.id.clone(), i))
                .collect(),
            object_list: file.objects,
            voice: file.voice.unwrap_or_default(),
            talk: file.talk.unwrap_or_default(),
            cooking: file.cooking.unwrap_or_default(),
            item_by_id: items
                .iter()
                .enumerate()
                .map(|(i, o)| (o.id.clone(), i))
                .collect(),
            items,
            recipes: file.recipes.unwrap_or_default(),
            phone_actions: file.phone.and_then(|p| p.actions).unwrap_or_default(),
            sleep_tags: file
                .day_rhythm
                .and_then(|d| d.sleep_tags)
                .unwrap_or_default(),
            free_rotation: file
                .object_rules
                .and_then(|r| r.free_rotation)
                .unwrap_or_default()
                .into_iter()
                .collect(),
            json: json.to_string(),
        })
    }

    /// Whether an object turns freely (sim-core `ObjectDef::turns`): at any angle past its facing.
    pub fn turns(&self, def: &ObjectDef) -> bool {
        let (w, d) = def.footprint.unwrap_or((1.0, 1.0));
        def.free_rotation.unwrap_or(
            def.layer == Some(Layer::Surface)
                || (def.layer != Some(Layer::Wall)
                    && w == 1.0
                    && d == 1.0
                    && def
                        .category
                        .as_ref()
                        .is_some_and(|c| self.free_rotation.contains(c))),
        )
    }

    /// Things on the `surface` layer: the radius (m) of the disc they take on a top (sim-core `ObjectDef::radius`).
    pub fn radius(&self, def: Option<&ObjectDef>) -> f64 {
        0.02f64.max(0.45f64.min(def.and_then(|d| d.radius).unwrap_or(0.12)))
    }

    pub fn item(&self, id: &str) -> Option<&ItemDef> {
        self.item_by_id.get(id).map(|&i| &self.items[i])
    }

    /// Its layer (`floor` for furniture): only things on the same layer take each other's place.
    pub fn layer(&self, def: Option<&ObjectDef>) -> Layer {
        def.and_then(|d| d.layer).unwrap_or(Layer::Floor)
    }

    pub fn activity(&self, id: &str) -> Option<&ActivityDef> {
        self.activities.iter().find(|a| a.id == id)
    }

    /// The life stage at `age` (the last one reached).
    pub fn stage_of(&self, age: f64) -> Option<&LifeStageDef> {
        let mut stage = None;
        for s in &self.life_stages {
            if age >= s.from {
                stage = Some(s);
            }
        }
        stage.or(self.life_stages.first())
    }

    /// Whether someone at `age` is grown up (may work, fall in love, live without a parent).
    pub fn is_adult(&self, age: f64) -> bool {
        self.stage_of(age).is_none_or(stage_is_adult)
    }

    /// The grown-up stages, youngest first.
    pub fn adult_stages(&self) -> Vec<&LifeStageDef> {
        self.life_stages
            .iter()
            .filter(|s| stage_is_adult(s))
            .collect()
    }

    /// Ages a stage spans, `[from, to]` (the last one: fifteen years).
    pub fn stage_ages(&self, id: &str) -> (f64, f64) {
        let Some(i) = self.life_stages.iter().position(|s| s.id == id) else {
            return (25.0, 50.0);
        };
        let s = &self.life_stages[i];
        match self.life_stages.get(i + 1) {
            Some(next) => (s.from, next.from - 1.0),
            None => (s.from, s.from + 15.0),
        }
    }

    /// Whether someone in life stage `stage` (an id) may take interaction `it` of `def`, as the
    /// simulation keeps it (sim-core `world::unfit`): its `stages`, homework only for pupils, a
    /// baby's care only for grown-ups.
    pub fn may_use(&self, def: &ObjectDef, it: &InteractionDef, stage: Option<&str>) -> bool {
        let Some(s) = self
            .life_stages
            .iter()
            .find(|x| stage.is_some_and(|id| x.id == id))
        else {
            return true;
        };
        let from_recipe = it
            .recipe
            .as_ref()
            .filter(|r| !r.is_empty())
            .and_then(|r| self.recipes.iter().find(|x| &x.id == r))
            .and_then(|r| r.stages.as_ref());
        let stages = it.stages.as_ref().or(from_recipe).or(def.stages.as_ref());
        let baby = s.baby.unwrap_or(false);
        let babies = self.life_stages.iter().any(|x| x.baby.unwrap_or(false));
        let unfit = match stages {
            Some(list) => !list.contains(&s.id),
            None if it.baby.unwrap_or(false) => babies && !baby,
            None => baby,
        };
        if unfit {
            return false;
        }
        if it.homework.is_some_and(|h| h != 0.0 && !h.is_nan()) && !s.school.unwrap_or(false) {
            return false;
        }
        !it.care
            .as_ref()
            .is_some_and(|c| c.values().any(|&g| g > 0.0))
            || stage_is_adult(s)
    }

    /// Whether an object belongs in the garden rather than a room (outdoor-only, or its category or group says so).
    pub fn belongs_outside(&self, def: &ObjectDef) -> bool {
        if def.outdoors.unwrap_or(false) {
            return true;
        }
        let category = self
            .buy_categories
            .iter()
            .find(|c| def.category.as_ref() == Some(&c.id));
        category
            .and_then(|c| c.groups.as_ref())
            .and_then(|gs| gs.iter().find(|g| def.group.as_ref() == Some(&g.id)))
            .and_then(|g| g.outside)
            .or(category.and_then(|c| c.outside))
            .unwrap_or(false)
    }

    /// Decor points an object gives the room it stands in (sim-core `ObjectDef::decor`).
    pub fn decor_of(&self, def: &ObjectDef) -> f64 {
        def.decor
            .or_else(|| {
                def.category
                    .as_ref()
                    .filter(|c| !c.is_empty())
                    .and_then(|c| self.decor_by_category.get(c).copied())
            })
            .unwrap_or(0.0)
    }

    /// Whether an object's interactions offer any of `tags`.
    pub fn offers_tags(&self, def: &ObjectDef, tags: &[&str]) -> bool {
        def.interactions
            .iter()
            .any(|it| it.tags.iter().flatten().any(|t| tags.contains(&t.as_str())))
    }

    /// Whether an object's interactions offer an activity (with a skill to train, if given).
    pub fn offers(&self, def: &ObjectDef, activity: &ActivityDef, skill: Option<&str>) -> bool {
        def.interactions.iter().any(|it| {
            match skill.filter(|s| !s.is_empty() && activity.skill.unwrap_or(false)) {
                Some(skill) => it
                    .skills
                    .as_ref()
                    .and_then(|m| m.get(skill))
                    .is_some_and(|&v| v > 0.0),
                None => it
                    .tags
                    .iter()
                    .flatten()
                    .any(|t| activity.tags.as_ref().is_some_and(|tags| tags.contains(t))),
            }
        })
    }

    pub fn skill(&self, id: &str) -> Option<&SkillDef> {
        self.skills.iter().find(|s| s.id == id)
    }

    pub fn career_category(&self, id: Option<&str>) -> Option<&CareerCategory> {
        id.filter(|i| !i.is_empty())
            .and_then(|id| self.career_categories.iter().find(|c| c.id == id))
    }

    pub fn object(&self, id: &str) -> Option<&ObjectDef> {
        self.objects.get(id).map(|&i| &self.object_list[i])
    }

    /// The staircases (objects with `stairs`), in content order: what the Stairs tool builds.
    pub fn staircases(&self) -> Vec<&ObjectDef> {
        self.shop
            .iter()
            .filter(|d| d.stairs.unwrap_or(false))
            .collect()
    }

    pub fn trait_(&self, id: &str) -> Option<&TraitDef> {
        self.traits.iter().find(|t| t.id == id)
    }

    pub fn gender(&self, id: &str) -> Option<&GenderDef> {
        self.genders.iter().find(|g| g.id == id)
    }

    /// First names that suit a gender (all first names when the content has no list for it).
    pub fn first_names(&self, gender: &str) -> &[String] {
        match self.names.by_gender.as_ref().and_then(|m| m.get(gender)) {
            Some(list) if !list.is_empty() => list,
            _ => &self.names.first,
        }
    }

    pub fn emotion(&self, id: Option<&str>) -> Option<&EmotionDef> {
        id.filter(|i| !i.is_empty())
            .and_then(|id| self.emotions.iter().find(|e| e.id == id))
    }

    pub fn social(&self, index: usize) -> Option<&SocialDef> {
        self.socials.get(index)
    }

    pub fn perk(&self, id: &str) -> Option<&PerkDef> {
        self.perks.iter().find(|p| p.id == id)
    }

    pub fn perk_cost(&self, perks: &[String]) -> f64 {
        perks
            .iter()
            .fold(0.0, |sum, id| sum + self.perk(id).map_or(0.0, |p| p.cost))
    }

    /// Why `trait_id` can't be added to `traits`, or None if it can.
    pub fn trait_blocker(&self, traits: &[String], trait_id: &str) -> Option<String> {
        if traits.iter().any(|t| t == trait_id) {
            return None;
        }
        let conflicts = |a: Option<&TraitDef>, id: &str| {
            a.and_then(|t| t.conflicts.as_ref())
                .is_some_and(|c| c.iter().any(|x| x == id))
        };
        let conflict = traits
            .iter()
            .find(|t| conflicts(self.trait_(t), trait_id) || conflicts(self.trait_(trait_id), t));
        if let Some(conflict) = conflict {
            let label = self
                .trait_(conflict)
                .map_or(conflict.as_str(), |t| t.label.as_str());
            return Some(format!("Conflicts with {label}"));
        }
        if traits.len() as f64 >= self.rules.max_traits {
            return Some(format!(
                "Up to {} traits",
                number_to_string(self.rules.max_traits)
            ));
        }
        None
    }

    /// Mirrors `Content::character_modifiers` in sim-core. Returns a list of problems.
    pub fn validate_character(&self, traits: &[String], perks: &[String]) -> Vec<String> {
        let mut problems = Vec::new();
        let CharacterRules {
            min_traits,
            max_traits,
            perk_points,
            ..
        } = self.rules;
        let count = traits.len() as f64;
        if count < min_traits {
            problems.push(format!(
                "Pick at least {} trait{}",
                number_to_string(min_traits),
                if min_traits == 1.0 { "" } else { "s" }
            ));
        }
        if count > max_traits {
            problems.push(format!(
                "Pick at most {} traits",
                number_to_string(max_traits)
            ));
        }
        for t in traits {
            let others: Vec<String> = traits.iter().filter(|x| *x != t).cloned().collect();
            if let Some(blocker) = self.trait_blocker(&others, t)
                && blocker.starts_with("Conflicts")
            {
                let label = self.trait_(t).map_or("undefined", |x| x.label.as_str());
                problems.push(format!("{label}: {}", blocker.to_lowercase()));
            }
        }
        if self.perk_cost(perks) > perk_points {
            problems.push(format!(
                "Perks cost more than {} points",
                number_to_string(perk_points)
            ));
        }
        problems
    }
}

/// Whether a JSON value is an object (not an array, not a plain value).
pub fn is_json_object(v: &Json) -> bool {
    v.is_object()
}

/// `array`, `object` or `value`.
pub fn json_kind(v: &Json) -> &'static str {
    if v.is_array() {
        "array"
    } else if is_json_object(v) {
        "object"
    } else {
        "value"
    }
}

/// `b` laid over `a`: objects merge key by key at every depth, anything else (a list of lines)
/// is replaced. Neither input changes. The type of `a` is kept: a pack only overrides fields of the
/// file it is laid over (a content pack's `talk`, a language pack's lines).
/// (`serde_json::Value` keeps its keys sorted: the merged object's keys are in sorted order, not in the order of the files.)
pub fn merge_deep(a: &Json, b: &Json) -> Json {
    let mut out = a.as_object().cloned().unwrap_or_default();
    for (key, value) in b.as_object().into_iter().flatten() {
        let merged = match out.get(key) {
            Some(prev) if is_json_object(prev) && is_json_object(value) => merge_deep(prev, value),
            _ => value.clone(),
        };
        out.insert(key.clone(), merged);
    }
    Json::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Content {
        Content::new(crate::testing::merged_content()).unwrap()
    }

    // not ported: catalog.test.ts "a foodie loves a stove" and "every item for sale is summed up" need `buy_catalog`;
    // events.test.ts and staffUniform.test.ts read content files directly (no `Content` lookup to port).
    // The test content has every object's keys sorted: nothing here depends on the order of a content object's keys.
    #[test]
    fn an_object_without_interactions_has_none() {
        let c = content();
        assert_eq!(
            c.object("countryside.dryStoneWall")
                .map(|d| d.interactions.len()),
            Some(0)
        );
        assert!(
            c.object_list
                .iter()
                .all(|d| d.interactions.is_empty() || !d.id.is_empty())
        );
    }

    #[test]
    fn merge_deep_lays_b_over_a() {
        let a: Json = serde_json::json!({"x": {"y": 1, "z": [1, 2]}, "k": 1});
        let b: Json = serde_json::json!({"x": {"z": [3]}, "m": 2});
        assert_eq!(
            merge_deep(&a, &b),
            serde_json::json!({"x": {"y": 1, "z": [3]}, "k": 1, "m": 2})
        );
        assert_eq!(json_kind(&a["x"]["z"]), "array");
        assert_eq!(json_kind(&a["x"]), "object");
        assert_eq!(json_kind(&a["k"]), "value");
    }

    /// Values from `bun -e` (`Content.load` of the shipped content), the counts re-taken from this port when the 17 new
    /// things came in (2026-12-07). Bond presets compared sorted: the test content's keys are.
    #[test]
    fn lookups_and_rules_match_the_ts() {
        let c = content();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            (
                c.object_list.len(),
                c.shop.len(),
                c.animations.len(),
                c.items.len(),
                c.recipes.len()
            ),
            (626, 625, 52, 51, 10)
        );
        assert_eq!(
            c.animations[..6],
            s(&["eat", "cook", "wash", "shower", "bath", "toilet"])
        );
        assert_eq!(c.animations.last().map(String::as_str), Some("sell"));
        assert_eq!(
            c.staircases()
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["stairs", "stairsOpen", "stairsSpiral"]
        );
        let mut bonds = c.bond_presets.clone();
        bonds.sort();
        assert_eq!(
            bonds,
            s(&[
                "acquaintances",
                "bestFriends",
                "child",
                "friends",
                "parent",
                "partners",
                "rivals",
                "roommates",
                "siblings"
            ])
        );
        let stage = |a: f64| c.stage_of(a).map(|s| s.id.as_str());
        assert_eq!(
            [0.0, 1.0, 5.0, 13.0, 20.0, 70.0, 200.0].map(stage),
            [
                "baby",
                "baby",
                "child",
                "teen",
                "youngAdult",
                "elder",
                "elder"
            ]
            .map(Some)
        );
        assert_eq!(
            [0.0, 5.0, 13.0, 20.0, 70.0].map(|a| c.is_adult(a)),
            [false, false, false, true, true]
        );
        assert_eq!(
            c.adult_stages()
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["youngAdult", "adult", "elder"]
        );
        let ages: Vec<_> = c.life_stages.iter().map(|s| c.stage_ages(&s.id)).collect();
        assert_eq!(
            ages,
            [
                (0.0, 1.0),
                (2.0, 12.0),
                (13.0, 17.0),
                (18.0, 29.0),
                (30.0, 59.0),
                (60.0, 75.0)
            ]
        );
        assert_eq!(c.stage_ages("nope"), (25.0, 50.0));
        let pairs = || {
            c.object_list
                .iter()
                .flat_map(|d| d.interactions.iter().map(move |it| (d, it)))
        };
        let allowed = [
            None,
            Some("baby"),
            Some("child"),
            Some("teen"),
            Some("youngAdult"),
            Some("adult"),
            Some("elder"),
            Some("nope"),
        ]
        .map(|st| pairs().filter(|(d, it)| c.may_use(d, it, st)).count());
        assert_eq!(allowed, [748, 2, 666, 711, 713, 713, 707, 748]);
        assert_eq!(
            c.object_list
                .iter()
                .filter(|d| c.belongs_outside(d))
                .count(),
            166
        );
        assert_eq!(
            c.object_list.iter().map(|d| c.decor_of(d)).sum::<f64>(),
            201.3500000000002
        );
        assert_eq!(c.object_list.iter().filter(|d| c.turns(d)).count(), 232);
        assert_eq!(c.radius(None), 0.12);
        assert_eq!(
            c.object_list.iter().map(|d| c.radius(Some(d))).sum::<f64>(),
            76.46000000000002
        );
        assert_eq!(
            c.object_list
                .iter()
                .filter(|d| c.offers_tags(d, &["sleep", "eat"]))
                .count(),
            19
        );
        let offers: Vec<_> = c
            .activities
            .iter()
            .map(|a| {
                let skill = if a.skill.unwrap_or(false) {
                    Some("cooking")
                } else {
                    None
                };
                (
                    a.id.as_str(),
                    c.object_list
                        .iter()
                        .filter(|d| c.offers(d, a, skill))
                        .count(),
                )
            })
            .collect();
        assert_eq!(
            offers,
            [
                ("sleep", 19),
                ("eat", 101),
                ("cook", 22),
                ("wash", 30),
                ("train", 26),
                ("workout", 21),
                ("read", 33),
                ("create", 49),
                ("fun", 109),
                ("relax", 164),
                ("garden", 59),
                ("chores", 91),
                ("social", 0),
                ("visit", 0)
            ]
        );
        assert_eq!(
            c.trait_blocker(&s(&["neat"]), "slob").as_deref(),
            Some("Conflicts with Neat")
        );
        assert_eq!(c.trait_blocker(&s(&["neat"]), "neat"), None);
        assert_eq!(
            c.trait_blocker(&s(&["foodie", "bookworm", "romantic"]), "kind")
                .as_deref(),
            Some("Up to 3 traits")
        );
        assert_eq!(c.trait_blocker(&s(&["foodie"]), "kind"), None);
        assert_eq!(
            c.trait_blocker(&s(&["kind", "foodie", "neat"]), "hotHeaded")
                .as_deref(),
            Some("Conflicts with Kind")
        );
        assert_eq!(
            c.validate_character(&[], &[]),
            s(&["Pick at least 1 trait"])
        );
        assert_eq!(
            c.validate_character(
                &s(&["neat", "slob", "foodie", "kind"]),
                &s(&["ironBladder", "powerNapper", "lightEater", "speedWalker"])
            ),
            s(&[
                "Pick at most 3 traits",
                "Neat: conflicts with slob",
                "Slob: conflicts with neat",
                "Perks cost more than 5 points"
            ])
        );
        assert!(
            c.validate_character(&s(&["foodie"]), &s(&["ironBladder"]))
                .is_empty()
        );
        assert_eq!(
            [
                c.first_names("male").len(),
                c.first_names("female").len(),
                c.first_names("zzz").len()
            ],
            [60, 60, 117]
        );
        assert_eq!(
            (c.retire_at, c.adoption_cost, c.lamp_tiles, c.window_tiles),
            (65.0, Some(1500.0), 10.0, 6.0)
        );
        assert_eq!(
            (
                c.planner.max_minutes,
                c.planner.max_sleep_minutes,
                c.planner.max_goals
            ),
            (240.0, 720.0, 10.0)
        );
        assert_eq!(
            (c.economy.currency.as_str(), c.economy.starting_funds),
            ("$", 2500.0)
        );
        assert_eq!(c.sleep_tags, s(&["sleep"]));
        assert_eq!(
            (
                c.phone_actions.len(),
                c.wall_coverings.len(),
                c.floor_coverings.len()
            ),
            (5, 25, 30)
        );
    }

    // floorings.test.ts
    #[test]
    fn the_content_has_a_covering_of_every_finish() {
        let c = content();
        for f in crate::content_types_b::FLOOR_FINISHES {
            assert!(c.floor_coverings.iter().any(|x| x.finish == f), "{f}");
        }
    }
}
