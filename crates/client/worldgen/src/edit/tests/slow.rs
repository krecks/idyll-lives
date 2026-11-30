//! The rest of the slow tests tests.md gives G-08: editBuildup.slow, relaidTown.slow, buildFromUses.slow's summary,
//! density, village and brush cases, editSettle.slow's bridge, lot-removal and undo cases; the same cases and values.
#![allow(clippy::needless_range_loop)]
#![cfg(feature = "slow-tests")]

use std::collections::BTreeSet;

use super::super::buildup::{BuildMode, BuildUpOp, build_up};
use super::super::lots::remove_lots_edit;
use super::super::streets::{StreetStroke, draw_street};
use super::super::uses::{UseStamp, paint_uses};
use super::*;
use crate::build::{PROPOSAL_SEED, lay_out_uses};
use crate::edit_history::TownHistory;
use crate::land::{LAND_CELL, height_at};
use crate::land_brush::{Brush, LandTool};
use crate::land_edit::{
    LandEditor, LandEditorOptions, deck_tiles, survey_draft, wet_tile, wet_tiles,
};
use crate::land_masks::{rle, unrle};
use crate::place_lots::place_of_template;
use crate::proposal::{town_summary, uses_summary};
use crate::roads::{Pt, RoadIndex, left_of, lengths, nearest, point_at};
use crate::town_types::{LotSize, SlotKind, plot_rect};
use crate::uses::{USE_CELL, UseKind, unpack_uses, uses_empty};
use client_base::protocol_town::{
    Hills, LandSize, RoadEnd, RoadKind, RoadPlan, WorldZone, ZoneKind,
};

fn street(points: Vec<Pt>, clear: bool, seed: f64) -> StreetStroke {
    StreetStroke {
        points,
        kind: RoadKind::Street,
        asked: false,
        oneway: None,
        clear,
        fill: false,
        seed,
    }
}

