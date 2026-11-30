//! Households (code): a port of the parts of web/src/game/household.ts a house is furnished by (G-05: `residentsOf`,
//! `householdProblems`, for `householdBeds`); G-06 ports the rest (offers, spawns, bonds).

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;

use crate::housegen_types::Residents;

/// Who lives in a household, as a house is furnished for them: couples (partners, both grown-ups), grown-ups on their
/// own, children (with their life stages) and babies.
pub fn residents_of(content: &Content, h: &HouseholdDraft) -> Residents {
    let mut paired: Vec<&str> = Vec::new();
    let mut couples = 0.0;
    for b in &h.bonds {
        if b.preset != "partners"
            || paired.contains(&b.a.as_str())
            || paired.contains(&b.b.as_str())
        {
            continue;
        }
        let both = [&b.a, &b.b].map(|u| h.members.iter().find(|m| &m.uid == u));
        if !both
            .iter()
            .all(|m| m.is_some_and(|m| content.is_adult(m.age)))
        {
            continue;
        }
        paired.extend([b.a.as_str(), b.b.as_str()]);
        couples += 1.0;
    }
    let mut r = Residents {
        couples,
        adults: 0.0,
        children: 0.0,
        babies: 0.0,
        stages: Some(vec![]),
    };
    for m in &h.members {
        if paired.contains(&m.uid.as_str()) {
            continue;
        }
        let stage = content.stage_of(m.age);
        if content.is_adult(m.age) {
            r.adults += 1.0;
        } else if stage.is_some_and(|s| s.baby.unwrap_or(false)) {
            r.babies += 1.0;
        } else {
            r.children += 1.0;
            if let Some(s) = stage {
                r.stages.as_mut().unwrap().push(s.id.clone());
            }
        }
    }
    r
}

