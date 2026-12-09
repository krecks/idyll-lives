//! buildFromUses.slow.test.ts's and editSettle.slow.test.ts's flows held to the TS's (g08.ts): the proposed layout,
//! Build untouched and painted again, the summary, and the settles of step 2's edits.
#![cfg(feature = "slow-tests")]

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::lots::remove_lots_edit;
use super::super::streets::{StreetStroke, draw_street, remove_road};
use super::super::uses::{UseStamp, paint_uses};
use super::super::villages::remove_area;
use super::*;
use crate::build::{PROPOSAL_SEED, lay_out_uses};
use crate::proposal::{
    UsesSummary, green_spots, hatched, stretches_of, town_summary, uses_summary,
};
use crate::roads::{left_of, lengths, point_at};
use crate::uses::{UseKind, uses_empty};
use client_base::protocol_town::{Hills, RoadEnd, RoadKind};

fn summary_json(s: &UsesSummary) -> Value {
    json!({ "homes": s.homes, "shops": s.shops, "parks": s.parks, "public": s.public })
}

fn kind_name(k: UseKind) -> Value {
    json!(client_base::render_types::USE_KINDS[crate::uses::use_code(k) as usize - 1])
}

/// Stamps of a 32 m brush along road `r` of `d` on `side`, its edge at the kerb.
fn along(d: &NeighbourhoodDraft, r: usize, side: f64) -> Vec<UseStamp> {
    let road = &d.roads[r];
    let ls = lengths(&road.points);
    let mut out = Vec::new();
    let mut s = 0.0;
    while s <= ls[ls.len() - 1] {
        let pa = point_at(&road.points, s, &ls);
        let n = left_of(pa.t);
        out.push(UseStamp {
            x: pa.p[0] + n[0] * side * (road.width / 2.0 + 16.0),
            z: pa.p[1] + n[1] * side * (road.width / 2.0 + 16.0),
            size: 32.0,
        });
        s += 6.0;
    }
    out
}