/// Road networks as the sim joins them (support/roads.ts `networks`).
fn networks(roads: &[RoadPlan]) -> usize {
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(p: &mut Vec<usize>, i: usize) -> usize {
        if p[i] == i {
            return i;
        }
        let r = find(p, p[i]);
        p[i] = r;
        r
    }
    for (i, r) in roads.iter().enumerate() {
        for end in [r.points[0], r.points[r.points.len() - 1]] {
            for (j, o) in roads.iter().enumerate() {
                if j != i
                    && nearest(&o.points, end[0], end[1], None).dist
                        <= o.width.max(r.width) / 2.0 + 1.0
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    (0..roads.len())
        .map(|i| find(&mut parent, i))
        .collect::<BTreeSet<_>>()
        .len()
}

// ---- editBuildup.slow ----

#[test]
fn on_hilly_land_the_settle_takes_every_lot_a_street_is_built_up_with() {
    let (c, t) = ct();
    let o = PartialWorldOptions {
        town: Some(TownSize::Town),
        villages: Some(Villages::Few),
        size: Some(LandSize::Medium),
        hills: Some(Hills::Hilly),
        ..Default::default()
    };
    let hilly = plan_of("heath", 5.0, &o);
    let mut built = 0;
    for road in streets_of(&hilly, 0.0).into_iter().take(3) {
        let b = bare(&hilly, road);
        let Ok(e) = build_up(
            &b,
            t,
            c,
            BuildUpOp {
                road,
                mode: BuildMode::Both,
                seed: 1.0,
            },
        ) else {
            continue;
        };
        built += e.draft.slots.len() - b.slots.len();
        assert_eq!(
            edit_settle(&e.draft, None, Some(&[b.clone(), e.draft.clone()])).refused,
            Vec::new()
        );
    }
    assert!(built > 10);
}

// ---- relaidTown.slow ----

#[test]
fn a_lake_over_the_town_the_town_laid_again() {
    let (c, t) = ct();
    for (kind, seed, o) in [
        (
            "country",
            4242.0,
            opts(Some(TownSize::Village), Some(Villages::Few)),
        ),
        (
            "river",
            7.0,
            opts(Some(TownSize::Village), Some(Villages::Few)),
        ),
    ] {
        let draft = generate_world(c, t, kind, seed, None, &mut |_| {}, &o, None).unwrap();
        let land = survey_draft(&draft);
        let mut editor = LandEditor::new(land, Box::new(|_, _| 1.0), LandEditorOptions::default());
        let a = &draft.open.as_ref().unwrap().areas[0];
        let (cx, cz) = (a.x + a.w / 2.0, a.z + a.d / 2.0);
        editor.begin(
            Brush {
                tool: LandTool::Lake,
                radius: 60.0,
                strength: 0.6,
                height: None,
            },
            cx,
            cz,
        );
        editor.end();
        let land = editor.land.clone();
        assert!(wet_tile(&land, cx.floor(), cz.floor()));
        assert!(land.edited);
        let relaid = generate_world(c, t, kind, seed, None, &mut |_| {}, &o, Some(&land)).unwrap();
        assert_eq!(relaid.name, draft.name);
        assert_eq!(relaid.width, land.cols * LAND_CELL);
        let town_roads = |d: &NeighbourhoodDraft| {
            d.roads
                .iter()
                .filter(|r| {
                    r.area == Some(0.0)
                        && !matches!(r.kind, Some(RoadKind::Trail) | Some(RoadKind::Country))
                })
                .count()
        };
        assert_eq!(town_roads(&relaid), town_roads(&draft));
        let homes = |d: &NeighbourhoodDraft| {
            d.slots.iter().filter(|s| s.kind == SlotKind::House).count() as f64
        };
        assert!(homes(&relaid) > homes(&draft) * 0.6);
        assert_eq!(networks(&relaid.roads), 1, "{kind} {seed}: networks");
        let decks: Vec<&RoadPlan> = relaid
            .roads
            .iter()
            .filter(|r| r.bridge.is_some_and(|b| b[1] > b[0]))
            .collect();
        if kind == "river" {
            assert!(!decks.is_empty());
        }
        for r in &decks {
            assert!(r.bridge.unwrap()[1] - r.bridge.unwrap()[0] <= 45.0);
        }
        let shaped = relaid.open.as_ref().unwrap().land.clone().unwrap();
        assert!(shaped.edited);
        let (w, d) = (relaid.width as usize, relaid.depth as usize);
        let water = unrle(&relaid.open.as_ref().unwrap().water, w * d);
        for s in &relaid.slots {
            let r = plot_rect(t, s);
            for z in r.z as usize..(r.z + r.d) as usize {
                for x in r.x as usize..(r.x + r.w) as usize {
                    assert_eq!(water[z * w + x], 0, "{} in the water", s.name);
                }
            }
        }
        for r in &relaid.roads {
            for &[x, z] in &r.points {
                if x >= 0.0 && z >= 0.0 && x < w as f64 && z < d as f64 {
                    assert_eq!(water[z.floor() as usize * w + x.floor() as usize], 0);
                }
            }
        }
        let mut deck = BTreeSet::new();
        for r in &decks {
            deck_tiles(r, r.bridge.unwrap(), w as f64, d as f64, |tile| {
                deck.insert(tile);
            });
        }
        let mut wet = 0;
        for z in (0..d).step_by(4) {
            for x in (0..w).step_by(4) {
                if !deck.contains(&(z * w + x))
                    && wet_tile(&shaped, x as f64, z as f64) != (water[z * w + x] != 0)
                {
                    wet += 1;
                }
            }
        }
        assert_eq!(wet, 0);
        assert!(
            relaid
                .open
                .as_ref()
                .unwrap()
                .zones
                .iter()
                .any(|z| z.kind == ZoneKind::Water)
        );
        for s in relaid.slots.iter().take(20) {
            let r = plot_rect(t, s);
            let k = client_base::js::round((r.z + r.d / 2.0) / LAND_CELL) * shaped.cols
                + client_base::js::round((r.x + r.w / 2.0) / LAND_CELL);
            assert_eq!(shaped.h[k as usize], 0);
        }
        assert!(land.h.iter().zip(&shaped.h).any(|(a, b)| a != b));
    }
}

// ---- buildFromUses.slow ----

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

fn country7() -> &'static Layout {
    static L: OnceLock<Layout> = OnceLock::new();
    L.get_or_init(|| {
        let o = opts(Some(TownSize::Town), Some(Villages::Few));
        layout_job(&land_job("country", 7.0, &o), 7.0, &o)
    })
}

#[test]
fn step_2s_summary_is_within_a_quarter_of_what_build_makes() {
    let (c, t) = ct();
    let p = &country7().proposal;
    let close = |what: &str, est: f64, got: f64, share: f64| {
        assert!(
            (est - got).abs() <= 3f64.max(share * got),
            "{what}: {est} for {got}"
        )
    };
    let layer = p.plan.open.as_ref().unwrap().uses.clone().unwrap();
    let mut small = p.plan.clone();
    small.open.as_mut().unwrap().uses = Some(uses_empty(layer.cols, layer.rows));
    let bare_plan = small.clone();
    let kinds = [
        UseKind::Homes,
        UseKind::Shops,
        UseKind::Rows,
        UseKind::Green,
        UseKind::Public,
        UseKind::Homes,
        UseKind::Shops,
        UseKind::Homes,
    ];
    for (k, i) in streets_of(&p.plan, 0.0).into_iter().take(4).enumerate() {
        for (n, side) in [1.0, -1.0].into_iter().enumerate() {
            if let Ok(e) = paint_uses(
                &small,
                &along(&small, i, side),
                Some(kinds[(k * 2 + n) % kinds.len()]),
                None,
            ) {
                small = e.draft;
            }
        }
    }
    let farm = {
        let o = opts(Some(TownSize::Town), Some(Villages::Few));
        layout_job(&land_job("farm", 11.0, &o), 11.0, &o).proposal
    };
    assert_eq!(
        uses_summary(&p.plan, Some(p)),
        town_summary(&build_job(p, &p.plan, PROPOSAL_SEED).draft)
    );
    assert_eq!(
        uses_summary(&bare_plan, Some(p)),
        uses_summary(&bare_plan, None)
    );
    for (what, prop, plan, share) in [
        ("country proposal", p, &p.plan, 0.3),
        ("country painted", p, &small, 0.3),
        ("farm proposal", &farm, &farm.plan, 0.25),
    ] {
        let got = town_summary(&lay_out_uses(Some(prop), plan, t, c, 9.0));
        let est = uses_summary(plan, None);
        close(&format!("{what} homes"), est.homes, got.homes, share);
        close(&format!("{what} shops"), est.shops, got.shops, share);
        close(&format!("{what} parks"), est.parks, got.parks, share);
        close(&format!("{what} public"), est.public, got.public, share);
    }
}

#[test]
fn a_street_drawn_out_of_the_town_into_the_open_moves_the_summary_by_what_it_changes() {
    let (c, t) = ct();
    let p = &country7().proposal;
    let plan = &p.plan;
    let exact = town_summary(&p.built);
    let (w, d) = (plan.width, plan.depth);
    let index = RoadIndex::new(&plan.roads);
    let mut edited: Option<NeighbourhoodDraft> = None;
    'all: for i in streets_of(plan, 0.0) {
        let r = &plan.roads[i];
        let ls = lengths(&r.points);
        let mut s = 20.0;
        while s < ls[ls.len() - 1] - 20.0 {
            let pa = point_at(&r.points, s, &ls);
            for side in [1.0, -1.0] {
                let n = left_of(pa.t);
                let n = [n[0] * side, n[1] * side];
                let end = [pa.p[0] + n[0] * 126.0, pa.p[1] + n[1] * 126.0];
                if end[0] < 20.0 || end[1] < 20.0 || end[0] > w - 20.0 || end[1] > d - 20.0 {
                    continue;
                }
                if [40.0, 80.0, 120.0].iter().any(|&dd| {
                    index
                        .nearest(pa.p[0] + n[0] * dd, pa.p[1] + n[1] * dd, Some(30.0))
                        .is_some()
                }) {
                    continue;
                }
                let Ok(e) = draw_street(
                    plan,
                    t,
                    c,
                    &street(
                        vec![[pa.p[0] + n[0] * 6.0, pa.p[1] + n[1] * 6.0], end],
                        true,
                        3.0,
                    ),
                ) else {
                    continue;
                };
                if e.draft.roads.len() == plan.roads.len() + 1 && e.draft.roads[i] == plan.roads[i]
                {
                    edited = Some(e.draft);
                    break 'all;
                }
            }
            s += 10.0;
        }
    }
    let edited = edited.expect("no dead end could be drawn out of the town");
    let est = uses_summary(&edited, Some(p));
    let got = town_summary(&build_job(p, &edited, PROPOSAL_SEED).draft);
    for (k, e, x, g) in [
        ("homes", est.homes, exact.homes, got.homes),
        ("shops", est.shops, exact.shops, got.shops),
        ("parks", est.parks, exact.parks, got.parks),
        ("public", est.public, exact.public, got.public),
    ] {
        assert!((e - x).abs() <= 2f64.max(0.05 * x), "{k}: {e} vs {x}");
        assert!((e - g).abs() <= 3f64.max(0.1 * g), "{k}: {e} vs built {g}");
    }
}

#[test]
fn built_again_from_another_seed_an_untouched_layout_is_about_as_dense_as_the_generators_town() {
    let (c, t) = ct();
    let worlds = [
        (
            "country",
            7.0,
            opts(Some(TownSize::Town), Some(Villages::Few)),
        ),
        (
            "farm",
            11.0,
            opts(Some(TownSize::Town), Some(Villages::Few)),
        ),
        (
            "seaside",
            3.0,
            PartialWorldOptions {
                hills: Some(Hills::Hilly),
                ..opts(Some(TownSize::Village), Some(Villages::Few))
            },
        ),
        (
            "river",
            5.0,
            opts(Some(TownSize::Town), Some(Villages::Few)),
        ),
        (
            "mountain",
            8.0,
            PartialWorldOptions {
                hills: Some(Hills::Mountains),
                ..opts(Some(TownSize::Town), Some(Villages::Few))
            },
        ),
        (
            "country",
            21.0,
            opts(Some(TownSize::City), Some(Villages::Few)),
        ),
    ];
    let density = |d: &NeighbourhoodDraft| {
        let s = town_summary(d);
        [
            d.slots
                .iter()
                .filter(|s| {
                    s.kind == SlotKind::House
                        && !matches!(s.lot, Some(LotSize::Farm) | Some(LotSize::Terrace))
                })
                .count() as f64,
            d.slots
                .iter()
                .filter(|s| s.lot == Some(LotSize::Terrace))
                .count() as f64,
            s.shops,
            d.slots
                .iter()
                .filter(|s| s.kind == SlotKind::Flats || place_of_template(&s.template).is_some())
                .count() as f64,
            s.parks,
            s.public,
        ]
    };
    let mut total = [[0.0f64; 2]; 6];
    for (world, seed, o) in worlds {
        let l = layout_job(&land_job(world, seed, &o), seed, &o);
        let generated = density(&l.town.draft);
        let built: Vec<[f64; 6]> = [9.0, 23.0]
            .iter()
            .map(|&s| density(&lay_out_uses(Some(&l.proposal), &l.proposal.plan, t, c, s)))
            .collect();
        for k in 0..6 {
            total[k][0] += generated[k];
            total[k][1] += (built[0][k] + built[1][k]) / 2.0;
        }
    }
    let within = [0.15, 0.15, 0.25, 0.15, 0.25, 0.15];
    for k in 0..6 {
        assert!(
            (total[k][1] / total[k][0] - 1.0).abs() <= within[k],
            "kind {k}: {:?}",
            total[k]
        );
    }
}

#[test]
fn a_cluster_painted_along_a_street_of_no_area_far_from_every_town_is_a_village_of_its_own() {
    let (c, t) = ct();
    let p = &country7().proposal;
    let plan = &p.plan;
    let areas = &plan.open.as_ref().unwrap().areas;
    let mid = |a: &client_base::protocol_town::TownArea| [a.x + a.w / 2.0, a.z + a.d / 2.0];
    let mut painted: Option<NeighbourhoodDraft> = None;
    'all: for r in (0..plan.roads.len()).filter(|&i| {
        plan.roads[i].kind == Some(RoadKind::Country) && plan.roads[i].bridge.is_none()
    }) {
        let road = &plan.roads[r];
        let ls = lengths(&road.points);
        let mut s = 60.0;
        while s < ls[ls.len() - 1] - 60.0 {
            let pa = point_at(&road.points, s, &ls);
            for side in [1.0, -1.0] {
                let n = left_of(pa.t);
                let n = [n[0] * side, n[1] * side];
                let cc = [pa.p[0] + n[0] * 70.0, pa.p[1] + n[1] * 70.0];
                if areas
                    .iter()
                    .any(|a| (mid(a)[0] - cc[0]).hypot(mid(a)[1] - cc[1]) < 200.0)
                {
                    continue;
                }
                let Ok(e) = draw_street(
                    plan,
                    t,
                    c,
                    &street(
                        vec![pa.p, [pa.p[0] + n[0] * 140.0, pa.p[1] + n[1] * 140.0]],
                        false,
                        4.0,
                    ),
                ) else {
                    continue;
                };
                let at = e.draft.roads.len() - 1;
                let mut d = e.draft;
                d.roads[at] = RoadPlan {
                    kind: Some(RoadKind::Street),
                    width: 6.0,
                    area: None,
                    ..d.roads[at].clone()
                };
                for sd in [1.0, -1.0] {
                    d = made_of(&paint_uses(
                        &d,
                        &along(&d, at, sd),
                        Some(UseKind::Homes),
                        None,
                    ));
                }
                painted = Some(d);
                break 'all;
            }
            s += 40.0;
        }
    }
    let painted = painted.unwrap();
    let built = build_job(p, &painted, PROPOSAL_SEED).draft;
    let bareas = &built.open.as_ref().unwrap().areas;
    let fresh = bareas.len() - 1;
    assert_eq!(bareas.len(), areas.len() + 1);
    assert!(!areas.iter().any(|a| a.name == bareas[fresh].name));
    assert!(
        built
            .slots
            .iter()
            .filter(|s| s.area == Some(fresh as f64))
            .count()
            >= 4
    );
    let name = painted.roads[painted.roads.len() - 1].name.clone();
    assert_eq!(
        built
            .roads
            .iter()
            .find(|r| r.name == name)
            .and_then(|r| r.area),
        Some(fresh as f64)
    );
    let had: BTreeSet<String> = super::super::checked::edited_problems(&painted, t, c)
        .hard
        .into_iter()
        .collect();
    assert_eq!(
        super::super::checked::edited_problems(&built, t, c)
            .hard
            .into_iter()
            .filter(|h| !had.contains(h))
            .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
}

