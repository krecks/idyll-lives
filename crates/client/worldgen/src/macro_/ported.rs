//! The TS tests this package ports (render-plan/tests.md): `connectedStreets.slow`, `continuedPorts.slow`,
//! `treeCrowns.slow`, `landFirst.slow`, `sampleWorlds.slow` (what of it is the generator's), same cases and values.

use client_base::protocol_town::{LandSize, RoadEnd, RoadKind, RoadPlan, TownSize, Villages};

use super::preview::preview_parts;
use super::tests::{classic_world, crossed};
use super::*;
use crate::housegen::{Edge, crown_clear};
use crate::land::{LAND_CELL, decode_land, land_hash};
use crate::land_brush::{Brush, LandTool};
use crate::land_edit::{LandEditor, LandEditorOptions, Protection, wet_tile};
use crate::land_follow::{FollowParts, built_of, settle_land};
use crate::land_masks::unrle;
use crate::oneway::strongly_connected;
use crate::roads::{COURT, Fit, connect, lengths, nearest};
use crate::town::fixtures::{content, palettes, templates};
use crate::town::{COURTS, layout_town};
use crate::world::WORLD_KINDS;

// ---- connectedStreets.slow ----

fn line(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
    let n = pmath::hypot(x1 - x0, z1 - z0).ceil() as usize;
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}