/// What keeps a household from being made (empty: nothing).
pub fn household_problems(content: &Content, h: &HouseholdDraft) -> Vec<String> {
    let mut problems = Vec::new();
    if h.name.trim().is_empty() {
        problems.push("Give your household a name".to_string());
    }
    if h.members.is_empty() {
        problems.push("Add at least one member".into());
    }
    if h.members.len() as f64 > content.rules.max_household {
        problems.push(format!(
            "At most {} members",
            client_base::js::number_to_string(content.rules.max_household)
        ));
    }
    if !h.members.is_empty() && !h.members.iter().any(|m| content.is_adult(m.age)) {
        problems.push("A household needs a grown-up".into());
    }
    for m in &h.members {
        let who = if m.name.trim().is_empty() {
            "Unnamed"
        } else {
            m.name.trim()
        };
        if m.name.trim().is_empty() {
            problems.push("Every member needs a name".into());
        }
        for p in content.validate_character(&m.traits, &m.perks) {
            problems.push(format!("{who}: {p}"));
        }
    }
    // (A member made younger keeps their bonds: partners only between grown-ups, as `residents_of` pairs them.)
    for b in &h.bonds {
        if b.preset != "partners" {
            continue;
        }
        let both = [&b.a, &b.b].map(|u| h.members.iter().find(|m| &m.uid == u));
        if let [Some(x), Some(y)] = both
            && !(content.is_adult(x.age) && content.is_adult(y.age))
        {
            let name = |m: &client_base::household_types::SimDraft| {
                if m.name.trim().is_empty() {
                    "Unnamed".to_string()
                } else {
                    m.name.trim().to_string()
                }
            };
            problems.push(format!(
                "{} and {}: only grown-ups can be partners",
                name(x),
                name(y)
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    // web/tests/householdBeds.test.ts: a generated house is furnished for who lives there (`housegen.rs` `fit_for`,
    // `residents_of`): a couple gets a bed for two, and a child a bed their life stage may sleep in, so a couple's
    // seventeen-year-old gets no race car bed (a child's) and no toys only a child may use; a little one may.
    use super::*;
    use crate::housegen::generate_house;
    use crate::housegen::tests::{content, templates};
    use crate::housegen_types::{Furnishing, GardenSize};

    /// A couple and their child of `age`.
    fn family(age: f64) -> HouseholdDraft {
        let member = |uid: &str, years: f64| {
            format!(
                r##"{{"uid":"{uid}","name":"{uid}","gender":"female","attractedTo":["male"],"appearance":{{"body":"#fff","skin":"#eee","hair":"#000","hairStyle":"sideSwept","height":1}},"traits":[],"perks":[],"age":{years}}}"##
            )
        };
        let json = format!(
            r#"{{"name":"Nakamura","members":[{},{},{}],"bonds":[{{"a":"jonah","b":"elif","preset":"partners"}},{{"a":"ravi","b":"jonah","preset":"parent"}},{{"a":"ravi","b":"elif","preset":"parent"}}]}}"#,
            member("jonah", 58.0),
            member("elif", 58.0),
            member("ravi", age)
        );
        serde_json::from_str(&json).unwrap()
    }

    /// Every object of the houses made for `who` on medium lots (seeds 1..n) with a bedroom each for the couple and
    /// the child (as a town houses them).
    fn furnished(who: &Residents, n: usize) -> Vec<Vec<String>> {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
        let who = Furnishing::Residents(who.clone());
        (1..=n)
            .filter_map(|k| {
                generate_house(
                    cfg,
                    info,
                    lot,
                    t.plot.width,
                    "medium",
                    k as f64 * 7919.0,
                    content().lamp_tiles,
                    content().window_tiles,
                    Some(&who),
                    Some(GardenSize::Roomy),
                )
            })
            .filter(|h| h.bedrooms >= 2.0)
            .map(|h| {
                h.objects
                    .iter()
                    .chain(h.upper.iter().flat_map(|u| &u.objects))
                    .chain(h.basement.iter().flat_map(|b| &b.objects))
                    .map(|o| o.def.clone())
                    .collect()
            })
            .collect()
    }

    fn may_use(def: &str, stage: &str) -> bool {
        let c = content();
        // (Nothing to do with it, a table: anyone's.)
        c.object(def).is_some_and(|d| {
            d.interactions.is_empty()
                || d.interactions
                    .iter()
                    .any(|it| c.may_use(d, it, Some(stage)))
        })
    }

    fn child_beds() -> Vec<String> {
        templates()
            .r#gen
            .unwrap()
            .residents
            .map(|r| r.beds.child)
            .unwrap_or_default()
    }

    #[test]
    fn a_child_is_counted_at_their_life_stage() {
        let c = content();
        assert_eq!(
            residents_of(c, &family(17.0)),
            Residents {
                couples: 1.0,
                adults: 0.0,
                children: 1.0,
                babies: 0.0,
                stages: Some(vec!["teen".into()])
            }
        );
        assert_eq!(
            residents_of(c, &family(6.0)).stages,
            Some(vec!["child".into()])
        );
        // Eighteen: a grown-up with a bed of their own.
        let r = residents_of(c, &family(18.0));
        assert_eq!((r.couples, r.adults, r.children), (1.0, 1.0, 0.0));
    }

    #[test]
    fn a_teenagers_bed_and_things_are_a_teenagers_and_the_couple_has_a_bed_for_two() {
        let c = content();
        let homes = furnished(&residents_of(c, &family(17.0)), 30);
        let child = child_beds();
        assert!(homes.len() > 10);
        for defs in &homes {
            // A bed for two and one more (a child's bed, else the bedroom's own), each one a teenager may sleep in.
            let beds: Vec<&String> = defs
                .iter()
                .filter(|d| {
                    c.object(d).and_then(|o| o.group.as_deref()) == Some("beds")
                        || child.contains(d)
                })
                .collect();
            assert!(beds.len() >= 2);
            for d in &beds {
                assert!(may_use(d, "teen"), "{d}");
            }
            assert!(!defs.iter().any(|d| d == "kidsBedCar"));
            for d in defs
                .iter()
                .filter(|d| c.object(d).and_then(|o| o.category.as_deref()) == Some("kids"))
            {
                assert!(may_use(d, "teen"), "{d}");
            }
            assert!(
                defs.iter().any(|d| c.object(d).is_some_and(
                    |o| o.slots.unwrap_or(1.0) >= 2.0 && o.group.as_deref() == Some("beds")
                ))
            );
        }
    }

    #[test]
    fn partners_made_a_child_are_a_problem() {
        let c = content();
        let mut grown = family(12.0);
        assert!(
            household_problems(c, &grown)
                .iter()
                .all(|p| !p.contains("partners"))
        );
        grown.members[1].age = 12.0;
        assert!(
            household_problems(c, &grown)
                .contains(&"jonah and elif: only grown-ups can be partners".to_string())
        );
    }

    #[test]
    fn a_little_ones_room_may_have_the_race_car_bed_and_toys() {
        let homes = furnished(&residents_of(content(), &family(6.0)), 60);
        assert!(
            homes
                .iter()
                .any(|defs| defs.iter().any(|d| d == "kidsBedCar"))
        );
        assert!(
            homes
                .iter()
                .any(|defs| defs.iter().any(|d| d == "toyBox" || d == "rockingHorse"))
        );
    }
}