#[test]
fn the_brush_never_paints_water_or_a_road_on_a_place() {
    let o = PartialWorldOptions {
        hills: Some(Hills::Hilly),
        ..opts(Some(TownSize::Village), Some(Villages::Few))
    };
    let l = layout_job(&land_job("seaside", 3.0, &o), 3.0, &o);
    let plan = &l.proposal.plan;
    let mut stamps = Vec::new();
    let mut z = 0.0;
    while z <= plan.depth {
        let mut x = 0.0;
        while x <= plan.width {
            stamps.push(UseStamp { x, z, size: 64.0 });
            x += 40.0;
        }
        z += 40.0;
    }
    let layer = made_of(&paint_uses(plan, &stamps, Some(UseKind::Green), None))
        .open
        .unwrap()
        .uses
        .unwrap();
    let cells = unpack_uses(&layer);
    let water = unrle(
        &plan.open.as_ref().unwrap().water,
        (plan.width * plan.depth) as usize,
    );
    let ways: Vec<RoadPlan> = plan
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let roads = RoadIndex::new(&ways);
    let mut wet = 0;
    for k in 0..cells.len() {
        let (x, z) = (
            ((k % layer.cols as usize) as f64 + 0.5) * USE_CELL,
            ((k / layer.cols as usize) as f64 + 0.5) * USE_CELL,
        );
        let on = water[(z.floor() * plan.width + x.floor()) as usize] == 1;
        if on {
            wet += 1;
        }
        if cells[k] == 0 {
            continue;
        }
        assert!(!on);
        assert!(!roads.on_road(x, z, 0.0, None));
    }
    assert!(wet > 0);
}

