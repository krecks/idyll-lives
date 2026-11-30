//! Smoke checks while porting (replaced by the ported tests).
use super::*;
use crate::macro_::generate_world;
use crate::town::fixtures::{content, templates};
use client_base::protocol_town::{TownSize, Villages};

pub(crate) fn hamlet() -> &'static NeighbourhoodDraft {
    static H: std::sync::OnceLock<NeighbourhoodDraft> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        let o = PartialWorldOptions { town: Some(TownSize::Hamlet), villages: Some(Villages::None), ..Default::default() };
        generate_world(content(), templates(), "country", 4245.0, None, &mut |_| {}, &o, None).unwrap()
    })
}

#[test]
fn smoke() {
    let (c, t) = (content(), templates());
    let h = hamlet();
    let e = ground::entries_of(h, t);
    assert_eq!(e.len(), h.slots.len());
    let road = 0;
    let f = lots::fill_street(h, t, c, road, 11.0);
    println!("fill {:?}", f.as_ref().map(|m| m.draft.slots.len()));
    let p = crate::proposal::proposal_of(h, None, None, t);
    let b = crate::build::lay_out_uses(Some(&p), &p.plan, t, c, 3.0);
    println!("built {} lots (was {})", b.slots.len(), h.slots.len());
    let probs = checked::edited_problems(h, t, c);
    println!("{:?}", probs);
}
