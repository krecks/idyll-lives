//! The planner's words: a goal's text (`web/src/ui/story.ts` `goalText`) and the home wishes
//! (`web/src/ui/planner/homeWishes.ts`), as the Goals panel shows them.

use client_base::content_index::Content;
use client_base::js::{group_en_us, round};
use client_base::protocol_ui::HomeWish;

/// "a goal" when the definition is unknown; else the label with the skill, target, career field and object filled in.
pub fn goal_text(
    content: &Content,
    def: &str,
    target: f64,
    skill: Option<&str>,
    category: Option<&str>,
    object: Option<&str>,
) -> String {
    let Some(goal) = content.goals.iter().find(|g| g.id == def) else {
        return "a goal".into();
    };
    let skill = skill
        .and_then(|s| content.skill(s))
        .map_or("", |s| s.label.as_str());
    let field = content
        .career_category(category)
        .map_or("any field", |c| c.label.as_str());
    let text = goal
        .label
        .replacen("{skill}", skill, 1)
        .replacen("{n}", &group_en_us(round(target)), 1)
        .replacen("{category}", field, 1);
    if text.contains("{object}") {
        fill_object(content, &text, object)
    } else {
        text
    }
}

/// `{object}` as the object's name in lower case; "a {object}" says "an" where it fits.
fn fill_object(content: &Content, text: &str, object: Option<&str>) -> String {
    let thing = object
        .and_then(|o| content.object(o))
        .map_or("something".to_string(), |o| o.name.to_lowercase());
    let an = thing.starts_with(['a', 'e', 'i', 'o', 'u']);
    let mut text = text.to_string();
    // (`\ba \{object\}`: the "a" starts a word.)
    if let Some(at) = text.find("a {object}")
        && !text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && an
    {
        text.insert(at + 1, 'n');
    }
    text.replacen("{object}", &thing, 1)
}

/// What a click on a wish does.
#[derive(Clone, Debug, PartialEq)]
pub enum WishAction {
    /// The catalog narrowed to these objects.
    Catalog {
        label: String,
        defs: Vec<String>,
    },
    Build,
    Repair(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WishInfo {
    pub key: String,
    pub text: String,
    pub icon: String,
    pub action: Option<WishAction>,
}

pub fn describe_home_wish(content: &Content, w: &HomeWish) -> WishInfo {
    let s = |o: &Option<String>| o.clone().unwrap_or_default();
    let key = format!(
        "{}:{}:{}:{}",
        s(&w.room),
        s(&w.factor),
        s(&w.fix),
        s(&w.another)
    );
    if let Some(fix) = &w.fix {
        let def = content.object(fix);
        let name = def.map_or(fix.as_str(), |o| o.name.as_str()).to_lowercase();
        return WishInfo {
            key,
            text: format!("The {name} fixed"),
            icon: def
                .and_then(|o| o.icon.clone())
                .filter(|i| !i.is_empty())
                .unwrap_or_else(|| "icon.ui.upgrade".into()),
            action: Some(WishAction::Repair(fix.clone())),
        };
    }
    if let Some(another) = &w.another {
        let kind = content.room_kinds.iter().find(|k| &k.id == another);
        let label = kind
            .and_then(|k| k.label.clone())
            .unwrap_or_else(|| another.clone())
            .to_lowercase();
        return WishInfo {
            key,
            text: format!("A second {label}"),
            icon: kind
                .and_then(|k| k.icon.clone())
                .filter(|i| !i.is_empty())
                .unwrap_or_else(|| "icon.ui.room".into()),
            action: Some(WishAction::Build),
        };
    }
    let garden = w.room.as_deref() == Some("garden");
    let kind = if garden {
        None
    } else {
        content
            .room_kinds
            .iter()
            .find(|k| Some(k.id.as_str()) == w.room.as_deref())
    };
    let room = if garden {
        "garden".to_string()
    } else if let Some(k) = kind {
        k.label
            .as_ref()
            .map_or(k.id.to_lowercase(), |l| l.to_lowercase())
    } else {
        "spare room".to_string()
    };
    let icon = if garden {
        "icon.category.garden".to_string()
    } else {
        kind.and_then(|k| k.icon.clone())
            .filter(|i| !i.is_empty())
            .unwrap_or_else(|| "icon.ui.room".into())
    };
    // Garden things for the garden, the rest (houseplants too) for rooms.
    let shop = |test: &dyn Fn(&client_base::content_types_a::ObjectDef) -> bool| -> Vec<String> {
        content
            .shop
            .iter()
            .filter(|d| test(d) && content.belongs_outside(d) == garden)
            .map(|d| d.id.clone())
            .collect()
    };
    let info = |text: String, action: Option<WishAction>| WishInfo {
        key: key.clone(),
        text,
        icon: icon.clone(),
        action,
    };
    match w.factor.as_deref() {
        Some("light") => info(
            format!("More light in the {room}"),
            Some(WishAction::Catalog {
                label: format!("Light for the {room}"),
                defs: shop(&|d| d.light.is_some()),
            }),
        ),
        Some("decor") => info(
            format!("Something nice for the {room}"),
            Some(WishAction::Catalog {
                label: format!("Decor for the {room}"),
                defs: shop(&|d| content.decor_of(d) > 0.0),
            }),
        ),
        Some("size") => info(format!("A bigger {room}"), Some(WishAction::Build)),
        Some("clean") => info(format!("A tidier {room}"), None),
        _ => {
            let tags: Vec<&str> = match kind {
                Some(k) => match &k.essentials {
                    Some(e) => e.iter().flatten().map(String::as_str).collect(),
                    None => k.tags.iter().map(String::as_str).collect(),
                },
                None => Vec::new(),
            };
            if tags.is_empty() {
                return info(
                    format!("A {room} that's for something"),
                    Some(WishAction::Build),
                );
            }
            info(
                format!("Everything a {room} needs"),
                Some(WishAction::Catalog {
                    label: format!("For the {room}"),
                    defs: shop(&|d| content.offers_tags(d, &tags)),
                }),
            )
        }
    }
}