// ---- editSettle.slow ----

fn village7() -> &'static Laid {
    static V: OnceLock<Laid> = OnceLock::new();
    V.get_or_init(|| {
        let o = PartialWorldOptions {
            size: Some(LandSize::Medium),
            ..opts(Some(TownSize::Village), Some(Villages::Few))
        };
        town_job(&land_job("country", 7.0, &o), 7.0, &o, true)
    })
}

/// Nothing of `plan` given up in `settled`.
fn kept_all(settled: &NeighbourhoodDraft, plan: &NeighbourhoodDraft) {
    assert_eq!(settled.slots, plan.slots);
    assert_eq!(settled.roads, plan.roads);
    assert_eq!(
        settled.open.as_ref().and_then(|o| o.car_parks.clone()),
        plan.open.as_ref().and_then(|o| o.car_parks.clone())
    );
    assert_eq!(
        settled.open.as_ref().and_then(|o| o.places.clone()),
        plan.open.as_ref().and_then(|o| o.places.clone())
    );
    assert_eq!(
        settled.diagnostics.as_ref().and_then(|d| d.slopes),
        plan.diagnostics.as_ref().and_then(|d| d.slopes)
    );
}

#[test]
fn a_street_bridged_over_a_river_keeps_its_deck_dry_for_walkers_once_settled() {
    let (c, t) = ct();
    let o = PartialWorldOptions {
        size: Some(LandSize::Medium),
        ..opts(Some(TownSize::Village), Some(Villages::Few))
    };
    let plan = town_job(&land_job("river", 7.0, &o), 7.0, &o, true)
        .plan
        .unwrap();
    let (w, d) = (plan.width, plan.depth);
    let wet = unrle(&plan.open.as_ref().unwrap().water, (w * d) as usize);
    let wet_at = |[x, z]: Pt| {
        x >= 0.0 && z >= 0.0 && x < w && z < d && wet[(z.floor() * w + x.floor()) as usize] == 1
    };
    let had = plan.roads.iter().filter(|r| r.bridge.is_some()).count();
    let mut tries = 0;
    for r in &plan.roads {
        if r.kind == Some(RoadKind::Trail) || r.bridge.is_some() {
            continue;
        }
        let ls = lengths(&r.points);
        let mut s = 20.0;
        while s < ls[ls.len() - 1] - 20.0 {
            let pa = point_at(&r.points, s, &ls);
            for side in [1.0, -1.0] {
                let dir = [-pa.t[1] * side, pa.t[0] * side];
                let (mut into, mut out) = (-1.0, -1.0);
                let mut dd = 4.0;
                while dd < 120.0 {
                    let wt = wet_at([pa.p[0] + dir[0] * dd, pa.p[1] + dir[1] * dd]);
                    if wt && into < 0.0 {
                        into = dd;
                    }
                    if !wt && into >= 0.0 {
                        out = dd;
                        break;
                    }
                    dd += 1.0;
                }
                if into < 0.0 || into > 50.0 || out < 0.0 || out - into > 35.0 {
                    continue;
                }
                let Ok(e) = draw_street(
                    &plan,
                    t,
                    c,
                    &street(
                        vec![pa.p, [pa.p[0] + dir[0] * 2000.0, pa.p[1] + dir[1] * 2000.0]],
                        false,
                        3.0,
                    ),
                ) else {
                    continue;
                };
                if e.draft.roads.iter().filter(|q| q.bridge.is_some()).count() <= had {
                    continue;
                }
                tries += 1;
                assert!(tries <= 6, "no bridge settled");
                let settled = edit_settle(&e.draft, None, Some(&[plan.clone(), e.draft.clone()]));
                if !settled.refused.is_empty() {
                    continue;
                }
                kept_all(&settled.draft, &e.draft);
                let walk = unrle(
                    &settled.draft.open.as_ref().unwrap().water,
                    (w * d) as usize,
                );
                let water = wet_tiles(
                    settled.draft.open.as_ref().unwrap().land.as_ref().unwrap(),
                    w as usize,
                    d as usize,
                );
                let mut over = 0;
                for q in &settled.draft.roads {
                    let Some(b) = q.bridge else { continue };
                    deck_tiles(q, b, w, d, |tile| {
                        assert_eq!(walk[tile], 0);
                        if water[tile] != 0 {
                            over += 1;
                        }
                    });
                }
                assert!(over > 100);
                assert!(walk.iter().map(|&x| x as usize).sum::<usize>() > over);
                return;
            }
            s += 12.0;
        }
    }
    panic!("no street could be bridged over the river");
}

