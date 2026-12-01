use super::*;
use client_base::noise::mulberry32;
use client_worldgen::shipped::{content, palettes};

fn made(seed: u32) -> (Creation, impl FnMut() -> f64) {
    let mut dice = mulberry32(f64::from(seed));
    let mut rand = move || dice.next();
    let c = Creation::new(content(), palettes(), None, vec![], true, &mut rand);
    (c, rand)
}

#[test]
fn opens_on_a_household_of_two_with_looks_and_faces() {
    let (c, _) = made(7);
    assert_eq!(c.household.members.len(), 2);
    for m in &c.household.members {
        assert!(m.appearance.top.is_some() && m.appearance.face.is_some());
    }
    let v = c.view(content(), palettes(), None, [&[], &[]], "$");
    assert_eq!(v.eyebrow, "Step 4 of 5 · Household");
    assert_eq!(v.members.len(), 2);
    assert!(v.bonds_tab);
    assert_eq!(v.traits.len(), content().traits.len());
}

#[test]
fn members_are_added_removed_and_picked_as_today() {
    let (mut c, mut rand) = made(3);
    let (content, palettes) = (content(), palettes());
    let max = content.rules.max_household as usize;
    for _ in 0..max + 2 {
        c.apply(Edit::Add, content, palettes, &mut rand);
    }
    assert_eq!(c.household.members.len(), max);
    assert_eq!(c.active, max - 1);
    c.apply(Edit::Pick(2), content, palettes, &mut rand);
    let editing = c.sim().uid.clone();
    // (A member before the one edited moves it down a place: the same one stays edited.)
    c.apply(Edit::Remove(0), content, palettes, &mut rand);
    assert_eq!(c.sim().uid, editing);
    while c.household.members.len() > 1 {
        c.apply(Edit::Remove(0), content, palettes, &mut rand);
    }
    c.apply(Edit::Remove(0), content, palettes, &mut rand);
    assert_eq!(c.household.members.len(), 1, "the last member stays");
}

#[test]
fn traits_perks_and_jobs_keep_the_rules() {
    let (mut c, mut rand) = made(11);
    let (content, palettes) = (content(), palettes());
    // Every trait asked: no more than the most, none blocked.
    for t in &content.traits {
        c.apply(Edit::Trait(t.id.clone()), content, palettes, &mut rand);
    }
    assert!(c.sim().traits.len() as f64 <= content.rules.max_traits);
    for p in &content.perks {
        c.apply(Edit::Perk(p.id.clone()), content, palettes, &mut rand);
    }
    assert!(content.perk_cost(&c.sim().perks) <= content.rules.perk_points);
    // A grown-up's job, then made a child: the job goes.
    let adult = content.adult_stages()[1].id.clone();
    let at = content
        .life_stages
        .iter()
        .position(|s| s.id == adult)
        .unwrap();
    c.apply(Edit::Stage(at), content, palettes, &mut rand);
    c.apply(Edit::Field(1), content, palettes, &mut rand);
    assert!(c.sim().job.is_some());
    let v = c.view(content, palettes, None, [&[], &[]], "$");
    assert_eq!(v.work.as_ref().map(|w| w.field), Some(1));
    c.apply(Edit::Age(4.0), content, palettes, &mut rand);
    assert!(c.sim().job.is_none());
    assert!(
        c.view(content, palettes, None, [&[], &[]], "$")
            .work
            .is_none()
    );
}

#[test]
fn problems_are_said_once_next_is_pressed() {
    let (mut c, mut rand) = made(5);
    let (content, palettes) = (content(), palettes());
    assert!(c.next(content));
    c.apply(Edit::Family(String::new()), content, palettes, &mut rand);
    assert!(
        c.view(content, palettes, None, [&[], &[]], "$")
            .problems
            .is_empty()
    );
    assert!(!c.next(content));
    let v = c.view(content, palettes, None, [&[], &[]], "$");
    assert_eq!(v.problems, vec!["Give your household a name".to_string()]);
}

#[test]
fn gender_voice_and_face_edits() {
    let (mut c, mut rand) = made(9);
    let (content, palettes) = (content(), palettes());
    let other = content
        .genders
        .iter()
        .position(|g| g.id != c.sim().gender)
        .unwrap();
    c.apply(Edit::Gender(other), content, palettes, &mut rand);
    assert_eq!(c.sim().gender, content.genders[other].id);
    let said = c.apply(Edit::RollFace, content, palettes, &mut rand);
    assert!(said.face);
    c.apply(Edit::ResetFace, content, palettes, &mut rand);
    assert!(
        !c.view(content, palettes, None, [&[], &[]], "$")
            .face_changed
    );
    c.apply(Edit::Depth(1.05), content, palettes, &mut rand);
    assert_eq!(c.sim().appearance.voice.as_ref().unwrap().depth, Some(0.95));
    let v = c.view(content, palettes, None, [&[], &[]], "$");
    assert!(v.voice_changed && (v.depth - 1.05).abs() < 1e-9);
    c.apply(Edit::ResetVoice, content, palettes, &mut rand);
    assert!(
        !c.view(content, palettes, None, [&[], &[]], "$")
            .voice_changed
    );
    assert_eq!(garment_label("top.apron"), "Apron");
    assert_eq!(garment_label("bottom.capri"), "Leggings");
}

#[test]
fn bonds_read_from_either_side() {
    let (mut c, mut rand) = made(13);
    let (content, palettes) = (content(), palettes());
    let other = c.household.members[1].uid.clone();
    c.apply(
        Edit::Bond(other, "parent".into()),
        content,
        palettes,
        &mut rand,
    );
    let v = c.view(content, palettes, None, [&[], &[]], "$");
    assert_eq!(v.bonds[0].chosen, "parent");
    c.apply(Edit::Pick(1), content, palettes, &mut rand);
    let v = c.view(content, palettes, None, [&[], &[]], "$");
    assert_eq!(v.bonds[0].chosen, "child");
    assert!(v.bonds[0].note.is_some());
}
