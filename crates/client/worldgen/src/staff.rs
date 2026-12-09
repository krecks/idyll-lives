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

const fn clothes(
    top: &'static str,
    body: &'static str,
    bottom: &'static str,
    bottom_color: &'static str,
    shoes: &'static str,
    shoes_color: &'static str,
) -> Clothes {
    Clothes {
        top,
        body,
        bottom,
        bottom_color,
        shoes,
        shoes_color,
    }
}

/// The uniforms, by the name a post's content `staff.uniform` gives (absent or unknown: `apron`), in the TS's order.
pub const UNIFORMS: [Uniform; 7] = [
    Uniform {
        name: "apron",
        clothes: clothes(
            "top.apron",
            "#3F6B52",
            "bottom.trousers",
            "#2B2D33",
            "shoes.sneakers",
            "#2B2D33",
        ),
        female: None,
    },
    Uniform {
        name: "bar",
        clothes: clothes(
            "top.apron",
            "#26272B",
            "bottom.trousers",
            "#26272B",
            "shoes.dress",
            "#1E1E22",
        ),
        female: None,
    },
    Uniform {
        name: "office",
        clothes: clothes(
            "top.shirt",
            "#D5E1EE",
            "bottom.trousers",
            "#2B2D33",
            "shoes.dress",
            "#1E1E22",
        ),
        female: Some((Some("top.blouse"), None)),
    },
    Uniform {
        name: "suit",
        clothes: clothes(
            "top.suit",
            "#2B3445",
            "bottom.suit",
            "#2B3445",
            "shoes.dress",
            "#1E1E22",
        ),
        female: Some((Some("top.jacket"), Some("bottom.skirt"))),
    },
    Uniform {
        name: "service",
        clothes: clothes(
            "top.shirt",
            "#26324F",
            "bottom.trousers",
            "#1D2333",
            "shoes.boots",
            "#1E1E22",
        ),
        female: None,
    },
    Uniform {
        name: "teacher",
        clothes: clothes(
            "top.jacket",
            "#6E5A45",
            "bottom.trousers",
            "#4A5568",
            "shoes.dress",
            "#3A2E26",
        ),
        female: None,
    },
    Uniform {
        name: "clergy",
        clothes: clothes(
            "top.long",
            "#1E1E22",
            "bottom.trousers",
            "#1E1E22",
            "shoes.dress",
            "#1E1E22",
        ),
        female: None,
    },
];

/// The uniform named `name`, if there is one.
pub fn uniform(name: &str) -> Option<&'static Uniform> {
    UNIFORMS.iter().find(|u| u.name == name)
}