#[test]
fn the_town_job_gives_the_marks_its_first_settle_finds_a_lot_removed_moves_the_land_only_round_itself()
 {
    let v = village7();
    let plan = v.plan.clone().unwrap();
    let first = edit_settle(&plan, None, None);
    assert_eq!(v.marks.as_ref(), Some(&first.marks));
    assert_eq!(
        plan.open.as_ref().unwrap().gentle.as_ref().map(|g| g.len()),
        Some(plan.open.as_ref().unwrap().areas.len())
    );
    let sig = |e: &crate::land_follow::EditSettled<crate::land_follow::FollowParts>| {
        crate::built_surface::built_surface_of(
            &crate::land_follow::surface_world(&e.world),
            e.draft.open.as_ref().unwrap().land.clone().unwrap(),
        )
        .roads_sig()
    };
    let land = first.draft.open.as_ref().unwrap().land.clone().unwrap();
    let mut tried = 0;
    for (i, s) in plan.slots.iter().enumerate() {
        if s.kind != SlotKind::House || i % 5 != 0 {
            continue;
        }
        let removed = made_of(&remove_lots_edit(&plan, &BTreeSet::from([i])));
        let e = edit_settle(
            &removed,
            Some(&first.marks),
            Some(&[plan.clone(), removed.clone()]),
        );
        assert!(e.refused.is_empty());
        let b = &e.draft.open.as_ref().unwrap().land.as_ref().unwrap().h;
        let mut far: f64 = 0.0;
        for k in 0..land.h.len() {
            if land.h[k] == b[k] {
                continue;
            }
            let (x, z) = (
                (k % land.cols as usize) as f64 * LAND_CELL,
                (k / land.cols as usize) as f64 * LAND_CELL,
            );
            let (sw, sd) = (s.w.unwrap_or(20.0), s.d.unwrap_or(20.0));
            far = far.max(
                (s.x - x)
                    .max(0.0)
                    .max(x - s.x - sw)
                    .hypot((s.z - z).max(0.0).max(z - s.z - sd)),
            );
        }
        assert!(far < 20.0);
        assert_eq!(sig(&e), sig(&first));
        tried += 1;
        if tried == 3 {
            return;
        }
    }
    panic!("fewer than three homes to remove");
}

