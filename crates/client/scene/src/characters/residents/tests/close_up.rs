//! web/tests/closeUp.test.ts: the close-up body, fetched only by a view that asks for it, once; drawn for the residents
//! flagged for it; its morphs after the set's own (S-03 held the loader's half; the `Characters` half is here).

use super::*;
use crate::characters::data::CLOSE_UP;

fn flagged(id: usize, gender: &str, stage: Option<&str>) -> SimInfo {
    sim(
        id,
        gender,
        stage.map_or(serde_json::json!({}), |s| serde_json::json!({ "stage": s })),
    )
}
fn hd(files: &Public) -> Vec<String> {
    files
        .fetched
        .iter()
        .filter(|f| f.contains(".hd."))
        .cloned()
        .collect()
}
fn fresh(files: &mut Public) -> Chars {
    let mut c = Characters::new(RecView::default(), assets(), Some(content()), false, true);
    assert!(block_on(c.init(files)));
    c
}

#[test]
fn is_fetched_by_no_one_who_does_not_ask_the_residents_of_every_life_stage_are_built_without_it() {
    let mut files = Public::default();
    let mut c = fresh(&mut files);
    let stages = [
        Some("baby"),
        Some("child"),
        Some("teen"),
        None,
        Some("adult"),
        Some("elder"),
    ];
    let sims: Vec<SimInfo> = ["male", "female"]
        .iter()
        .enumerate()
        .flat_map(|(i, g)| {
            stages
                .iter()
                .enumerate()
                .map(move |(j, s)| flagged(i * 6 + j, g, *s))
        })
        .collect();
    let ids: Vec<f64> = sims.iter().map(|s| s.id).collect();
    // (Flagged, too: the flag draws it only once someone has fetched it.)
    block_on(c.build(
        &mut files,
        World {
            sims: &sims,
            objects: &[],
            close_up: &ids,
            ..World::default()
        },
        Keep::None,
    ));
    assert_eq!(
        files.fetched.iter().filter(|f| f.ends_with(".bin")).count(),
        12
    );
    assert!(hd(&files).is_empty());
    assert!(
        !c.view()
            .made
            .iter()
            .any(|p| p.ends_with(&format!(":{CLOSE_UP}")))
    );
    assert!(c.view().made.contains(&"male.child:body".to_string()));
    assert!(!c.has_close_up("male", Some("child")));
}

#[test]
fn comes_when_asked_for_once_the_familys_file_and_the_stages_and_the_residents_flagged_for_it_draw_it()
 {
    let mut files = Public::default();
    let mut c = fresh(&mut files);
    let set = c.set().unwrap();
    let own = set.morphs.clone().unwrap();
    let before = own.data.clone();
    let used = set.morph_layout.unwrap().texels;
    assert!(block_on(c.close_up(&mut files, "male", Some("child"))));
    assert!(block_on(c.close_up(&mut files, "male", Some("child"))));
    assert!(block_on(c.close_up(&mut files, "male", Some("child"))));
    assert_eq!(hd(&files), vec!["male.hd.bin", "male.child.hd.bin"]);
    assert!(c.has_close_up("male", Some("child")));
    assert!(c.has_close_up("male", None));
    assert!(!c.has_close_up("female", None));
    // One flagged for it, one not, and a woman flagged whose close-up body nobody fetched.
    let sims = [
        flagged(0, "male", Some("child")),
        flagged(1, "male", None),
        flagged(2, "female", None),
    ];
    block_on(c.build(
        &mut files,
        World {
            sims: &sims,
            objects: &[],
            close_up: &[0.0, 2.0],
            ..World::default()
        },
        Keep::None,
    ));
    let made = &c.view().made;
    assert!(made.contains(&format!("male.child:{CLOSE_UP}")));
    assert!(!made.contains(&"male.child:body".to_string()));
    assert!(made.contains(&"male:body".to_string()));
    assert!(!made.contains(&format!("male:{CLOSE_UP}")));
    assert!(made.contains(&"female:body".to_string()));
    // Its morphs: after the set's own, in a larger copy the view was given; the set's own untouched.
    let set = c.set().unwrap();
    assert!(Rc::ptr_eq(set.morphs.as_ref().unwrap(), &own));
    assert_eq!(own.data, before);
    let union = set.close_up_morphs.clone().unwrap();
    assert_eq!(c.view().morphs, vec![union.height]);
    assert!(union.height > own.height);
    assert_eq!(union.data[..used * 4], own.data[..used * 4]);
    assert!(set.morph_layout.unwrap().texels > used);
    // The close-up body's vertices that morphs move point past the set's own texels.
    let part = set
        .bodies
        .get("male.child")
        .unwrap()
        .parts
        .get(CLOSE_UP)
        .unwrap();
    let slots = part.morph.as_ref().unwrap();
    let mut moved = 0;
    for v in 0..slots.len() / 4 {
        if slots[v * 4] < 0.0 {
            continue;
        }
        moved += 1;
        assert_eq!(slots[v * 4] as usize, used);
    }
    assert!(moved > 1000);
    // A life stage's shares the base's morph slots and has its own shape.
    let base = set.bodies.get("male").unwrap().parts.get(CLOSE_UP).unwrap();
    assert_eq!(part.morph, base.morph);
    assert_ne!(part.positions, base.positions);
    assert_eq!(part.positions.len(), base.positions.len());
}

#[test]
fn that_does_not_come_leaves_the_body_drawn_and_is_asked_for_again_the_next_time() {
    let mut files = Public::default();
    let mut c = fresh(&mut files);
    files.missing.insert("female.hd.bin".into());
    let from = files.fetched.len();
    assert!(!block_on(c.close_up(&mut files, "female", None)));
    assert!(!c.has_close_up("female", None));
    let sims = [flagged(0, "female", None)];
    block_on(c.build(
        &mut files,
        World {
            sims: &sims,
            objects: &[],
            close_up: &[0.0],
            ..World::default()
        },
        Keep::None,
    ));
    assert!(c.view().made.contains(&"female:body".to_string()));
    assert!(!c.view().made.contains(&format!("female:{CLOSE_UP}")));
    assert!(c.view().morphs.is_empty());
    files.missing.clear();
    assert!(block_on(c.close_up(&mut files, "female", None)));
    assert_eq!(
        files.fetched[from..]
            .iter()
            .filter(|f| *f == "female.hd.bin")
            .count(),
        2
    );
    assert!(c.has_close_up("female", None));
}