/// What someone of `gender` wears serving at a post of kind `def` (its `staff.uniform`, else the apron).
pub fn uniform_for(def: Option<&ObjectDef>, gender: &str) -> Clothes {
    let name = def
        .and_then(|d| d.staff.as_ref())
        .and_then(|s| s.uniform.as_deref())
        .unwrap_or("apron");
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
pub fn staff_posts<'c>(
    object: &dyn Fn(&str) -> Option<&'c ObjectDef>,
    staff: &[StaffInfo],
    objects: &[ObjectPlacement],
) -> Vec<Option<&'c ObjectDef>> {
    let kind = |id: f64| {
        objects
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| object(&o.def))
    };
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
pub fn staff_residents(
    content: &Content,
    palettes: &Palettes,
    sims: usize,
    staff: &[StaffInfo],
    objects: &[ObjectPlacement],
) -> Vec<SimInfo> {
    let stages: Vec<_> = content
        .adult_stages()
        .into_iter()
        .filter(|s| s.id != "elder")
        .collect();
    let genders: Vec<String> = if content.genders.is_empty() {
        vec!["female".into(), "male".into()]
    } else {
        content.genders.iter().map(|g| g.id.clone()).collect()
    };
    let posts = staff_posts(&|id| content.object(id), staff, objects);
    staff
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let seed = js::imul(js::to_int32(s.seed + 1.0), 0x9e3779b1u32 as i32) as u32;
            let gender = genders[seed as usize % genders.len()].clone();
            let stage = stages
                .get((seed >> 8) as usize % stages.len().max(1))
                .copied();
            let look = look_at_stage(
                &look_from_seed(palettes, &gender, f64::from(seed), &[]),
                stage,
                &palettes.hair,
            );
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

#[cfg(test)]
mod tests {
    // web/tests/staffUniform.test.ts, and the TS's servers for the same seeds (`goldens/g06.ts`).
    use super::*;
    use crate::town::fixtures::{Check, content, goldens, palettes};
    use client_base::testing;

    fn civic() -> &'static Vec<ObjectDef> {
        static C: std::sync::OnceLock<Vec<ObjectDef>> = std::sync::OnceLock::new();
        C.get_or_init(|| {
            let v: serde_json::Value =
                serde_json::from_str(&testing::public_file("content/civic.json")).unwrap();
            serde_json::from_value(v["objects"].clone()).unwrap()
        })
    }
    fn def(id: &str) -> Option<&'static ObjectDef> {
        civic().iter().find(|o| o.id == id)
    }
    /// A post of no named kind with `uniform`.
    fn post(id: &str, uniform: Option<&str>) -> ObjectDef {
        let u = uniform.map_or(String::new(), |u| format!(r#","uniform":"{u}""#));
        serde_json::from_str(&format!(r#"{{"id":"{id}","name":"x","category":"x","price":0,"footprint":[1,1],"model":"x","interactions":[],"staff":{{"at":[0,0],"hours":[8,18]{u}}}}}"#)).unwrap()
    }

    #[test]
    fn a_post_without_a_uniform_the_apron_a_teacher_a_receptionist_a_desk_officer_their_own() {
        assert_eq!(uniform_for(None, "male").top, "top.apron");
        assert_eq!(
            uniform_for(Some(&post("p", None)), "female").top,
            "top.apron"
        );
        assert_eq!(uniform_for(def("teacherDesk"), "female").top, "top.jacket");
        assert_eq!(
            uniform_for(def("receptionDesk"), "female").top,
            "top.blouse"
        );
        assert_eq!(uniform_for(def("receptionDesk"), "male").top, "top.shirt");
        assert_eq!(
            uniform_for(def("dutyDesk"), "male").body,
            uniform("service").unwrap().clothes.body
        );
        let w = uniform_for(def("hotelReception"), "female");
        assert_eq!((w.top, w.bottom), ("top.jacket", "bottom.skirt"));
        let m = uniform_for(def("hotelReception"), "male");
        assert_eq!((m.top, m.bottom), ("top.suit", "bottom.suit"));
    }

    #[test]
    fn every_content_posts_uniform_is_one_there_is_and_every_one_fits_both_bodies() {
        use crate::household::{garment_bottoms, garment_shoes, garment_tops};
        for o in civic() {
            if let Some(u) = o.staff.as_ref().and_then(|s| s.uniform.as_deref()) {
                assert!(uniform(u).is_some(), "{u}");
            }
        }
        // (The workwear: client-scene `outfit::WORKWEAR`.)
        let workwear = ["top.apron"];
        for u in UNIFORMS {
            for g in ["female", "male"] {
                let c = uniform_for(Some(&post("p", Some(u.name))), g);
                assert!(
                    garment_tops(g).contains(&c.top) || workwear.contains(&c.top),
                    "{} {g}",
                    u.name
                );
                assert!(garment_bottoms(g).contains(&c.bottom), "{} {g}", u.name);
                assert!(garment_shoes().contains(&c.shoes), "{} {g}", u.name);
            }
        }
    }

    #[test]
    fn a_server_dresses_for_the_first_of_their_posts_with_a_uniform_found_by_the_things_stable_id()
    {
        // (The TS's content: the civic kinds, else a post of the kind with no uniform.)
        let stubs: Vec<ObjectDef> = ["shopCounter", "barCounter", "teacherDesk"]
            .iter()
            .map(|id| post(id, None))
            .collect();
        let object = |id: &str| def(id).or_else(|| stubs.iter().find(|o| o.id == id));
        let thing = |id: f64, kind: &str| -> ObjectPlacement {
            serde_json::from_str(&format!(r#"{{"id":{id},"def":"{kind}","x":0,"z":0,"rot":0,"w":1,"d":1,"quality":1,"sellValue":null}}"#)).unwrap()
        };
        let objects = [
            thing(10.0, "shopCounter"),
            thing(11.0, "barCounter"),
            thing(12.0, "teacherDesk"),
        ];
        let staff = |seed: f64, posts: &[f64]| StaffInfo {
            seed,
            posts: posts.to_vec(),
        };
        let list = [
            staff(1.0, &[10.0, 11.0]),
            staff(2.0, &[12.0]),
            staff(3.0, &[10.0]),
            staff(4.0, &[99.0]),
        ];
        let posts: Vec<Option<&str>> = staff_posts(&object, &list, &objects)
            .iter()
            .map(|d| d.map(|d| d.id.as_str()))
            .collect();
        assert_eq!(
            posts,
            [
                Some("barCounter"),
                Some("teacherDesk"),
                Some("shopCounter"),
                None
            ]
        );
    }

    #[test]
    fn the_servers_match_the_goldens() {
        let c = content();
        let objects: Vec<ObjectPlacement> = civic()
            .iter()
            .filter(|o| o.staff.is_some())
            .take(12)
            .enumerate()
            .map(|(i, o)| serde_json::from_str(&format!(r#"{{"id":{},"def":"{}","x":{i},"z":0,"rot":0,"w":1,"d":1,"quality":1,"sellValue":null}}"#, 100 + i, o.id)).unwrap())
            .collect();
        let staff: Vec<StaffInfo> = (0..16)
            .map(|k| StaffInfo {
                seed: (k * 7919 + 3) as f64,
                posts: vec![(100 + k % 12) as f64, (100 + (k * 5) % 12) as f64],
            })
            .collect();
        let mut check = Check::new();
        check.canon(
            "staff",
            &staff_residents(c, palettes(), 7, &staff, &objects),
            &goldens()["staff"],
        );
        check.done("staff");
    }
}