#[test]
fn undo_settles_to_the_same_bytes() {
    let plan = village7().plan.clone().unwrap();
    let mut history = TownHistory::new(std::sync::Arc::new(plan.clone()));
    let home = plan
        .slots
        .iter()
        .position(|s| s.kind == SlotKind::House)
        .unwrap();
    let removed = made_of(&remove_lots_edit(&plan, &BTreeSet::from([home])));
    history.push(std::sync::Arc::new(removed.clone()));
    let first = edit_settle(&plan, None, None);
    let edited = edit_settle(
        &removed,
        Some(&first.marks),
        Some(&[plan.clone(), removed.clone()]),
    );
    assert!(edited.refused.is_empty());
    assert_eq!(edited.draft.slots.len(), plan.slots.len() - 1);
    let back = history.undo().unwrap();
    assert_eq!(*back, plan);
    let again = edit_settle(
        &back,
        Some(&edited.marks),
        Some(&[removed.clone(), (*back).clone()]),
    );
    assert!(again.refused.is_empty());
    assert_eq!(again.draft, first.draft);
    assert_eq!(again.world, first.world);
}

#[test]
fn a_street_drawn_over_a_footpath_and_a_river_painted_in_a_dip_is_bridged_and_kept_once_settled() {
    let (c, t) = ct();
    let o = PartialWorldOptions {
        size: Some(LandSize::Medium),
        ..opts(Some(TownSize::Village), Some(Villages::Few))
    };
    let plan = town_job(&land_job("country", 19.0, &o), 19.0, &o, true)
        .plan
        .unwrap();
    let (w, d) = (plan.width, plan.depth);
    let laid_land = plan.open.as_ref().unwrap().land.clone().unwrap();
    let paint = |p: Pt, dir: Pt, q: Pt| -> NeighbourhoodDraft {
        let across = [dir[1].abs(), dir[0].abs()];
        let alongf = |x: f64, z: f64| (x - p[0]) * dir[0] + (z - p[1]) * dir[1];
        let side = |x: f64, z: f64| (x - p[0]) * across[0] + (z - p[1]) * across[1];
        let mut land = laid_land.clone();
        let ground = |u: f64, v: f64| {
            height_at(
                &laid_land,
                p[0] + dir[0] * u + across[0] * v,
                p[1] + dir[1] * u + across[1] * v,
            ) * 100.0
        };
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
                let (u, v) = (alongf(x, z), side(x, z));
                if !(30.0..=80.0).contains(&u) || v.abs() > 80.0 {
                    continue;
                }
                let level = client_base::js::round(ground(30.0, v).min(ground(80.0, v)) - 1100.0);
                let off = if u < 40.0 {
                    40.0 - u
                } else if u > 70.0 {
                    u - 70.0
                } else {
                    0.0
                };
                let k = j * cols + i;
                if off == 0.0 {
                    land.h[k] = (level - 200.0) as i16;
                    land.wl[k] = level as i16;
                } else {
                    land.h[k] = client_base::js::round(
                        level
                            + 25.0
                            + ((off - 2.0) / 3.0).clamp(0.0, 1.0)
                                * (land.h[k] as f64 - level - 25.0),
                    ) as i16;
                }
            }
        }
        let mut walk = unrle(&plan.open.as_ref().unwrap().water, (w * d) as usize);
        let wet = wet_tiles(&land, w as usize, d as usize);
        for k in 0..walk.len() {
            if wet[k] != 0 {
                walk[k] = 1;
            }
        }
        let at = |u: f64, v: f64| -> Pt {
            [
                p[0] + dir[0] * u + across[0] * v,
                p[1] + dir[1] * u + across[1] * v,
            ]
        };
        let river = vec![
            at(40.0, -80.0),
            at(40.0, 80.0),
            at(70.0, 80.0),
            at(70.0, -80.0),
        ];
        let vq = side(q[0], q[1]);
        let bank = at(32.0, vq);
        let down = (bank[0] - q[0]).hypot(bank[1] - q[1]).ceil().max(1.0) as usize;
        let mut points: Vec<Pt> = (0..down)
            .map(|k| {
                [
                    q[0] + ((bank[0] - q[0]) * k as f64) / down as f64,
                    q[1] + ((bank[1] - q[1]) * k as f64) / down as f64,
                ]
            })
            .collect();
        let m = client_base::js::round(vq.abs()) as usize + 41;
        points.extend((0..m).map(|k| at(32.0, vq - k as f64 * vq.signum())));
        let trail = RoadPlan {
            points,
            width: 2.0,
            ends: [RoadEnd::Join, RoadEnd::Dead],
            kind: Some(RoadKind::Trail),
            area: Some(0.0),
            name: Some("Ashmouth Fishing Jetty Trail".into()),
            ..super::super::streets::blank_road()
        };
        let mut out = plan.clone();
        out.roads.push(trail);
        let op = out.open.as_mut().unwrap();
        op.land = Some(land);
        op.water = rle(&walk);
        op.zones.push(WorldZone {
            kind: ZoneKind::Water,
            poly: river,
        });
        out
    };
    for r in &plan.roads {
        if !matches!(r.kind, Some(RoadKind::Street) | Some(RoadKind::Lane)) || r.area != Some(0.0) {
            continue;
        }
        let ls = lengths(&r.points);
        let mut s = 10.0;
        while s < ls[ls.len() - 1] - 10.0 {
            let p = point_at(&r.points, s, &ls).p;
            for dir in [[0.0, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0]] {
                let end = [p[0] + dir[0] * 130.0, p[1] + dir[1] * 130.0];
                if end[0] < 10.0 || end[1] < 10.0 || end[0] > w - 10.0 || end[1] > d - 10.0 {
                    continue;
                }
                let clear = !plan.roads.iter().any(|q| {
                    q.points.iter().any(|&[x, z]| {
                        let u = (x - p[0]) * dir[0] + (z - p[1]) * dir[1];
                        let v = (x - p[0]) * dir[1] - (z - p[1]) * dir[0];
                        u > 20.0 && u < 150.0 && v.abs() < 100.0
                    })
                });
                if !clear {
                    continue;
                }
                let q = point_at(&r.points, if s > 30.0 { s - 25.0 } else { s + 25.0 }, &ls).p;
                let painted = paint(p, dir, q);
                let points = vec![[p[0] + dir[0] * 6.0, p[1] + dir[1] * 6.0], end];
                let Ok(e) = draw_street(&painted, t, c, &street(points, true, 4.0)) else {
                    continue;
                };
                if !e
                    .draft
                    .roads
                    .iter()
                    .any(|q| q.bridge.is_some() && !plan.roads.contains(q))
                    || !e
                        .made
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|&i| e.draft.roads[i].ends.contains(&RoadEnd::Dead))
                {
                    continue;
                }
                let trails: Vec<&RoadPlan> = e
                    .draft
                    .roads
                    .iter()
                    .filter(|q| {
                        q.name
                            .as_ref()
                            .is_some_and(|n| n.starts_with("Ashmouth Fishing Jetty Trail"))
                    })
                    .collect();
                assert!(
                    trails.len() == 2
                        || (trails.len() == 1
                            && trails[0] == &painted.roads[painted.roads.len() - 1])
                );
                let settled =
                    edit_settle(&e.draft, None, Some(&[painted.clone(), e.draft.clone()]));
                assert!(settled.refused.is_empty());
                kept_all(&settled.draft, &e.draft);
                return;
            }
            s += 9.0;
        }
    }
    panic!("no street of the town could be drawn over the river");
}