#[test]
fn build_from_uses_matches_the_golden() {
    let (c, t) = ct();
    let mut check = Check::new();
    let cases = [
        (
            "country",
            7.0,
            PartialWorldOptions {
                town: Some(TownSize::Town),
                villages: Some(Villages::Few),
                ..Default::default()
            },
        ),
        (
            "farm",
            11.0,
            PartialWorldOptions {
                town: Some(TownSize::Town),
                villages: Some(Villages::Few),
                ..Default::default()
            },
        ),
        (
            "seaside",
            3.0,
            PartialWorldOptions {
                town: Some(TownSize::Village),
                villages: Some(Villages::Few),
                hills: Some(Hills::Hilly),
                ..Default::default()
            },
        ),
    ];
    for (world, seed, options) in cases {
        let key = format!("build.{world}{seed}");
        let land = land_job(world, seed, &options);
        let layout = layout_job(&land, seed, &options);
        let proposal = &layout.proposal;
        check.draft(&format!("{key}.town"), &layout.town.draft);
        check.draft(&format!("{key}.plan"), &proposal.plan);
        check.draft(&format!("{key}.built"), &proposal.built);
        // (The hash's first part is `JSON.stringify` of the roads and areas, keys in the TS's order: Rust writes them in its
        // own, so only its uses' part is the TS's; Build compares Rust's hashes with Rust's.)
        let want = goldens()[format!("{key}.hash")].as_str().unwrap();
        assert_eq!(
            proposal.hash.split_once(':').unwrap().1,
            want.split_once(':').unwrap().1
        );
        assert_eq!(proposal.hash, crate::uses::layout_hash(&proposal.plan));
        check.draft(&format!("{key}.layout"), &layout.draft);
        check.value(&format!("{key}.marks"), json!(layout.marks));
        let untouched = build_job(proposal, &proposal.plan, PROPOSAL_SEED);
        check.draft(&format!("{key}.untouched"), &untouched.draft);
        assert_eq!(untouched.draft, layout.town.draft);
        assert_eq!(untouched.plan, layout.town.plan);
        assert_eq!(untouched.marks, layout.town.marks);
        let pop = |d: &NeighbourhoodDraft| {
            let mut r = stream(5.0);
            crate::people::populate(
                c,
                crate::town::fixtures::palettes(),
                t,
                d,
                None,
                crate::people::People::Rand(&mut r),
            )
            .households
        };
        assert_eq!(pop(&untouched.draft), pop(&layout.town.draft));
        let plan = &proposal.plan;
        let a0 = &plan.open.as_ref().unwrap().areas[0];
        let mid = [a0.x + a0.w / 2.0, a0.z + a0.d / 2.0];
        let erased = made_of(&paint_uses(
            plan,
            &[UseStamp {
                x: mid[0],
                z: mid[1],
                size: 64.0,
            }],
            None,
            None,
        ));
        check.draft(&format!("{key}.erased"), &erased);
        check.draft(
            &format!("{key}.erasedBuilt"),
            &build_job(proposal, &erased, PROPOSAL_SEED).draft,
        );
        let shops = made_of(&paint_uses(
            plan,
            &[UseStamp {
                x: mid[0],
                z: mid[1],
                size: 64.0,
            }],
            Some(UseKind::Shops),
            None,
        ));
        check.draft(
            &format!("{key}.shopsBuilt"),
            &build_job(proposal, &shops, PROPOSAL_SEED).draft,
        );
        let mut drawn: Option<NeighbourhoodDraft> = None;
        for i in streets_of(plan, 0.0) {
            let r = &plan.roads[i];
            let Ok(gone) = remove_road(plan, t, i as i64) else {
                continue;
            };
            let mut points = r.points.clone();
            if r.ends[0] == RoadEnd::Dead {
                points.reverse();
            }
            let Ok(e) = draw_street(
                &gone.draft,
                t,
                c,
                &StreetStroke {
                    points,
                    kind: RoadKind::Street,
                    asked: false,
                    oneway: None,
                    clear: true,
                    fill: false,
                    seed: 6.0,
                },
            ) else {
                continue;
            };
            let road = (0..e.draft.roads.len())
                .find(|&q| !gone.draft.roads.contains(&e.draft.roads[q]))
                .unwrap();
            let mut d = e.draft;
            for side in [1.0, -1.0] {
                d = made_of(&paint_uses(
                    &d,
                    &along(&d, road, side),
                    Some(UseKind::Homes),
                    None,
                ));
            }
            check.value(&format!("{key}.drawnRoad"), json!(i));
            drawn = Some(d);
            break;
        }
        let drawn = drawn.unwrap();
        check.draft(&format!("{key}.drawn"), &drawn);
        check.draft(
            &format!("{key}.drawnBuilt"),
            &build_job(proposal, &drawn, PROPOSAL_SEED).draft,
        );
        let layer = plan.open.as_ref().unwrap().uses.as_ref().unwrap();
        let mut small = plan.clone();
        small.open.as_mut().unwrap().uses = Some(uses_empty(layer.cols, layer.rows));
        for a in (1..plan.open.as_ref().unwrap().areas.len()).rev() {
            let mut s2 = small.clone();
            s2.roads.retain(|r| r.area != Some(a as f64));
            small = remove_area(&s2, a);
        }
        let kinds = [
            UseKind::Homes,
            UseKind::Shops,
            UseKind::Homes,
            UseKind::Green,
            UseKind::Public,
            UseKind::Rows,
        ];
        for (k, i) in streets_of(plan, 0.0).into_iter().take(3).enumerate() {
            for (n, side) in [1.0, -1.0].into_iter().enumerate() {
                if let Ok(e) = paint_uses(
                    &small,
                    &along(&small, i, side),
                    Some(kinds[k * 2 + n]),
                    None,
                ) {
                    small = e.draft;
                }
            }
        }
        check.draft(&format!("{key}.small"), &small);
        let sb = build_job(proposal, &small, 5.0);
        check.draft(&format!("{key}.smallBuilt"), &sb.draft);
        check.value(&format!("{key}.smallBuiltMarks"), json!(sb.marks));
        assert!(town_summary(&sb.draft).homes > 5.0);
        check.value(
            &format!("{key}.summary"),
            summary_json(&uses_summary(plan, Some(proposal))),
        );
        check.value(
            &format!("{key}.summaryRaw"),
            summary_json(&uses_summary(plan, None)),
        );
        check.value(
            &format!("{key}.summarySmall"),
            summary_json(&uses_summary(&small, None)),
        );
        check.value(
            &format!("{key}.summarySmallAnchored"),
            summary_json(&uses_summary(&small, Some(proposal))),
        );
        check.value(
            &format!("{key}.laid9"),
            summary_json(&town_summary(&lay_out_uses(
                Some(proposal),
                plan,
                t,
                c,
                9.0,
            ))),
        );
        check.draft(
            &format!("{key}.laid23"),
            &lay_out_uses(Some(proposal), plan, t, c, 23.0),
        );
        check.value(
            &format!("{key}.hatched"),
            json!(
                hatched(plan)
                    .iter()
                    .map(|b| b.to_string())
                    .collect::<String>()
            ),
        );
        check.value(
            &format!("{key}.stretches"),
            Value::Array(
                stretches_of(plan, None, None)
                    .iter()
                    .map(|s| json!({ "road": s.road, "side": s.side, "s0": s.s0, "s1": s.s1, "kind": kind_name(s.kind), "dirty": s.dirty, "mid": s.mid }))
                    .collect(),
            ),
        );
        check.value(
            &format!("{key}.spots"),
            Value::Array(
                green_spots(plan)
                    .iter()
                    .map(|g| json!({ "cells": g.cells, "centre": g.centre, "area": g.area }))
                    .collect(),
            ),
        );
    }
    check.done();
}

#[test]
fn edit_settles_match_the_goldens() {
    let (c, t) = ct();
    let mut check = Check::new();
    let options = PartialWorldOptions {
        town: Some(TownSize::Village),
        villages: Some(Villages::Few),
        size: Some(client_base::protocol_town::LandSize::Medium),
        ..Default::default()
    };
    let land = land_job("country", 7.0, &options);
    let village = town_job(&land, 7.0, &options, true);
    let plan = village.plan.clone().unwrap();
    let first = edit_settle(&plan, None, None);
    check.draft("settle.first", &first.draft);
    check.value("settle.firstMarks", json!(first.marks));
    assert_eq!(first.draft, village.draft);
    assert_eq!(Some(first.marks.clone()), village.marks);
    let home = plan
        .slots
        .iter()
        .position(|s| s.kind == crate::town_types::SlotKind::House)
        .unwrap();
    let removed = made_of(&remove_lots_edit(&plan, &BTreeSet::from([home])));
    let edited = edit_settle(
        &removed,
        Some(&first.marks),
        Some(&[plan.clone(), removed.clone()]),
    );
    check.draft("settle.removed", &edited.draft);
    check.value(
        "settle.removedProblems",
        problems_json(&super::super::checked::edited_problems(&edited.draft, t, c)),
    );
    check.value("settle.removedRefused", refused_json(&edited.refused));
    check.done();
}
