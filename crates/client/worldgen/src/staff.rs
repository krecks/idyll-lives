//! The town's vendors and shopkeepers: a port of web/src/game/staff.ts. Staff come in to work at the public places
//! (sim-core `staff.rs`); here they get a look, made from their seed as a newcomer's is, in the uniform of the post they
//! serve at (`uniform_for`), and become residents for the renderer only (`staff_residents`, rows `sims.length + k`).
//! `staffed`, `openAt` and `clockTime` (the pie menu's) were ported with the session (client-game `session::picking`).

use client_base::content_index::Content;
use client_base::content_types_a::ObjectDef;
use client_base::household_types::Appearance;
use client_base::js;
use client_base::protocol_build::{ObjectPlacement, SimInfo, SimLook};
use client_base::protocol_world::StaffInfo;

use crate::household::{Palettes, look_at_stage, look_from_seed};

/// What someone wears at work in place of their own clothes: the garments and their colours (`body`: the top's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clothes {
    pub top: &'static str,
    pub body: &'static str,
    pub bottom: &'static str,
    pub bottom_color: &'static str,
    pub shoes: &'static str,
    pub shoes_color: &'static str,
}

/// A uniform: its clothes, and what a woman wears instead (a garment that body hasn't got: no suit for a woman's).
#[derive(Clone, Copy, Debug)]
pub struct Uniform {
    pub name: &'static str,
    pub clothes: Clothes,
    pub female: Option<(Option<&'static str>, Option<&'static str>)>,
}

const fn clothes(top: &'static str, body: &'static str, bottom: &'static str, bottom_color: &'static str, shoes: &'static str, shoes_color: &'static str) -> Clothes {
    Clothes { top, body, bottom, bottom_color, shoes, shoes_color }
}

/// The uniforms, by the name a post's content `staff.uniform` gives (absent or unknown: `apron`), in the TS's order.
pub const UNIFORMS: [Uniform; 7] = [
    Uniform { name: "apron", clothes: clothes("top.apron", "#3F6B52", "bottom.trousers", "#2B2D33", "shoes.sneakers", "#2B2D33"), female: None },
    Uniform { name: "bar", clothes: clothes("top.apron", "#26272B", "bottom.trousers", "#26272B", "shoes.dress", "#1E1E22"), female: None },
    Uniform {
        name: "office",
        clothes: clothes("top.shirt", "#D5E1EE", "bottom.trousers", "#2B2D33", "shoes.dress", "#1E1E22"),
        female: Some((Some("top.blouse"), None)),
    },
    Uniform {
        name: "suit",
        clothes: clothes("top.suit", "#2B3445", "bottom.suit", "#2B3445", "shoes.dress", "#1E1E22"),
        female: Some((Some("top.jacket"), Some("bottom.skirt"))),
    },
    Uniform { name: "service", clothes: clothes("top.shirt", "#26324F", "bottom.trousers", "#1D2333", "shoes.boots", "#1E1E22"), female: None },
    Uniform { name: "teacher", clothes: clothes("top.jacket", "#6E5A45", "bottom.trousers", "#4A5568", "shoes.dress", "#3A2E26"), female: None },
    Uniform { name: "clergy", clothes: clothes("top.long", "#1E1E22", "bottom.trousers", "#1E1E22", "shoes.dress", "#1E1E22"), female: None },
];

/// The uniform named `name`, if there is one.
pub fn uniform(name: &str) -> Option<&'static Uniform> {
    UNIFORMS.iter().find(|u| u.name == name)
}

/// What someone of `gender` wears serving at a post of kind `def` (its `staff.uniform`, else the apron).
pub fn uniform_for(def: Option<&ObjectDef>, gender: &str) -> Clothes {
    let name = def.and_then(|d| d.staff.as_ref()).and_then(|s| s.uniform.as_deref()).unwrap_or("apron");
    let u = uniform(name).unwrap_or(&UNIFORMS[0]);
    let mut c = u.clothes;
    if gender == "female"
        && let Some((top, bottom)) = u.female
    {
        c.top = top.unwrap_or(c.top);
        c.bottom = bottom.unwrap_or(c.bottom);
    }
    c
}

/// The post each server dresses for, by its kind: the first of their posts (`objects`, by stable id) with a
/// `staff.uniform`, else their first; None where it isn't among the things.
pub fn staff_posts<'c>(object: &dyn Fn(&str) -> Option<&'c ObjectDef>, staff: &[StaffInfo], objects: &[ObjectPlacement]) -> Vec<Option<&'c ObjectDef>> {
    let kind = |id: f64| objects.iter().find(|o| o.id == id).and_then(|o| object(&o.def));
    staff
        .iter()
        .map(|s| {
            s.posts
                .iter()
                .map(|&id| kind(id))
                .find(|d| d.is_some_and(|d| d.staff.as_ref().is_some_and(|s| s.uniform.is_some())))
                .unwrap_or_else(|| s.posts.first().and_then(|&id| kind(id)))
        })
        .collect()
}

/// The servers as residents drawn after `sims` own (ids from `sims` on), each in their post's uniform.
pub fn staff_residents(content: &Content, palettes: &Palettes, sims: usize, staff: &[StaffInfo], objects: &[ObjectPlacement]) -> Vec<SimInfo> {
    let stages: Vec<_> = content.adult_stages().into_iter().filter(|s| s.id != "elder").collect();
    let genders: Vec<String> =
        if content.genders.is_empty() { vec!["female".into(), "male".into()] } else { content.genders.iter().map(|g| g.id.clone()).collect() };
    let posts = staff_posts(&|id| content.object(id), staff, objects);
    staff
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let seed = js::imul(js::to_int32(s.seed + 1.0), 0x9e3779b1u32 as i32) as u32;
            let gender = genders[seed as usize % genders.len()].clone();
            let stage = stages.get((seed >> 8) as usize % stages.len().max(1)).copied();
            let look = look_at_stage(&look_from_seed(palettes, &gender, f64::from(seed), &[]), stage, &palettes.hair);
            let c = uniform_for(posts[k], &gender);
            let appearance = Appearance {
                top: Some(c.top.into()),
                body: c.body.into(),
                bottom: Some(c.bottom.into()),
                bottom_color: Some(c.bottom_color.into()),
                shoes: Some(c.shoes.into()),
                shoes_color: Some(c.shoes_color.into()),
                ..look
            };
            SimInfo {
                id: (sims + k) as f64,
                name: format!("staff {}", js::number_to_string(s.seed)),
                household: -1.0,
                gender,
                attracted_to: Vec::new(),
                appearance: SimLook::Look(Box::new(appearance)),
                traits: Vec::new(),
                perks: Vec::new(),
                gone: None,
                generation: None,
                stage: stage.map(|s| s.id.clone()),
                outfit: None,
            }
        })
        .collect()
}