#[test]
fn a_street_drawn_up_a_20_percent_slope_is_refused_with_its_reason_nothing_is_ever_given_up() {
    // (The TS's forecast of it, `liveStreet`, is the editor's: G-13.)
    let (c, t) = ct();
    let plan = village7().plan.clone().unwrap();
    let (w, d) = (plan.width, plan.depth);
    let areas = plan.open.as_ref().unwrap().areas.clone();
    let off = |[x, z]: Pt| {
        areas
            .iter()
            .map(|a| {
                (a.x - x)
                    .max(0.0)
                    .max(x - a.x - a.w)
                    .hypot((a.z - z).max(0.0).max(z - a.z - a.d))
            })
            .fold(f64::INFINITY, f64::min)
    };
    let mut found: Option<(NeighbourhoodDraft, Pt, Pt, RoadPlan)> = None;
    'all: for r in &plan.roads {
        if r.kind != Some(RoadKind::Country) || r.bridge.is_some() {
            continue;
        }
        let ls = lengths(&r.points);
        let mut s = 30.0;
        while s < ls[ls.len() - 1] - 30.0 {
            let pa = point_at(&r.points, s, &ls);
            s += 15.0;
            if off(pa.p) < 120.0 {
                continue;
            }
            for side in [1.0, -1.0] {
                let dir = [-pa.t[1] * side, pa.t[0] * side];
                let tx = if dir[0] > 0.0 {
                    (w - pa.p[0]) / dir[0]
                } else if dir[0] < 0.0 {
                    -pa.p[0] / dir[0]
                } else {
                    f64::INFINITY
                };
                let tz = if dir[1] > 0.0 {
                    (d - pa.p[1]) / dir[1]
                } else if dir[1] < 0.0 {
                    -pa.p[1] / dir[1]
                } else {
                    f64::INFINITY
                };
                let to_edge = tx.min(tz);
                if !(140.0..=320.0).contains(&to_edge) {
                    continue;
                }
                let points = vec![
                    pa.p,
                    [
                        pa.p[0] + dir[0] * (to_edge + 10.0),
                        pa.p[1] + dir[1] * (to_edge + 10.0),
                    ],
                ];
                let Ok(e) = draw_street(&plan, t, c, &street(points, false, 5.0)) else {
                    continue;
                };
                let road = e.draft.roads[e.draft.roads.len() - 1].clone();
                if road.kind != Some(RoadKind::Country)
                    || road.ends[1] != RoadEnd::Out
                    || nearest(&road.points, pa.p[0], pa.p[1], None).dist > 6.0
                {
                    continue;
                }
                found = Some((e.draft, pa.p, dir, road));
                break 'all;
            }
        }
    }
    let (drawn, from, dir, road) = found.expect("no country road to draw a street from");
    let land = plan.open.as_ref().unwrap().land.clone().unwrap();
    let mut h = land.h.clone();
    for k in 0..h.len() {
        if land.wl[k] != crate::land::NONE && land.wl[k] > land.h[k] {
            continue;
        }
        let (x, z) = (
            (k % land.cols as usize) as f64 * LAND_CELL - from[0],
            (k / land.cols as usize) as f64 * LAND_CELL - from[1],
        );
        let al = x * dir[0] + z * dir[1];
        let across = (-x * dir[1] + z * dir[0]).abs();
        let fade = if across < 60.0 {
            1.0
        } else if across > 120.0 {
            0.0
        } else {
            1.0 - (across - 60.0) / 60.0
        };
        if al > 0.0 {
            h[k] = (h[k] as f64 + client_base::js::round(al * 0.2 * fade * 100.0)) as i16;
        }
    }
    let steep = |x: &NeighbourhoodDraft| {
        let mut y = x.clone();
        let mut l = land.clone();
        l.h = h.clone();
        y.open.as_mut().unwrap().land = Some(l);
        y
    };
    let (before, after) = (steep(&plan), steep(&drawn));
    let e = edit_settle(&after, None, Some(&[before.clone(), after.clone()]));
    assert_eq!(e.refused.len(), 1);
    assert_eq!(e.refused[0].op, 0);
    assert!(e.refused[0].why.contains(road.name.as_ref().unwrap()));
    assert!(
        e.refused[0].why.contains("would climb")
            || e.refused[0].why.contains("dug out or built up")
    );
    assert_eq!(e.refused[0].at, road.points);
    assert_eq!(e.refused[0].width, Some(road.width));
    assert_eq!(e.step, 0);
    assert_eq!(e.draft, edit_settle(&before, None, None).draft);
    let kept = edit_settle(&after, None, None);
    assert!(kept.refused.is_empty());
    kept_all(&kept.draft, &after);
    assert!(!kept.marks.is_empty());
    let given = crate::land_follow::settle_land(
        &after,
        |x| crate::town_preview::preview_parts(c, t, x),
        None,
        &c.career_categories,
        false,
    )
    .draft
    .diagnostics
    .and_then(|g| g.slopes);
    assert!(given.is_some_and(|g| g.lots + g.roads + g.courts > 0.0));
}
