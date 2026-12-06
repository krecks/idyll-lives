//! The town edits held to the TS: `goldens/g08.ts` runs the flows the ported tests run (editLots, editBuildup,
//! buildFromUses.slow, editVillages.slow, editSettle.slow: the same worlds, edits and seeds) and writes what each step
//! gave (`goldens/editor.json`); each is made again here and compared, a draft by the FNV-1a 64 of its canonical JSON.
//! The TS tests' own checks are ported beside them (`ported.rs`).
// (The jobs the slow tests ask, unused without them.)
#![cfg_attr(not(feature = "slow-tests"), allow(dead_code))]

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde_json::{Value, json};

use super::*;
use crate::build::LaidTown;
use crate::land_follow::{EditSettled, settle_edit, settle_land};
use crate::macro_::tests::draft_value;
use crate::macro_::{LayOptions, generate_world, land_draft, lay_on};
use crate::town::fixtures::{canon, content, fnv, templates};
use crate::town_preview::preview_parts;
use crate::town_types::Templates;
use client_base::content_index::Content;
use client_base::protocol_town::{TownSize, Villages};

pub(crate) fn goldens() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| serde_json::from_str(include_str!("../../goldens/editor.json")).unwrap())
}

pub(crate) fn opts(town: Option<TownSize>, villages: Option<Villages>) -> PartialWorldOptions {
    PartialWorldOptions {
        town,
        villages,
        ..Default::default()
    }
}

/// A draft's hash as g08.ts takes it.
pub(crate) fn hash(d: &NeighbourhoodDraft) -> String {
    fnv(&canon(&draft_value(d)))
}

/// What differs from the goldens, by label.
pub(crate) struct Check {
    pub bad: Vec<String>,
}

impl Check {
    pub fn new() -> Self {
        Check { bad: Vec::new() }
    }
    fn want(&self, label: &str) -> &'static Value {
        let w = &goldens()[label];
        assert!(!w.is_null(), "{label}: not in editor.json");
        w
    }
    pub fn draft(&mut self, label: &str, d: &NeighbourhoodDraft) {
        if std::env::var("G08_FULL").is_ok() {
            let dir = std::env::var("G08_FULL").unwrap();
            let file: String = label
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            std::fs::write(format!("{dir}.{file}.json"), canon(&draft_value(d))).unwrap();
        }
        let w = self.want(label);
        if w.as_str() != Some(hash(d).as_str()) {
            self.bad.push(label.into());
        }
    }
    pub fn edit(&mut self, label: &str, e: &Edited) {
        let got = match e {
            Err(why) => json!({ "refused": why }),
            Ok(m) => {
                if let Ok(dir) = std::env::var("G08_FULL") {
                    let file: String = label
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    std::fs::write(format!("{dir}.{file}.json"), canon(&draft_value(&m.draft)))
                        .unwrap();
                }
                let mut v = json!({ "draft": hash(&m.draft), "cleared": m.cleared });
                if let Some(n) = &m.notes {
                    v["notes"] = json!(n);
                }
                if let Some(n) = &m.made {
                    v["made"] = json!(n);
                }
                if let Some(n) = m.left_out {
                    v["leftOut"] = json!(n);
                }
                v
            }
        };
        let w = self.want(label);
        if canon(w) != canon(&got) {
            self.bad
                .push(format!("{label}: {} ≠ {}", canon(&got), canon(w)));
        }
    }
    pub fn value(&mut self, label: &str, v: Value) {
        let w = self.want(label);
        if canon(w) != canon(&v) {
            let (a, b) = (canon(&v), canon(w));
            let cut = |s: &str| s.chars().take(400).collect::<String>();
            self.bad.push(format!("{label}: {} ≠ {}", cut(&a), cut(&b)));
        }
    }
    pub fn done(self) {
        assert!(
            self.bad.is_empty(),
            "{} differ from the TS:\n{}",
            self.bad.len(),
            self.bad.join("\n")
        );
    }
}

/// The draft an edit made (panicking with why it was refused).
pub(crate) fn made_of(e: &Edited) -> NeighbourhoodDraft {
    match e {
        Ok(m) => m.draft.clone(),
        Err(why) => panic!("refused: {why}"),
    }
}

// ---- `runTownJob`'s jobs, as the tests ask them (`client_game::jobs` runs them in the town worker) ----

/// The `land` job's draft.
pub(crate) fn land_job(
    world: &str,
    seed: f64,
    options: &PartialWorldOptions,
) -> NeighbourhoodDraft {
    land_draft(content(), world, options, seed)
}

/// A town just laid with its land settled under it, and its plan and marks (`laidOut`).
pub(crate) struct Laid {
    pub draft: NeighbourhoodDraft,
    pub plan: Option<NeighbourhoodDraft>,
    pub marks: Option<Vec<String>>,
}

pub(crate) fn laid_out(laid: &NeighbourhoodDraft) -> Laid {
    let (c, t) = (content(), templates());
    let settled = settle_land(
        laid,
        |d| preview_parts(c, t, d),
        None,
        &c.career_categories,
        false,
    );
    let draft = settled.draft;
    let land = laid.open.as_ref().and_then(|o| o.land.as_ref());
    let plan = match (draft.open.as_ref(), land) {
        (Some(o), Some(l)) if l.seeded == "follow" && o.land.as_ref() != Some(l) => {
            let mut p = draft.clone();
            p.open.as_mut().unwrap().land = Some(l.clone());
            Some(p)
        }
        _ => None,
    };
    Laid {
        marks: plan.as_ref().map(|_| settled.marks),
        plan,
        draft,
    }
}