fn road(points: Vec<Pt>, width: f64, ends: [RoadEnd; 2]) -> RoadPlan {
    RoadPlan {
        points,
        width,
        ends,
        name: None,
        lots: None,
        island: None,
        kind: None,
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

/// Per road, its network (as the sim joins them), and per road where along it the others' ends meet it.
fn networks(roads: &[RoadPlan]) -> (Vec<usize>, Vec<Vec<f64>>) {
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(parent: &mut Vec<usize>, i: usize) -> usize {
        if parent[i] == i {
            return i;
        }
        let r = find(parent, parent[i]);
        parent[i] = r;
        r
    }
    let mut joins: Vec<Vec<f64>> = vec![Vec::new(); roads.len()];
    for (i, r) in roads.iter().enumerate() {
        for end in [r.points[0], r.points[r.points.len() - 1]] {
            for (j, o) in roads.iter().enumerate() {
                if j == i {
                    continue;
                }
                let near = nearest(&o.points, end[0], end[1], None);
                if near.dist > o.width.max(r.width) / 2.0 + 1.0 {
                    continue;
                }
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
                joins[j].push(near.s);
            }
        }
    }
    let net = (0..roads.len()).map(|i| find(&mut parent, i)).collect();
    (net, joins)
}

fn count_of(net: &[usize]) -> usize {
    let mut seen = net.to_vec();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

fn main_road() -> RoadPlan {
    road(
        line(0.0, 150.0, 300.0, 150.0),
        7.0,
        [RoadEnd::Out, RoadEnd::Out],
    )
}

fn fit(w: f64, d: f64, margin: Option<f64>) -> Fit {
    Fit {
        box_: crate::roads::Box { w, d },
        margin,
        greens: None,
    }
}

#[test]
fn a_lanes_dead_end_goes_on_to_the_road_ahead_of_it() {
    let across = road(
        line(60.0, 40.0, 260.0, 40.0),
        6.0,
        [RoadEnd::Join, RoadEnd::Join],
    );
    let lane = road(
        line(150.0, 150.0, 150.0, 100.0),
        6.0,
        [RoadEnd::Join, RoadEnd::Dead],
    );
    let roads = connect(
        &[main_road(), across.clone(), lane],
        &fit(300.0, 300.0, None),
        2,
    );
    assert_eq!(roads.len(), 3);
    let joined = &roads[2];
    assert_eq!(joined.ends, [RoadEnd::Join, RoadEnd::Join]);
    let end = joined.points[joined.points.len() - 1];
    assert!(nearest(&across.points, end[0], end[1], None).dist < 0.5);
    assert_eq!(count_of(&networks(&roads).0), 1);
}

#[test]
fn two_dead_ends_facing_each_other_become_one_lane() {
    let a = road(
        line(100.0, 150.0, 100.0, 90.0),
        6.0,
        [RoadEnd::Join, RoadEnd::Dead],
    );
    let b = road(
        line(180.0, 150.0, 180.0, 90.0),
        6.0,
        [RoadEnd::Join, RoadEnd::Dead],
    );
    let roads = connect(&[main_road(), a, b], &fit(300.0, 300.0, None), 2);
    assert_eq!(roads.len(), 2);
    assert_eq!(roads[1].ends, [RoadEnd::Join, RoadEnd::Join]);
    assert!(roads[1].points.iter().all(|p| p[1] <= 150.01));
}

#[test]
fn a_lane_with_nowhere_to_go_is_a_court_cut_to_the_courts_length() {
    let mut list = vec![main_road()];
    for x in [40.0, 140.0, 240.0] {
        list.push(road(
            line(x, 150.0, x, 230.0),
            6.0,
            [RoadEnd::Join, RoadEnd::Dead],
        ));
    }
    let roads = connect(&list, &fit(300.0, 250.0, Some(14.0)), 2);
    let courts: Vec<&RoadPlan> = roads
        .iter()
        .filter(|r| r.ends.contains(&RoadEnd::Dead))
        .collect();
    assert!(courts.len() <= 2);
    for r in courts {
        assert!(*lengths(&r.points).last().unwrap() <= COURT + 0.5);
    }
}

/// A world of `kind` (its place's own options but `town`) as a new game makes it, its land settled under it, checked.
fn checked(
    kind: &str,
    seed: f64,
    town: Option<TownSize>,
) -> (NeighbourhoodDraft, String, Vec<Vec<f64>>) {
    let options = PartialWorldOptions {
        town,
        ..Default::default()
    };
    let laid = generate_world(
        content(),
        templates(),
        kind,
        seed,
        None,
        &mut |_| {},
        &options,
        None,
    )
    .unwrap();
    let draft = settle_land(
        &laid,
        |d| preview_parts(content(), templates(), d),
        None,
        &content().career_categories,
        false,
    )
    .draft;
    let tag = format!("{kind} {} {seed}", if town.is_some() { "city" } else { "" });
    let (net, joins) = networks(&draft.roads);
    assert_eq!(count_of(&net), 1, "{tag}: networks");
    assert!(
        strongly_connected(&draft.roads, true),
        "{tag}: one-way roads cut a place off"
    );
    let roads = draft
        .diagnostics
        .as_ref()
        .and_then(|d| d.roads.clone())
        .unwrap_or_default();
    assert!(
        roads.is_empty(),
        "{tag}: country roads with no way: {roads:?}"
    );
    (draft, tag, joins)
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn generated_big_worlds_are_one_network() {
    for kind in WORLD_KINDS {
        for seed in [7.0, 3141.0, 271828.0] {
            let (town, tag, joins) = checked(kind.as_str(), seed, None);
            let mut courts: Vec<(f64, usize)> = Vec::new();
            for (i, r) in town.roads.iter().enumerate() {
                if r.kind == Some(RoadKind::Trail) {
                    continue;
                }
                let ll = *lengths(&r.points).last().unwrap();
                for e in 0..2 {
                    if r.ends[e] != RoadEnd::Dead {
                        continue;
                    }
                    let area = r.area.unwrap_or(0.0);
                    match courts.iter_mut().find(|c| c.0 == area) {
                        Some(c) => c.1 += 1,
                        None => courts.push((area, 1)),
                    }
                    let most = joins[i]
                        .iter()
                        .fold(0.0_f64, |m, &s| m.max(if e == 1 { s } else { ll - s }));
                    let stub = ll - most;
                    assert!(stub <= COURT + 0.5, "{tag}: {:?}'s court", r.name);
                }
            }
            for (area, n) in courts {
                assert!(
                    n <= if area == 0.0 { BIG_COURTS } else { COURTS },
                    "{tag}: courts in area {area}"
                );
            }
        }
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn cities_their_avenue_and_their_one_way_pairs_joined_up() {
    for kind in WORLD_KINDS {
        checked(kind.as_str(), 7.0, Some(TownSize::City));
    }
}

// ---- continuedPorts.slow ----

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn big_dense_45_the_two_streets_meet_and_no_country_road_leaves_where_they_do() {
    let town = classic_world("dense", 45.0);
    assert_eq!(town.name, "King's Row");
    let streets: Vec<&RoadPlan> = town
        .roads
        .iter()
        .filter(|r| {
            r.kind != Some(RoadKind::Country) && r.kind != Some(RoadKind::Trail) && r.area.is_some()
        })
        .collect();
    let mut met: Vec<Pt> = Vec::new();
    for (i, a) in streets.iter().enumerate() {
        for (j, b) in streets.iter().enumerate() {
            if i == j || a.area == b.area {
                continue;
            }
            for p in [a.points[0], a.points[a.points.len() - 1]] {
                if nearest(&b.points, p[0], p[1], None).dist <= a.width.max(b.width) / 2.0 + 1.0 {
                    met.push(p);
                }
            }
        }
    }
    assert!(
        met.iter()
            .any(|&[x, z]| pmath::hypot(x - 281.0, z - 419.0) < 2.0)
    );
    let at: Vec<Option<String>> = town
        .roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Country))
        .flat_map(|r| {
            [r.points[0], r.points[r.points.len() - 1]]
                .into_iter()
                .filter(|&[x, z]| {
                    met.iter()
                        .any(|&[mx, mz]| pmath::hypot(x - mx, z - mz) < 5.0)
                })
                .map(|_| r.name.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(at, Vec::<Option<String>>::new());
}

// ---- treeCrowns.slow ----

#[test]
fn the_trees_have_crowns() {
    for id in ["tree", "pine", "garden.maple", "garden.spruce"] {
        assert!(
            content().object(id).and_then(|o| o.crown).unwrap_or(0.0) > 1.0,
            "{id}"
        );
    }
}

#[test]
fn crown_clear_measures_to_the_nearest_wall_edge() {
    let g = [Edge::v(10.0, 5.0)];
    assert!(!crown_clear(g, 7.5, 5.5, 3.0));
    assert!(crown_clear(g, 7.0, 5.5, 3.0));
    assert!(crown_clear(g, 10.5, 1.5, 3.0));
    assert!(!crown_clear(g, 10.5, 3.5, 3.0));
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn no_town_trees_crown_grows_into_a_house() {
    let c = content();
    let mut trees = 0;
    for kind in WORLD_KINDS {
        for seed in [11.0, 4242.0, 90210.0] {
            let town = generate_world(
                c,
                templates(),
                kind.as_str(),
                seed,
                None,
                &mut |_| {},
                &PartialWorldOptions::default(),
                None,
            )
            .unwrap();
            let layout = layout_town(c, templates(), &town, None, None, None);
            let mut edges: Vec<Edge> = Vec::new();
            for &[x0, z0, x1, z1] in &layout.walls {
                if z0.max(z1) > town.depth {
                    continue;
                }
                if z0 == z1 {
                    let mut x = x0.min(x1);
                    while x < x0.max(x1) {
                        edges.push(Edge::h(x, z0));
                        x += 1.0;
                    }
                } else {
                    let mut z = z0.min(z1);
                    while z < z0.max(z1) {
                        edges.push(Edge::v(x0, z));
                        z += 1.0;
                    }
                }
            }
            edges.sort_by_key(|e| (e.h, e.x, e.z));
            edges.dedup();
            for o in &layout.objects {
                let def = c.object(&o.def);
                let crown = def.and_then(|d| d.crown).unwrap_or(0.0);
                if crown <= 0.0 || o.z >= town.depth {
                    continue;
                }
                trees += 1;
                let [fw, fd] = def
                    .and_then(|d| d.footprint)
                    .map_or([1.0, 1.0], |(w, d)| [w, d]);
                let (w, d) = if (o.rot as i64) % 2 == 1 {
                    (fd, fw)
                } else {
                    (fw, fd)
                };
                assert!(
                    crown_clear(edges.iter().copied(), o.x + w / 2.0, o.z + d / 2.0, crown),
                    "{} {seed}: {} at {}, {}",
                    kind.as_str(),
                    o.def,
                    o.x,
                    o.z
                );
            }
        }
    }
    // Gardens still have trees.
    assert!(trees > 100);
}

// ---- landFirst.slow ----

/// `runTownJob`'s `land` job's draft.
fn land_of(world: &str, seed: f64, options: PartialWorldOptions) -> NeighbourhoodDraft {
    land_draft(content(), world, &options, seed)
}

/// A town just laid with its land settled under it, and its preview (townJobs.ts `laidOut`).
fn laid_out(laid: NeighbourhoodDraft) -> (NeighbourhoodDraft, FollowParts) {
    let s = settle_land(
        &laid,
        |d| preview_parts(content(), templates(), d),
        None,
        &content().career_categories,
        false,
    );
    (s.draft, s.world)
}

/// `runTownJob`'s `town` job: `land`'s town from `seed` (else its own), its water kept as planned or not, its site.
fn town_on(
    land: &NeighbourhoodDraft,
    seed: Option<f64>,
    kept: bool,
    site: Option<Pt>,
) -> Result<(NeighbourhoodDraft, FollowParts), String> {
    let lay = LayOptions {
        town_seed: Some(seed.unwrap_or(land.seed.unwrap())),
        water_kept: kept,
        site,
        ..Default::default()
    };
    let laid = lay_on(
        content(),
        templates(),
        land,
        &PartialWorldOptions::default(),
        &lay,
        Some(&land.name),
        &mut |_| {},
    )?;
    Ok(laid_out(laid))
}

/// What is wrong with a town as the sim would take it: more than one road network, a lot in the water.
fn faults(d: &NeighbourhoodDraft) -> Vec<String> {
    let mut out = Vec::new();
    let roads: Vec<RoadPlan> = d
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    if count_of(&networks(&roads).0) != 1 {
        out.push("more than one road network".to_string());
    }
    let w = d.width;
    let water = unrle(&d.open.as_ref().unwrap().water, (w * d.depth) as usize);
    for s in &d.slots {
        let r = plot_rect(templates(), s);
        let mut z = r.z;
        while z < r.z + r.d {
            let mut x = r.x;
            while x < r.x + r.w {
                // (A typed array read at a fraction is undefined: not wet.)
                if x.fract() == 0.0
                    && z.fract() == 0.0
                    && water.get((z * w + x) as usize) == Some(&1)
                {
                    out.push(format!("{} in the water", s.name));
                    return out;
                }
                x += 2.0;
            }
            z += 2.0;
        }
    }
    out
}

fn opts(
    town: Option<TownSize>,
    villages: Option<Villages>,
    size: Option<LandSize>,
) -> PartialWorldOptions {
    PartialWorldOptions {
        town,
        villages,
        size,
        ..Default::default()
    }
}

fn decks(d: &NeighbourhoodDraft) -> Vec<&RoadPlan> {
    d.roads
        .iter()
        .filter(|r| r.bridge.is_some_and(|b| b[1] > b[0]))
        .collect()
}

fn road_faults(d: &NeighbourhoodDraft) -> Vec<String> {
    d.diagnostics
        .as_ref()
        .and_then(|x| x.roads.clone())
        .unwrap_or_default()
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_town_on_the_bare_land_of_every_place() {
    for kind in WORLD_KINDS {
        let land = land_of(kind.as_str(), 31337.0, PartialWorldOptions::default());
        let (draft, _) = town_on(&land, None, true, None).unwrap();
        let tag = format!("{}: {}", kind.as_str(), draft.name);
        assert_eq!(faults(&draft), Vec::<String>::new(), "{tag}");
        let open = draft.open.as_ref().unwrap();
        assert!(open.areas.len() > 1, "{tag}");
        assert!(
            draft
                .slots
                .iter()
                .filter(|s| s.kind == SlotKind::House)
                .count()
                > 20,
            "{tag}"
        );
        assert_eq!(draft.name, land.name);
        assert_eq!(draft.width, land.width);
        assert_eq!(open.plan, land.open.as_ref().unwrap().plan);
        assert!(!open.land.as_ref().unwrap().edited);
        assert_eq!(draft.world.as_ref().unwrap().town_seed, None);
        let [sx, sz] = open.site.unwrap();
        let plan = land.open.as_ref().unwrap().plan.as_ref().unwrap();
        assert!((sx - plan.site[0]).abs() < 40.0, "{tag}");
        assert!((sz - plan.site[1]).abs() < 140.0, "{tag}");
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_new_world_is_its_land_and_its_town_laid_on_it() {
    let options = opts(Some(TownSize::Village), Some(Villages::Few), None);
    let land = land_of("heath", 4242.0, options);
    let lay = LayOptions {
        town_seed: Some(4242.0),
        water_kept: true,
        ..Default::default()
    };
    let laid = laid_out(
        lay_on(
            content(),
            templates(),
            &land,
            &options,
            &lay,
            None,
            &mut |_| {},
        )
        .unwrap(),
    )
    .0;
    let world = laid_out(
        generate_world(
            content(),
            templates(),
            "heath",
            4242.0,
            None,
            &mut |_| {},
            &options,
            None,
        )
        .unwrap(),
    )
    .0;
    assert_eq!(
        super::tests::draft_value(&world),
        super::tests::draft_value(&laid)
    );
    let fresh = generate_world(
        content(),
        templates(),
        "heath",
        4242.0,
        None,
        &mut |_| {},
        &options,
        None,
    )
    .unwrap();
    assert!(fresh.slots.len() >= laid.slots.len());
    // Another town on the same land: another seed, the land's own kept where nothing is built.
    let other = town_on(&land, Some(99.0), true, None).unwrap().0;
    assert_eq!(other.world.as_ref().unwrap().town_seed, Some(99.0));
    assert_ne!(
        serde_json::to_string(&other.slots).unwrap(),
        serde_json::to_string(&laid.slots).unwrap()
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_river_kept_as_planned_is_bridged_one_painted_over_is_bridged_to_the_villages_across_it() {
    let land = land_of(
        "river",
        7.0,
        opts(Some(TownSize::Village), Some(Villages::Few), None),
    );
    let kept = town_on(&land, None, true, None).unwrap().0;
    assert!(!decks(&kept).is_empty());
    assert_eq!(faults(&kept), Vec::<String>::new());
    assert_eq!(road_faults(&kept), Vec::<String>::new());
    let own = format!("{} Bridge", kept.name);
    assert!(
        decks(&kept)
            .iter()
            .any(|r| r.name.as_deref() == Some(own.as_str()))
    );
    let changed = town_on(&land, None, false, None).unwrap().0;
    assert!(!decks(&changed).is_empty());
    for r in decks(&changed) {
        let b = r.bridge.unwrap();
        assert!(b[1] - b[0] <= 45.0, "{:?}", r.name);
    }
    assert_eq!(faults(&changed), Vec::<String>::new());
    assert_eq!(road_faults(&changed), Vec::<String>::new());
}

fn quarter_of(d: &NeighbourhoodDraft, a: &client_base::protocol_town::TownArea) -> u8 {
    u8::from(a.x + a.w / 2.0 >= d.width / 2.0)
        + if a.z + a.d / 2.0 < d.depth / 2.0 {
            0
        } else {
            2
        }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_river_cross_painted_on_a_large_land_a_village_on_every_quarter_bridged_to_the_town() {
    let land = crossed(&land_of(
        "heath",
        5.0,
        opts(
            Some(TownSize::Village),
            Some(Villages::Few),
            Some(LandSize::Large),
        ),
    ));
    let draft = town_on(&land, None, false, None).unwrap().0;
    let areas = &draft.open.as_ref().unwrap().areas;
    let mut quarters: Vec<u8> = areas.iter().map(|a| quarter_of(&draft, a)).collect();
    quarters.sort_unstable();
    quarters.dedup();
    assert_eq!(quarters.len(), 4);
    assert_eq!(draft.diagnostics.as_ref().unwrap().pieces, None);
    let d = decks(&draft);
    assert!(d.len() >= 3);
    for r in d {
        let b = r.bridge.unwrap();
        assert!(b[1] - b[0] <= 45.0, "{:?}", r.name);
    }
    assert_eq!(faults(&draft), Vec::<String>::new());
    assert_eq!(road_faults(&draft), Vec::<String>::new());
    // (`editedProblems` (edit/checked.ts) is G-08's: its bridge, deck and network lines are not checked here.)
    // The same land and seed, the same town.
    let again = town_on(&land, None, false, None).unwrap().0;
    assert_eq!(
        super::tests::draft_value(&again),
        super::tests::draft_value(&draft)
    );
    // A site asked for on another quarter: the town goes there.
    let w = draft.width;
    let moved = town_on(&land, None, false, Some([w * 0.25, w * 0.25]))
        .unwrap()
        .0;
    assert_eq!(
        quarter_of(&moved, &moved.open.as_ref().unwrap().areas[0]),
        0
    );
    assert_eq!(faults(&moved), Vec::<String>::new());
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_river_cross_with_no_villages_the_town_alone_a_city_too_big_for_any_quarter_told_so() {
    let alone = town_on(
        &crossed(&land_of(
            "heath",
            5.0,
            opts(
                Some(TownSize::Village),
                Some(Villages::None),
                Some(LandSize::Large),
            ),
        )),
        None,
        false,
        None,
    )
    .unwrap()
    .0;
    assert_eq!(alone.open.as_ref().unwrap().areas.len(), 1);
    let bridged: Vec<Option<String>> = alone
        .roads
        .iter()
        .filter(|r| !is_separated(r.kind) && r.bridge.is_some_and(|b| b[1] > b[0]))
        .map(|r| r.name.clone())
        .collect();
    assert_eq!(bridged, Vec::<Option<String>>::new());
    assert_eq!(faults(&alone), Vec::<String>::new());
    let city = crossed(&land_of(
        "heath",
        5.0,
        opts(
            Some(TownSize::City),
            Some(Villages::Few),
            Some(LandSize::Medium),
        ),
    ));
    let err = town_on(&city, None, false, None).unwrap_err();
    let (head, tail) = (
        "There is no dry land big enough for the town: it needs ",
        " m in one piece.",
    );
    assert!(err.starts_with(head) && err.ends_with(tail), "{err}");
    let mid = &err[head.len()..err.len() - tail.len()];
    let (a, b) = mid.split_once(" × ").expect("w × d");
    assert!(
        a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()),
        "{err}"
    );
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn the_land_kept_as_step_1_left_it_and_its_level_no_jump_in_height_between_the_steps() {
    use client_base::protocol_town::Hills;
    for (kind, options) in [
        (
            "heath",
            PartialWorldOptions {
                hills: Some(Hills::Hilly),
                ..Default::default()
            },
        ),
        ("seaside", PartialWorldOptions::default()),
        ("mountain", PartialWorldOptions::default()),
    ] {
        let land = land_of(kind, 2024.0, options);
        let (draft, preview) = town_on(&land, None, true, None).unwrap();
        let (bare, built) = (
            land.open.as_ref().unwrap().land.as_ref().unwrap(),
            draft.open.as_ref().unwrap().land.as_ref().unwrap(),
        );
        let (cols, rows) = (bare.cols as usize, bare.rows as usize);
        let dist = Protection::new(cols, rows, Some(&built_of(&preview))).dist;
        let (mut far, mut moved) = (0, 0);
        let mut under: Vec<f64> = Vec::new();
        for k in 0..cols * rows {
            if dist[k] > 200.0 {
                far += 1;
                if bare.h[k] != built.h[k] {
                    moved += 1;
                }
            }
            if dist[k] == 0.0 {
                under.push((built.h[k] as f64 - bare.h[k] as f64) / 100.0);
            }
        }
        assert!(far > 1000, "{kind}");
        assert_eq!(moved, 0, "{kind}: samples moved far from the town");
        under.sort_by(|a, b| a.total_cmp(b));
        assert!(
            under[under.len() / 2].abs() < 1.5,
            "{kind}: the land under the town moved"
        );
    }
}

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn a_land_the_player_shaped_still_takes_a_town() {
    use crate::people::{People, populate};
    use crate::town::{AssembleOptions, assemble_town, vacant_slots};
    let land = land_of(
        "country",
        5150.0,
        opts(
            Some(TownSize::Village),
            Some(Villages::Few),
            Some(LandSize::Medium),
        ),
    );
    let shaped = land.open.as_ref().unwrap().land.clone().unwrap();
    let mut editor = LandEditor::new(shaped, Box::new(|_, _| 1.0), LandEditorOptions::default());
    // A lake where the town would go, and a hill beside it.
    let [sx, sz] = land.open.as_ref().unwrap().plan.as_ref().unwrap().site;
    editor.begin(
        Brush {
            tool: LandTool::Lake,
            radius: 50.0,
            strength: 0.6,
            height: None,
        },
        sx,
        sz,
    );
    editor.end();
    editor.begin(
        Brush {
            tool: LandTool::Raise,
            radius: 60.0,
            strength: 1.0,
            height: None,
        },
        sx + 160.0,
        sz,
    );
    editor.end();
    let shaped = editor.land.clone();
    assert!(shaped.edited);
    assert!(wet_tile(&shaped, sx, sz));
    let mut on = land.clone();
    on.open.as_mut().unwrap().land = Some(shaped.clone());
    let relaid = town_on(&on, None, false, None).unwrap().0;
    assert_eq!(faults(&relaid), Vec::<String>::new());
    assert_eq!(relaid.world.as_ref().unwrap().shaped, Some(true));
    let laid_land = relaid.open.as_ref().unwrap().land.as_ref().unwrap();
    assert!(laid_land.edited);
    assert!(relaid.slots.len() > 40);
    // The lake is still there, and the water the sim walks is the land's.
    let w = relaid.width;
    let water = unrle(
        &relaid.open.as_ref().unwrap().water,
        (w * relaid.depth) as usize,
    );
    assert_eq!(water[(sz.floor() * w + sx.floor()) as usize], 1);
    let mut differ = 0;
    let mut z = 0.0;
    while z < relaid.depth {
        let mut x = 0.0;
        while x < w {
            if wet_tile(laid_land, x, z) != (water[(z * w + x) as usize] != 0) {
                differ += 1;
            }
            x += 4.0;
        }
        z += 4.0;
    }
    assert_eq!(differ, 0);
    // (The player's own land is left as it was.)
    assert_ne!(land_hash(Some(&shaped)), land_hash(Some(laid_land)));
    assert_eq!(shaped.cols * LAND_CELL, w);
    // The game takes the land as the town has it, sample for sample, the town following it.
    let mut r = client_base::noise::mulberry32(7.0);
    let mut rand = || r.next();
    let town = populate(
        content(),
        palettes(),
        templates(),
        &relaid,
        None,
        People::Rand(&mut rand),
    );
    let player =
        crate::household::random_household(content(), palettes(), Some(2), &[], false, &mut rand);
    let slot = vacant_slots(&town)[0].index as usize;
    let file = assemble_town(
        content(),
        templates(),
        &town,
        &player,
        slot,
        &AssembleOptions::default(),
        &mut rand,
    )
    .unwrap();
    let file: serde_json::Value = serde_json::from_str(&file).unwrap();
    let played = decode_land(&serde_json::from_value(file["meta"]["land"].clone()).unwrap());
    assert_eq!(played.seeded, "follow");
    assert_eq!(land_hash(Some(&played)), land_hash(laid_land.into()));
}

// ---- sampleWorlds.slow (the generator's half: the cargo bin and its file are T-03's) ----

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn the_sample_world_comes_out_the_same_every_time() {
    // (Seed base 0: the first world of a place seeded 104729 and its name's length, `tools/worlds/sample.ts`.)
    let seed = 104729.0 + "country".len() as f64;
    let make = || {
        generate_world(
            content(),
            templates(),
            "country",
            seed,
            None,
            &mut |_| {},
            &PartialWorldOptions::default(),
            None,
        )
        .unwrap()
    };
    let (a, b) = (make(), make());
    assert_eq!(super::tests::draft_value(&a), super::tests::draft_value(&b));
}