/// The `town` job: `land`'s town from `seed`, its water kept as planned or not.
pub(crate) fn town_job(
    land: &NeighbourhoodDraft,
    seed: f64,
    options: &PartialWorldOptions,
    water_kept: bool,
) -> Laid {
    let lay = LayOptions {
        town_seed: Some(seed),
        water_kept,
        ..Default::default()
    };
    let laid = lay_on(
        content(),
        templates(),
        land,
        options,
        &lay,
        Some(&land.name),
        &mut |_| {},
    )
    .unwrap();
    laid_out(&laid)
}

/// A town's plan as step 2 edits it (the land as laid under it).
pub(crate) fn plan_of(world: &str, seed: f64, options: &PartialWorldOptions) -> NeighbourhoodDraft {
    let land = land_job(world, seed, options);
    town_job(&land, seed, options, true)
        .plan
        .expect("the town has no plan")
}

/// The `layout` job: the town laid and settled, its proposal, and the layout's streets settled as an edit is.
pub(crate) struct Layout {
    pub town: Laid,
    pub proposal: crate::proposal::Proposal,
    pub draft: NeighbourhoodDraft,
    pub marks: Vec<String>,
}

pub(crate) fn layout_job(
    land: &NeighbourhoodDraft,
    seed: f64,
    options: &PartialWorldOptions,
) -> Layout {
    let town = town_job(land, seed, options, true);
    let proposal = crate::proposal::proposal_of(
        &town.draft,
        town.plan.as_ref(),
        town.marks.as_deref(),
        templates(),
    );
    let settled = edit_settle(&proposal.plan, None, None);
    Layout {
        town,
        proposal,
        draft: settled.draft,
        marks: settled.marks,
    }
}

/// The `build` job.
pub(crate) fn build_job(
    proposal: &crate::proposal::Proposal,
    plan: &NeighbourhoodDraft,
    seed: f64,
) -> LaidTown {
    crate::build::build_from_uses(Some(proposal), plan, templates(), content(), seed)
}

/// The `edit` job's settle (`settleEdit`, the preview's parts).
pub(crate) fn edit_settle(
    plan: &NeighbourhoodDraft,
    before: Option<&[String]>,
    steps: Option<&[NeighbourhoodDraft]>,
) -> EditSettled<crate::land_follow::FollowParts> {
    let (c, t) = (content(), templates());
    settle_edit(plan, |d| preview_parts(c, t, d), before, steps)
}

pub(crate) fn ct() -> (&'static Content, &'static Templates) {
    (content(), templates())
}

/// `draft` with road `road` stripped bare: every lot fronting it gone.
pub(crate) fn bare(d: &NeighbourhoodDraft, road: usize) -> NeighbourhoodDraft {
    let e = super::ground::entries_of(d, templates());
    let gone: BTreeSet<usize> = d
        .slots
        .iter()
        .enumerate()
        .filter(|(i, _)| e[*i].road == road as i64)
        .map(|(_, s)| s.index as usize)
        .collect();
    super::lots::remove_lots(d, &gone)
}

/// The roads of area `area` (streets and lanes) by length, longest first.
pub(crate) fn streets_of(d: &NeighbourhoodDraft, area: f64) -> Vec<usize> {
    use client_base::protocol_town::RoadKind;
    let mut v: Vec<(usize, f64)> = d
        .roads
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.area == Some(area)
                && matches!(r.kind, Some(RoadKind::Street) | Some(RoadKind::Lane))
                && r.bridge.is_none()
        })
        .map(|(i, r)| (i, *crate::roads::lengths(&r.points).last().unwrap()))
        .collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    v.into_iter().map(|x| x.0).collect()
}

/// The generated hamlet editLots edits.
pub(crate) fn hamlet() -> &'static NeighbourhoodDraft {
    static H: OnceLock<NeighbourhoodDraft> = OnceLock::new();
    H.get_or_init(|| {
        generate_world(
            content(),
            templates(),
            "country",
            4245.0,
            None,
            &mut |_| {},
            &opts(Some(TownSize::Hamlet), Some(Villages::None)),
            None,
        )
        .unwrap()
    })
}

/// A spot as the TS writes one.
pub(crate) fn spot_json(s: &ground::RoadSpot) -> Value {
    json!({ "road": s.road, "s": s.s, "side": s.side })
}

mod brush;
mod build;
mod buildup;
mod lots;
mod slow;
mod streets;
mod villages;

/// An edit job's refusals as the TS writes them.
pub(crate) fn refused_json(r: &[crate::land_follow::EditRefusal]) -> Value {
    Value::Array(
        r.iter()
            .map(|x| {
                let mut v = json!({ "op": x.op, "why": x.why, "at": x.at });
                if let Some(w) = x.width {
                    v["width"] = json!(w);
                }
                v
            })
            .collect(),
    )
}

/// What a check found, as the TS writes it.
pub(crate) fn problems_json(p: &crate::town_check::Problems) -> Value {
    json!({ "hard": p.hard, "soft": p.soft })
}
