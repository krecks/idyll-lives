//! editStreets.test.ts (48 cases): the hand-made town (a high street, a lane, a river, a far lane), the generated
//! hamlet, the road-hierarchy fixture; the same cases and values. Two lines ask the editor's words (`roadWayIssues`,
//! `whatGoesLine`: `ui/townedit`, G-13) and are left to it.

use std::collections::BTreeSet;

use serde_json::json;

use super::super::checked::{checked_town, edited_problems};
use super::super::streets::*;
use super::*;
use crate::bridges::DRAWN_SPAN;
use crate::land::{LAND_CELL, blank_land};
use crate::land_edit::{deck_tiles, wet_tile, wet_tiles};
use crate::land_masks::{rle, unrle};
use crate::oneway::{CutOffAsk, cut_off_any_way, cut_off_roads, strongly_connected};
use crate::open_draft::OpenWorldDraft;
use crate::road_hierarchy_fixture::{
    BRIDGE_STREET, LOOP, MOTORWAY_EAST, MOTORWAY_WEST, OFF_RAMP, ON_RAMP, road_hierarchy,
};
use crate::roads::{Pt, lengths, nearest, point_at};
use crate::town_check::town_problems;
use crate::town_types::{Facing, LotSize, PlotSlot, SlotKind};
use crate::world::{AVENUE_WAYS, avenue_name};
use client_base::protocol_town::{
    ParkingBay, RoadCrossing, RoadEnd, RoadKind, RoadPlan, TownArea, TownAreaKind, WorldZone,
    ZoneKind,
};
use client_base::road_kinds::oneway_of;

const W: f64 = 400.0;
const D: f64 = 400.0;
const MAIN_Z: f64 = 100.0;
const RIVER_END: f64 = 340.0;
const FAR_Z: f64 = 290.0;
const LANE_X: f64 = 170.0;

fn line(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
    let n = (x1 - x0).hypot(z1 - z0).ceil().max(1.0) as usize;
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}
fn rect4(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}
fn road(
    points: Vec<Pt>,
    ends: [RoadEnd; 2],
    kind: RoadKind,
    area: Option<f64>,
    name: &str,
) -> RoadPlan {
    RoadPlan {
        points,
        width: 7.0,
        ends,
        kind: Some(kind),
        area,
        name: Some(name.into()),
        ..blank_road()
    }
}
fn lot(index: usize, x: f64, z: f64, facing: Facing, name: String) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: SlotKind::House,
        area: None,
        template: "house".into(),
        name,
        x,
        z,
        facing,
        lot: Some(LotSize::Medium),
        w: Some(14.0),
        d: Some(18.0),
        garden: None,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    }
}

/// The town (see the TS's `town`).
fn town(river: f64) -> NeighbourhoodDraft {
    use RoadEnd::*;
    let roads = vec![
        road(
            line(0.0, MAIN_Z, W, MAIN_Z),
            [Out, Out],
            RoadKind::Street,
            Some(0.0),
            "High Street",
        ),
        road(
            line(LANE_X, MAIN_Z + 2.15, LANE_X, 130.0),
            [Join, Dead],
            RoadKind::Lane,
            Some(0.0),
            "Mill Lane",
        ),
        road(
            line(40.0, FAR_Z, 380.0, FAR_Z),
            [Dead, Join],
            RoadKind::Country,
            None,
            "Far Lane",
        ),
        road(
            line(380.0, MAIN_Z + 2.15, 380.0, FAR_Z),
            [Join, Join],
            RoadKind::Country,
            None,
            "Round Road",
        ),
    ];
    let mut slots = Vec::new();
    let mut x = 60.0;
    while x <= 320.0 {
        let n = slots.len();
        slots.push(lot(
            n,
            x,
            MAIN_Z + 6.0,
            Facing::North,
            format!("{} High Street", n * 2 + 1),
        ));
        x += 40.0;
    }
    let mut x = 60.0;
    while x <= 320.0 {
        let n = slots.len();
        slots.push(lot(
            n,
            x,
            FAR_Z - 6.0 - 18.0,
            Facing::South,
            format!("{n} Far Lane"),
        ));
        x += 40.0;
    }
    let mut water = vec![0u8; (W * D) as usize];
    for z in 200..(200 + river as usize) {
        for x in 0..RIVER_END as usize {
            water[z * W as usize + x] = 1;
        }
    }
    NeighbourhoodDraft {
        name: "Ashby".into(),
        size: None,
        width: W,
        depth: D,
        slots,
        roads,
        greens: Vec::new(),
        households: Vec::new(),
        shells: None,
        residents_most: None,
        seed: None,
        world: None,
        open: Some(OpenWorldDraft {
            areas: vec![TownArea {
                name: "Ashby".into(),
                kind: TownAreaKind::Hamlet,
                x: 50.0,
                z: 50.0,
                w: 300.0,
                d: 200.0,
            }],
            zones: vec![WorldZone {
                kind: ZoneKind::Water,
                poly: rect4(0.0, 200.0, RIVER_END, 200.0 + river),
            }],
            water: rle(&water),
            pads: Default::default(),
            parking: vec![ParkingBay {
                x: LANE_X + 7.0,
                z: 120.0,
                yaw: 0.0,
                area: 0.0,
                park: None,
            }],
            car_parks: None,
            places: Some(Vec::new()),
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land: None,
            plan: None,
            site: None,
            gentle: None,
            uses: None,
        }),
        diagnostics: None,
    }
}

fn tt() -> &'static Templates {
    static T: OnceLock<Templates> = OnceLock::new();
    T.get_or_init(|| {
        serde_json::from_value(
            json!({ "plot": { "width": 14, "depth": 18 }, "houses": [], "parks": [] }),
        )
        .unwrap()
    })
}

fn cc() -> &'static Content {
    static C: OnceLock<Content> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = content().clone();
        c.names.streets = Some(
            [
                "Orchard Way",
                "Church Road",
                "Kiln Lane",
                "Station Road",
                "Brook Street",
                "Elm Close",
            ]
            .map(String::from)
            .to_vec(),
        );
        c.names.worlds = None;
        c.career_categories = Vec::new();
        c
    })
}

fn stroke(points: Vec<Pt>, kind: RoadKind, clear: bool, seed: f64) -> StreetStroke {
    StreetStroke {
        points,
        kind,
        asked: false,
        oneway: None,
        clear,
        fill: false,
        seed,
    }
}
fn draw(d: &NeighbourhoodDraft, points: Vec<Pt>) -> Edited {
    draw_street(d, tt(), cc(), &stroke(points, RoadKind::Street, true, 7.0))
}
fn draw_kind(d: &NeighbourhoodDraft, points: Vec<Pt>, kind: RoadKind) -> Edited {
    draw_street(d, tt(), cc(), &stroke(points, kind, true, 7.0))
}
fn ok(e: Edited) -> super::super::Made {
    match e {
        Ok(m) => m,
        Err(w) => panic!("refused: {w}"),
    }
}
fn refusal(e: &Edited) -> String {
    e.as_ref().err().cloned().unwrap_or_default()
}
fn last(d: &NeighbourhoodDraft) -> RoadPlan {
    d.roads[d.roads.len() - 1].clone()
}
fn hard_of(d: &NeighbourhoodDraft) -> Vec<String> {
    edited_problems(d, tt(), cc())
        .hard
        .into_iter()
        .filter(|h| !h.starts_with("Far Lane ends"))
        .collect()
}

/// The angle (degrees, 0..90) a road's end meets road `o` at.
fn meeting(r: &RoadPlan, end: usize, o: &RoadPlan) -> f64 {
    let pts: Vec<Pt> = if end == 1 {
        r.points.clone()
    } else {
        r.points.iter().rev().copied().collect()
    };
    let ls = lengths(&pts);
    let a = point_at(&pts, ls[ls.len() - 1] - 3.0, &ls).p;
    let e = pts[pts.len() - 1];
    let v = [e[0] - a[0], e[1] - a[1]];
    let lo = lengths(&o.points);
    let tq = point_at(&o.points, nearest(&o.points, e[0], e[1], None).s, &lo).t;
    let cos = (v[0] * tq[0] + v[1] * tq[1]).abs() / v[0].hypot(v[1]);
    cos.min(1.0).acos().to_degrees()
}

/// Whether `roads` are one network, joined as the sim joins them, with a way out.
fn one_network(roads: &[RoadPlan]) -> bool {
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
        for p in [r.points[0], r.points[r.points.len() - 1]] {
            for (j, o) in roads.iter().enumerate() {
                if j != i
                    && nearest(&o.points, p[0], p[1], None).dist <= o.width.max(r.width) / 2.0 + 1.0
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    let nets: BTreeSet<usize> = (0..roads.len()).map(|i| find(&mut parent, i)).collect();
    nets.len() == 1 && roads.iter().any(|r| r.ends.contains(&RoadEnd::Out))
}

fn hierarchy(roads: Option<Vec<RoadPlan>>) -> NeighbourhoodDraft {
    let h = road_hierarchy();
    let mut d = town(0.0);
    d.name = "Junction".into();
    d.width = h.width;
    d.depth = h.depth;
    d.slots = Vec::new();
    d.roads = roads.unwrap_or(h.roads);
    d.open = None;
    d
}

// ---- drawing a street ----

#[test]
fn its_start_snaps_to_a_road_within_10_m_of_its_edge() {
    let d = ok(draw(
        &town(30.0),
        vec![[100.0, MAIN_Z + 3.5 + 9.0], [100.0, 140.0]],
    ))
    .draft;
    let r = last(&d);
    assert_eq!(r.ends, [RoadEnd::Join, RoadEnd::Dead]);
    assert!(r.points[0][1] >= MAIN_Z + 3.5 - 1.35 - 0.01 && r.points[0][1] < MAIN_Z + 3.5);
    assert!((r.points[0][0] - 100.0).abs() < 1.0);
    assert_eq!(r.kind, Some(RoadKind::Street));
    assert_eq!(r.area, Some(0.0));
    assert_eq!(
        refusal(&draw(
            &town(30.0),
            vec![[100.0, MAIN_Z + 3.5 + 15.0], [100.0, 150.0]]
        )),
        "it joins none of the roads"
    );
}

#[test]
fn a_stroke_that_reaches_a_road_ends_there() {
    let d = ok(draw(
        &town(30.0),
        vec![
            [60.0, MAIN_Z + 6.0],
            [65.0, 135.0],
            [80.0, 145.0],
            [95.0, 135.0],
            [100.0, MAIN_Z - 30.0],
        ],
    ))
    .draft;
    let r = last(&d);
    assert_eq!(r.ends, [RoadEnd::Join, RoadEnd::Join]);
    assert!(r.points[r.points.len() - 1][1] > MAIN_Z);
    assert_eq!(d.roads.len(), 5);
}

#[test]
fn a_dead_end_it_starts_by_is_carried_on() {
    let before = town(30.0);
    let d = ok(draw(
        &before,
        vec![
            [LANE_X, 133.0],
            [LANE_X + 5.0, 150.0],
            [LANE_X + 25.0, 165.0],
            [LANE_X + 45.0, 150.0],
            [LANE_X + 50.0, 125.0],
            [LANE_X + 50.0, MAIN_Z + 6.0],
        ],
    ))
    .draft;
    assert_eq!(d.roads.len(), before.roads.len());
    let lane = &d.roads[1];
    assert_eq!(lane.name.as_deref(), Some("Mill Lane"));
    assert_eq!(lane.ends, [RoadEnd::Join, RoadEnd::Join]);
    assert!(*lengths(&lane.points).last().unwrap() > 80.0);
}

#[test]
fn it_meets_a_road_at_35_degrees_or_more() {
    let sq = ok(draw(
        &town(30.0),
        vec![[130.0, 140.0], [128.0, MAIN_Z + 5.0]],
    ))
    .draft;
    let r = last(&sq);
    assert!(
        meeting(
            &r,
            if r.ends[0] == RoadEnd::Join { 0 } else { 1 },
            &sq.roads[0]
        ) > 89.5
    );
    let slant = ok(draw(
        &town(30.0),
        vec![
            [60.0, MAIN_Z + 6.0],
            [60.0, 135.0],
            [95.0, 140.0],
            [118.0, 113.0],
            [130.0, MAIN_Z + 7.5],
        ],
    ))
    .draft;
    let angle = meeting(&last(&slant), 1, &slant.roads[0]);
    assert!((34.5..75.0).contains(&angle), "{angle}");
    assert!(
        refusal(&draw(
            &town(30.0),
            vec![[10.0, 128.0], [130.0, MAIN_Z + 6.0]]
        ))
        .contains("alongside")
    );
}

#[test]
fn a_junction_keeps_14_m_from_the_next() {
    let slid = last(
        &ok(draw(
            &town(30.0),
            vec![[LANE_X + 10.0, MAIN_Z - 6.0], [LANE_X + 11.0, 62.0]],
        ))
        .draft,
    );
    assert!(slid.points[0][0] >= LANE_X + 14.0 - 0.5 && slid.points[0][0] < LANE_X + 16.0);
    ok(draw(
        &town(30.0),
        vec![[LANE_X + 26.0, MAIN_Z - 6.0], [LANE_X + 26.0, 62.0]],
    ));
    let mut crowded = town(30.0);
    crowded.roads.push(road(
        line(LANE_X + 24.0, MAIN_Z - 2.15, LANE_X + 24.0, 70.0),
        [RoadEnd::Join, RoadEnd::Dead],
        RoadKind::Lane,
        Some(0.0),
        "Bell Lane",
    ));
    assert!(
        refusal(&draw(
            &crowded,
            vec![[LANE_X + 12.0, MAIN_Z - 6.0], [LANE_X + 12.0, 62.0]]
        ))
        .contains("within 14 m of another junction")
    );
}

#[test]
fn join_to_meets_a_road_no_nearer_its_ends_than_6_m() {
    let d = town(30.0);
    let meet = Meeting::new(&d.roads, false, 7.0);
    let (_, at) = meet
        .join_to(&line(LANE_X + 40.0, 128.0, LANE_X + 4.0, 128.0), 1)
        .unwrap();
    assert!((at[1] - 124.0).abs() < 0.05);
    let (_, near) = meet
        .join_to(&line(300.0, 120.0, 376.0, MAIN_Z + 5.0), 3)
        .unwrap();
    assert!((near[0] - 380.0).abs() < 0.05);
    assert!(near[1] >= MAIN_Z + 14.0 - 0.5 && near[1] <= MAIN_Z + 2.15 + 6.0 + 16.0);
    let mut roads = d.roads.clone();
    roads.push(road(
        line(200.0, 300.0, 210.0, 300.0),
        [RoadEnd::Dead, RoadEnd::Dead],
        RoadKind::Street,
        None,
        "Stub",
    ));
    let stub = Meeting::new(&roads, false, 7.0);
    assert_eq!(
        stub.join_to(&line(205.0, 340.0, 205.0, 304.0), 4),
        Err("it meets Stub too near its end".into())
    );
}

#[test]
fn the_magnet() {
    let d = town(30.0);
    let meet = Meeting::new(&d.roads, false, 7.0);
    let any = |_: Pt, _: i64| true;
    let r = meet.magnet([120.0, 80.0], 28.0, W, D, &any).unwrap();
    assert_eq!((r.kind, r.road), (MagnetKind::Road, 0));
    assert!((r.at[0] - 120.0).abs() < 1e-6 && (r.at[1] - (MAIN_Z - 5.5)).abs() < 1e-6);
    assert_eq!(
        meet.magnet([LANE_X + 3.0, 146.0], 28.0, W, D, &any),
        Some(Magnet {
            at: [LANE_X, 130.0],
            road: 1,
            kind: MagnetKind::Dead
        })
    );
    assert_eq!(
        meet.magnet([395.0, 30.0], 28.0, W, D, &any),
        Some(Magnet {
            at: [W, 30.0],
            road: -1,
            kind: MagnetKind::Edge
        })
    );
    assert_eq!(meet.magnet([250.0, 160.0], 28.0, W, D, &any), None);
    assert_eq!(meet.magnet([120.0, 80.0], 10.0, W, D, &any), None);
    assert_eq!(meet.magnet([120.0, 88.0], 28.0, W, D, &any), None);
    assert_eq!(meet.magnet([120.0, 80.0], 28.0, W, D, &|_, r| r != 0), None);
    let mut paths = d.roads.clone();
    paths.push(RoadPlan {
        points: line(250.0, 40.0, 250.0, 70.0),
        width: 2.0,
        ends: [RoadEnd::Dead, RoadEnd::Dead],
        kind: Some(RoadKind::Trail),
        ..blank_road()
    });
    assert_eq!(
        Meeting::new(&paths, true, 2.0)
            .magnet([253.0, 24.0], 28.0, W, D, &any)
            .map(|m| m.kind),
        Some(MagnetKind::Dead)
    );
    assert_ne!(
        Meeting::new(&paths, false, 7.0)
            .magnet([253.0, 24.0], 28.0, W, D, &any)
            .map(|m| m.kind),
        Some(MagnetKind::Dead)
    );
}

#[test]
fn a_street_or_a_lane_asked_for_stays_one_outside_the_town() {
    let d = town(30.0);
    let out = line(390.0, 120.0, 390.0, 280.0);
    assert_eq!(
        made_kind(&d, &out, RoadKind::Street, false),
        (RoadKind::Country, None)
    );
    assert_eq!(
        made_kind(&d, &out, RoadKind::Street, true),
        (RoadKind::Street, None)
    );
    assert_eq!(
        made_kind(&d, &out, RoadKind::Lane, true),
        (RoadKind::Lane, None)
    );
    assert_eq!(
        made_kind(&d, &out, RoadKind::Country, true),
        (RoadKind::Country, None)
    );
    assert_eq!(
        made_kind(&d, &line(100.0, 120.0, 100.0, 150.0), RoadKind::Lane, true),
        (RoadKind::Lane, Some(0.0))
    );
    assert_eq!(
        made_kind(&d, &out, RoadKind::Trail, false),
        (RoadKind::Trail, None)
    );
}

#[test]
fn a_lane_drawn_is_6_m_wide_a_street_7_m() {
    let into = vec![[100.0, MAIN_Z + 3.5 + 9.0], [100.0, 140.0]];
    let l = last(&ok(draw_kind(&town(30.0), into.clone(), RoadKind::Lane)).draft);
    assert_eq!(
        (l.kind, l.area, l.width),
        (Some(RoadKind::Lane), Some(0.0), 6.0)
    );
    let s = last(&ok(draw(&town(30.0), into)).draft);
    assert_eq!(
        (s.kind, s.area, s.width),
        (Some(RoadKind::Street), Some(0.0), 7.0)
    );
    let out = vec![[200.0, FAR_Z + 3.5 + 9.0], [200.0, D]];
    let c = last(&ok(draw_kind(&town(30.0), out.clone(), RoadKind::Lane)).draft);
    assert_eq!((c.kind, c.width), (Some(RoadKind::Country), 7.0));
    let asked = draw_street(
        &town(30.0),
        tt(),
        cc(),
        &StreetStroke {
            asked: true,
            ..stroke(out, RoadKind::Lane, true, 7.0)
        },
    );
    let a = last(&ok(asked).draft);
    assert_eq!((a.kind, a.width), (Some(RoadKind::Lane), 6.0));
}

#[test]
fn with_no_road_a_car_drives_the_first_street_runs_from_edge_to_edge() {
    let mut bare = town(0.0);
    bare.roads = Vec::new();
    bare.slots = Vec::new();
    assert!(streets_bare(&bare));
    let mut trail_only = bare.clone();
    trail_only.roads = vec![RoadPlan {
        points: line(0.0, 0.0, 10.0, 0.0),
        width: 2.0,
        ends: [RoadEnd::Dead, RoadEnd::Dead],
        kind: Some(RoadKind::Trail),
        ..blank_road()
    }];
    assert!(streets_bare(&trail_only));
    assert!(!streets_bare(&town(30.0)));
    assert_eq!(
        refusal(&draw(&bare, vec![[60.0, 150.0], [100.0, 150.0]])),
        "it joins none of the roads"
    );
    assert_eq!(
        ok(draw(&bare, vec![[0.0, 150.0], [200.0, 150.0]]))
            .draft
            .roads[0]
            .ends,
        [RoadEnd::Out, RoadEnd::Dead]
    );
    let first = ok(draw(&bare, vec![[0.0, 150.0], [W, 150.0]])).draft.roads;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].ends, [RoadEnd::Out, RoadEnd::Out]);
}

#[test]
fn a_bend_tighter_than_9_m_is_refused() {
    assert_eq!(
        refusal(&draw(
            &town(30.0),
            vec![
                [60.0, MAIN_Z + 6.0],
                [60.0, 140.0],
                [66.0, 140.0],
                [66.0, 125.0]
            ]
        )),
        "it bends tighter than 9 m"
    );
}

#[test]
fn a_dead_end_may_reach_past_a_court() {
    let s = last(
        &ok(draw(
            &town(30.0),
            vec![[100.0, MAIN_Z + 6.0], [100.0, 170.0]],
        ))
        .draft,
    );
    assert_eq!(
        (s.kind, s.area, s.ends),
        (
            Some(RoadKind::Street),
            Some(0.0),
            [RoadEnd::Join, RoadEnd::Dead]
        )
    );
    let out = ok(draw(
        &town(30.0),
        vec![[200.0, FAR_Z + 6.0], [200.0, 380.0]],
    ))
    .draft;
    let r = last(&out);
    assert_eq!(
        (r.kind, r.area, r.ends),
        (Some(RoadKind::Street), None, [RoadEnd::Join, RoadEnd::Dead])
    );
    assert_eq!(hard_of(&out), Vec::<String>::new());
    assert_eq!(
        last(
            &ok(draw(
                &town(30.0),
                vec![[200.0, FAR_Z + 6.0], [200.0, FAR_Z + 40.0]]
            ))
            .draft
        )
        .kind,
        Some(RoadKind::Country)
    );
}

#[test]
fn what_is_in_its_way_is_cleared_or_the_street_refused() {
    let e = ok(draw(
        &town(30.0),
        vec![[100.0, MAIN_Z + 6.0], [100.0, 140.0]],
    ));
    assert_eq!(e.cleared, vec![1]);
    assert_eq!(e.draft.slots.len(), town(30.0).slots.len() - 1);
    assert!(
        e.draft
            .slots
            .iter()
            .enumerate()
            .all(|(i, s)| s.index == i as f64)
    );
    let no = draw_street(
        &town(30.0),
        tt(),
        cc(),
        &stroke(
            vec![[100.0, MAIN_Z + 6.0], [100.0, 140.0]],
            RoadKind::Street,
            false,
            7.0,
        ),
    );
    assert_eq!(refusal(&no), "1 lot is in its way");
}

#[test]
fn a_30_m_river_is_bridged_by_a_straight_country_road_with_one_deck() {
    let before = town(30.0);
    let d = ok(draw(
        &before,
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ))
    .draft;
    let added = &d.roads[before.roads.len()..];
    assert_eq!(added.len(), 3);
    let bridge = added.iter().find(|r| r.bridge.is_some()).unwrap();
    assert_eq!(bridge.kind, Some(RoadKind::Country));
    let [s0, s1] = bridge.bridge.unwrap();
    assert!(s1 - s0 > 30.0 && s1 - s0 <= 45.0);
    let (a, b) = (bridge.points[0], bridge.points[bridge.points.len() - 1]);
    for p in &bridge.points {
        assert!(
            ((p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])).abs()
                / (b[0] - a[0]).hypot(b[1] - a[1])
                < 0.05
        );
    }
    assert!(a[1].min(b[1]) <= 200.0 - 12.0 + 0.5 && a[1].max(b[1]) >= 230.0 + 12.0 - 0.5);
    let first = &d.roads[before.roads.len()];
    let after = added
        .iter()
        .find(|r| r.bridge.is_none() && *r != first)
        .unwrap();
    assert_eq!(first.ends, [RoadEnd::Join, RoadEnd::Join]);
    assert_eq!(after.ends, [RoadEnd::Join, RoadEnd::Join]);
    let wet = unrle(&d.open.as_ref().unwrap().water, (W * D) as usize);
    let before0 = unrle(&before.open.as_ref().unwrap().water, (W * D) as usize);
    for r in [first, after] {
        for &[x, z] in &r.points {
            assert_eq!(before0[(z.floor() * W + x.floor()) as usize], 0);
        }
    }
    assert_eq!(wet[(215.0 * W + 120.0) as usize], 0);
    assert_eq!(wet[(215.0 * W + 60.0) as usize], 1);
    let names: BTreeSet<_> = d.roads.iter().map(|r| r.name.clone()).collect();
    assert_eq!(names.len(), d.roads.len());
    assert!(bridge.name.as_ref().unwrap().ends_with("Bridge"));
    assert!(one_network(&d.roads));
}

#[test]
fn a_pond_too_small_for_the_water_zones_is_bridged_over_water_the_checks_see() {
    let before = town(30.0);
    let mut land = blank_land(W, D, "follow");
    let cols = land.cols as usize;
    for j in 68..=69 {
        for i in 60..=61 {
            land.wl[j * cols + i] = 50;
        }
    }
    let mut water = unrle(&before.open.as_ref().unwrap().water, (W * D) as usize);
    for z in 0..D as usize {
        for x in 0..W as usize {
            if wet_tile(&land, x as f64, z as f64) {
                water[z * W as usize + x] = 1;
            }
        }
    }
    let mut ponded = before.clone();
    let o = ponded.open.as_mut().unwrap();
    o.land = Some(land);
    o.water = rle(&water);
    let d = ok(draw(
        &ponded,
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ))
    .draft;
    let decks: Vec<&RoadPlan> = d.roads.iter().filter(|r| r.bridge.is_some()).collect();
    assert_eq!(decks.len(), 2);
    let deck_lines = |town: &NeighbourhoodDraft| -> Vec<String> {
        town_problems(&checked_town(town, tt()), None, false, &[], true)
            .hard
            .into_iter()
            .filter(|h| h.contains("deck") || h.contains("water"))
            .collect()
    };
    assert_eq!(deck_lines(&d), Vec::<String>::new());
    let mut no_land = d.clone();
    no_land.open.as_mut().unwrap().land = None;
    let pond = decks
        .iter()
        .find(|r| r.points.iter().all(|q| q[1] < 180.0))
        .unwrap();
    assert_eq!(
        deck_lines(&no_land),
        vec![format!(
            "{}'s deck is over no water",
            pond.name.as_ref().unwrap()
        )]
    );
}

#[test]
fn a_line_that_only_clips_the_water_is_bridged_through_the_waters_middle() {
    let before = town(30.0);
    let mut said: BTreeSet<String> = BTreeSet::new();
    let mut clipped = 0;
    for z in 135..=142 {
        for x in 122..=132 {
            let mut water = unrle(&before.open.as_ref().unwrap().water, (W * D) as usize);
            water[z * W as usize + x] = 1;
            let mut d = before.clone();
            d.open.as_mut().unwrap().water = rle(&water);
            let e = draw(&d, vec![[120.0, MAIN_Z + 6.0], [160.0, FAR_Z - 6.0]]);
            said.insert(e.as_ref().err().cloned().unwrap_or_else(|| "drawn".into()));
            let Ok(e) = e else { continue };
            for r in &e.draft.roads {
                let Some(b) = r.bridge else { continue };
                assert!(b[1] > b[0]);
                let mut over = 0;
                deck_tiles(r, b, W, D, |tile| over += water[tile] as usize);
                assert!(over > 0);
            }
            if e.draft.roads.iter().filter(|r| r.bridge.is_some()).count() == 2 {
                clipped += 1;
            }
        }
    }
    assert_eq!(said, BTreeSet::from(["drawn".to_string()]));
    assert!(clipped > 0);
}

#[test]
fn a_60_m_crossing_is_bridged_an_80_m_one_refused() {
    let d = ok(draw(
        &town(60.0),
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z + 20.0 - 6.0]],
    ))
    .draft;
    let deck = d.roads.iter().find_map(|r| r.bridge).unwrap();
    assert!((deck[1] - deck[0] - 64.0).abs() < 0.5);
    assert!(
        refusal(&draw(
            &town(80.0),
            vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]]
        ))
        .contains("the water is 80 m across")
    );
}

#[test]
fn a_footpath_does_not_cross_the_water() {
    assert_eq!(
        refusal(&draw_kind(
            &town(30.0),
            vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
            RoadKind::Trail
        )),
        "a footpath does not cross the water"
    );
}

#[test]
fn new_names_are_none_the_town_has() {
    let first = ok(draw_street(
        &town(30.0),
        tt(),
        cc(),
        &stroke(
            vec![[100.0, MAIN_Z + 6.0], [100.0, 140.0]],
            RoadKind::Street,
            true,
            3.0,
        ),
    ))
    .draft;
    let second = ok(draw_street(
        &first,
        tt(),
        cc(),
        &stroke(
            vec![[260.0, MAIN_Z + 6.0], [260.0, 140.0]],
            RoadKind::Street,
            true,
            3.0,
        ),
    ))
    .draft;
    let names: Vec<_> = second
        .roads
        .iter()
        .map(|r| r.name.clone().unwrap())
        .collect();
    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
    assert!(!names.contains(&"Ashby".to_string()));
}

#[test]
fn the_same_stroke_gives_the_same_town() {
    let a = draw_street(
        &town(30.0),
        tt(),
        cc(),
        &stroke(
            vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
            RoadKind::Street,
            true,
            11.0,
        ),
    );
    let b = draw_street(
        &town(30.0),
        tt(),
        cc(),
        &stroke(
            vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
            RoadKind::Street,
            true,
            11.0,
        ),
    );
    assert_eq!(a, b);
}

// ---- a street over a footpath and a river ----

fn with_trail(d: &NeighbourhoodDraft, bank_z: f64, from: f64, to: f64) -> NeighbourhoodDraft {
    let mut jetty = lot(
        d.slots.len(),
        to,
        bank_z - 12.0,
        Facing::North,
        "Ashmouth Fishing Jetty".into(),
    );
    jetty.kind = SlotKind::Outdoor;
    jetty.template = "jetty".into();
    jetty.w = Some(12.0);
    jetty.d = Some(10.0);
    let mut points = line(from, MAIN_Z + 3.5, from, bank_z);
    points.extend(line(from, bank_z, to - 2.0, bank_z).into_iter().skip(1));
    let trail = RoadPlan {
        points,
        width: 2.0,
        ends: [RoadEnd::Join, RoadEnd::Dead],
        kind: Some(RoadKind::Trail),
        area: Some(0.0),
        name: Some("Ashmouth Fishing Jetty Trail".into()),
        ..blank_road()
    };
    let mut out = d.clone();
    out.slots.push(jetty);
    out.roads.push(trail);
    out
}

/// Each footpath piece's ends that are not the footpath's own: how far within a street's edge.
fn cut_ends(d: &NeighbourhoodDraft, name: &str, was: &RoadPlan) -> Vec<f64> {
    let streets: Vec<&RoadPlan> = d
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .collect();
    let own = [was.points[0], was.points[was.points.len() - 1]];
    d.roads
        .iter()
        .filter(|r| {
            r.kind == Some(RoadKind::Trail) && r.name.as_ref().is_some_and(|n| n.starts_with(name))
        })
        .flat_map(|r| {
            r.ends
                .iter()
                .enumerate()
                .filter(|(_, e)| **e == RoadEnd::Join)
                .map(move |(k, _)| {
                    if k == 1 {
                        r.points[r.points.len() - 1]
                    } else {
                        r.points[0]
                    }
                })
        })
        .filter(|p| !own.iter().any(|o| (o[0] - p[0]).hypot(o[1] - p[1]) < 0.05))
        .map(|[x, z]| {
            streets
                .iter()
                .map(|o| nearest(&o.points, x, z, None).dist - o.width / 2.0)
                .fold(f64::INFINITY, f64::min)
        })
        .collect()
}

#[test]
fn a_footpath_it_crosses_is_cut_in_ts_just_inside_its_edge() {
    let before = with_trail(&town(30.0), 160.0, 60.0, 200.0);
    let trail = before.roads.len() - 1;
    let e = ok(draw(
        &before,
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ));
    let d = &e.draft;
    assert_eq!(
        d.roads[trail].name.as_deref(),
        Some("Ashmouth Fishing Jetty Trail")
    );
    assert_eq!(d.roads[trail].ends, [RoadEnd::Join, RoadEnd::Dead]);
    assert_eq!(
        d.roads[trail].points.last(),
        before.roads[trail].points.last()
    );
    let mut names: Vec<String> = d
        .roads
        .iter()
        .filter_map(|r| r.name.clone())
        .filter(|n| n.starts_with("Ashmouth Fishing Jetty Trail"))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "Ashmouth Fishing Jetty Trail",
            "Ashmouth Fishing Jetty Trail 2"
        ]
    );
    for x in cut_ends(d, "Ashmouth Fishing Jetty Trail", &before.roads[trail]) {
        assert!(x < -0.25 && x > -1.0, "{x}");
    }
    let made = e.made.as_ref().unwrap();
    assert!(
        made.iter()
            .all(|&i| d.roads[i].kind != Some(RoadKind::Trail))
    );
    assert_eq!(made.len(), 3);
    assert!(one_network(&d.roads));
    assert_eq!(hard_of(d), hard_of(&before));
}

#[test]
fn a_footpath_along_the_bank_under_the_deck_passes_under_it_whole() {
    let before = with_trail(&town(30.0), 199.0, 60.0, 200.0);
    let e = ok(draw(
        &before,
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ));
    let trails: Vec<&RoadPlan> = e
        .draft
        .roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Trail))
        .collect();
    assert_eq!(trails, vec![&before.roads[before.roads.len() - 1]]);
}

#[test]
fn the_users_stroke_over_the_jetty_trail_and_a_painted_river_in_a_dip() {
    let base = town(30.0);
    let mut land = blank_land(W, D, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let z = j as f64 * LAND_CELL;
            let off = if z < 200.0 {
                200.0 - z
            } else if z >= 230.0 {
                z - 229.0
            } else {
                0.0
            };
            let k = j * cols + i;
            if off == 0.0 && (i as f64) * LAND_CELL < RIVER_END {
                land.h[k] = 300;
                land.wl[k] = 500;
            } else {
                land.h[k] =
                    client_base::js::round(525.0 + ((off - 3.0) / 5.0).clamp(0.0, 1.0) * 475.0)
                        as i16;
            }
        }
    }
    let water = wet_tiles(&land, W as usize, D as usize);
    let mut d = base.clone();
    d.roads.truncate(2);
    d.slots.retain(|s| s.z < 150.0);
    let o = d.open.as_mut().unwrap();
    o.areas[0].d = 120.0;
    o.water = rle(&water);
    o.land = Some(land);
    let d = with_trail(&d, 190.0, 60.0, 200.0);
    let e = ok(draw(
        &d,
        vec![
            [130.0, MAIN_Z + 6.0],
            [128.0, 190.0],
            [122.0, 260.0],
            [120.0, 330.0],
        ],
    ));
    let after = &e.draft;
    let [s0, s1] = after.roads.iter().find_map(|r| r.bridge).unwrap();
    assert!(s1 - s0 > 36.0 && s1 - s0 <= DRAWN_SPAN);
    let far = e
        .made
        .as_ref()
        .unwrap()
        .iter()
        .map(|&i| &after.roads[i])
        .find(|r| r.ends.contains(&RoadEnd::Dead))
        .unwrap();
    assert_eq!((far.kind, far.area), (Some(RoadKind::Street), None));
    assert_eq!(
        after
            .roads
            .iter()
            .filter(|r| r
                .name
                .as_ref()
                .is_some_and(|n| n.starts_with("Ashmouth Fishing Jetty Trail")))
            .count(),
        2
    );
    let cuts = cut_ends(
        after,
        "Ashmouth Fishing Jetty Trail",
        &d.roads[d.roads.len() - 1],
    );
    assert_eq!(cuts.len(), 2);
    assert!(cuts.iter().all(|&x| x < 0.0));
    assert!(one_network(&after.roads));
    assert_eq!(hard_of(after), hard_of(&d));
}

#[test]
fn a_freehand_bend_over_the_river_a_60_m_crossing_and_a_diagonal_are_all_bridged() {
    let bent = ok(draw(
        &town(30.0),
        vec![
            [100.0, MAIN_Z + 6.0],
            [100.0, 185.0],
            [125.0, 245.0],
            [125.0, FAR_Z - 6.0],
        ],
    ))
    .draft;
    assert_eq!(bent.roads.iter().filter(|r| r.bridge.is_some()).count(), 1);
    let wide = ok(draw(
        &town(60.0),
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z + 14.0]],
    ))
    .draft;
    assert_eq!(wide.roads.iter().filter(|r| r.bridge.is_some()).count(), 1);
    let diagonal = ok(draw(
        &town(50.0),
        vec![[60.0, MAIN_Z + 6.0], [250.0, FAR_Z - 6.0]],
    ))
    .draft;
    let b = diagonal.roads.iter().find(|r| r.bridge.is_some()).unwrap();
    assert!(b.bridge.unwrap()[1] - b.bridge.unwrap()[0] <= DRAWN_SPAN);
    let (p, q) = (b.points[0], b.points[b.points.len() - 1]);
    let slant = (q[0] - p[0]).abs().atan2((q[1] - p[1]).abs()).to_degrees();
    assert!(slant < 43.0 - 5.0);
    assert!(one_network(&diagonal.roads));
}

// ---- removing a road ----

#[test]
fn the_roads_it_leaves_joined_to_nothing_go_with_it() {
    let before = town(30.0);
    let goes = what_goes(&before, tt(), 3).unwrap();
    assert_eq!(goes.roads, vec![2, 3]);
    assert_eq!(goes.lots, vec![7, 8, 9, 10, 11, 12, 13]);
    let e = ok(remove_road(&before, tt(), 3));
    assert_eq!(e.cleared, goes.lots);
    assert_eq!(
        e.draft
            .roads
            .iter()
            .map(|r| r.name.clone().unwrap())
            .collect::<Vec<_>>(),
        vec!["High Street", "Mill Lane"]
    );
    assert_eq!(e.draft.slots.len(), 7);
    assert!(one_network(&e.draft.roads));
    assert!(
        refusal(&remove_road(&town(30.0), tt(), 0)).contains("no road would lead out of the world")
    );
}

#[test]
fn refused_if_it_would_leave_a_country_road_a_dead_end_longer_than_a_court() {
    let mut linked = town(30.0);
    linked.roads.push(road(
        line(376.5, 150.0, 200.0, 150.0),
        [RoadEnd::Join, RoadEnd::Join],
        RoadKind::Country,
        None,
        "Link Road",
    ));
    linked.roads.push(road(
        line(200.0, MAIN_Z + 3.5, 200.0, 153.5),
        [RoadEnd::Join, RoadEnd::Join],
        RoadKind::Country,
        None,
        "West Road",
    ));
    assert!(refusal(&remove_road(&linked, tt(), 5)).contains("Link Road would end 17"));
    let mut lane = linked.clone();
    lane.roads[4].kind = Some(RoadKind::Lane);
    lane.roads[4].area = Some(0.0);
    assert!(remove_road(&lane, tt(), 5).is_ok());
}

#[test]
fn the_far_stretch_of_a_street_drawn_over_the_river_takes_its_bridge_with_it() {
    let drawn = ok(draw(&town(30.0), vec![[87.0, MAIN_Z + 8.0], [87.0, 260.0]])).draft;
    let bridge = drawn.roads.iter().position(|r| r.bridge.is_some()).unwrap();
    let far = (0..drawn.roads.len())
        .find(|&i| {
            i >= 4
                && drawn.roads[i].bridge.is_none()
                && drawn.roads[i].ends.contains(&RoadEnd::Dead)
        })
        .unwrap();
    assert!(bridge > 3 && far > 3);
    let goes = what_goes(&drawn, tt(), far as i64).unwrap();
    let mut both = vec![bridge, far];
    both.sort();
    assert_eq!(goes.roads, both);
    assert_eq!(goes.bridges, vec![bridge]);
    let after = ok(remove_road(&drawn, tt(), far as i64)).draft;
    assert!(!after.roads.iter().any(|r| r.bridge.is_some()));
    assert_eq!(after.roads.len(), 5);
    assert_eq!(
        unrle(&after.open.as_ref().unwrap().water, (W * D) as usize)[(215.0 * W + 87.0) as usize],
        1
    );
    assert_eq!(after.roads[4].ends, [RoadEnd::Join, RoadEnd::Dead]);
    assert!(one_network(&after.roads));
    let south = town(30.0);
    let lead = south.roads.len();
    let (b, tail) = (lead + 1, lead + 2);
    let mut across = south.clone();
    across.roads.push(road(
        line(200.0, FAR_Z + 3.5, 200.0, 345.0),
        [RoadEnd::Join, RoadEnd::Join],
        RoadKind::Country,
        None,
        "Ford Lane",
    ));
    across.roads.push(RoadPlan {
        bridge: Some([5.0, 30.0]),
        ..road(
            line(200.0, 345.0, 200.0, 380.0),
            [RoadEnd::Join, RoadEnd::Join],
            RoadKind::Country,
            None,
            "Ford Bridge",
        )
    });
    across.roads.push(road(
        line(200.0, 380.0, 200.0, 390.5),
        [RoadEnd::Join, RoadEnd::Join],
        RoadKind::Country,
        None,
        "Ford Row",
    ));
    across.roads.push(road(
        line(100.0, 394.0, 300.0, 394.0),
        [RoadEnd::Dead, RoadEnd::Dead],
        RoadKind::Country,
        None,
        "Low Road",
    ));
    let taken = what_goes(&across, tt(), tail as i64).unwrap();
    assert_eq!(taken.bridges, vec![b]);
    assert_eq!(taken.streets, vec![lead]);
    let left = ok(remove_road(&across, tt(), tail as i64))
        .draft
        .roads
        .into_iter()
        .find(|r| r.name.as_deref() == Some("Ford Lane"))
        .unwrap();
    assert_eq!(
        (left.kind, left.ends, left.area),
        (Some(RoadKind::Street), [RoadEnd::Join, RoadEnd::Dead], None)
    );
}

#[test]
fn refused_if_it_would_take_the_towns_last_homes() {
    let all = town(30.0);
    let mut far_only = all.clone();
    far_only.slots = all.slots[7..]
        .iter()
        .enumerate()
        .map(|(i, s)| PlotSlot {
            index: i as f64,
            ..s.clone()
        })
        .collect();
    assert!(
        what_goes(&far_only, tt(), 3)
            .unwrap_err()
            .contains("The town keeps its last home")
    );
    assert!(refusal(&remove_road(&far_only, tt(), 3)).contains("The town keeps its last home"));
    assert!(remove_road(&all, tt(), 3).is_ok());
}

#[test]
fn its_parking_goes_a_road_joined_to_it_ends_there_the_water_under_a_bridge_is_water_again() {
    let goes = what_goes(&town(30.0), tt(), 1).unwrap();
    assert_eq!(
        goes,
        Goes {
            roads: vec![1],
            bridges: vec![],
            streets: vec![],
            lots: vec![],
            parking: vec![0]
        }
    );
    let d = ok(remove_road(&town(30.0), tt(), 1)).draft;
    assert_eq!(d.roads.len(), 3);
    assert!(d.open.as_ref().unwrap().parking.is_empty());
    let bridged = ok(draw(
        &town(30.0),
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ))
    .draft;
    let bridge = bridged
        .roads
        .iter()
        .position(|r| r.bridge.is_some())
        .unwrap();
    let after = ok(remove_road(&bridged, tt(), bridge as i64)).draft;
    let dead = |d: &NeighbourhoodDraft| {
        d.roads
            .iter()
            .filter(|r| r.ends.contains(&RoadEnd::Dead))
            .count()
    };
    assert_eq!(dead(&after), dead(&bridged) + 2);
    assert_eq!(
        unrle(&after.open.as_ref().unwrap().water, (W * D) as usize)[(215.0 * W + 120.0) as usize],
        1
    );
    assert!(one_network(&after.roads));
}

// ---- renaming ----

#[test]
fn renaming() {
    let d = ok(rename(&town(30.0), Named::Road(0), "  Market   Street ")).draft;
    assert_eq!(d.roads[0].name.as_deref(), Some("Market Street"));
    assert_eq!(d.slots[0].name, "1 Market Street");
    assert_eq!(d.slots[7].name, "7 Far Lane");
    assert_eq!(
        refusal(&rename(&town(30.0), Named::Road(0), "Far Lane")),
        "Far Lane is taken"
    );
    assert_eq!(
        refusal(&rename(&town(30.0), Named::Road(0), "Ashby")),
        "Ashby is taken"
    );
    assert_eq!(
        refusal(&rename(&town(30.0), Named::Road(0), "   ")),
        "a name needs a letter or two"
    );
    let d = ok(rename(&town(30.0), Named::Town, "Ashwell")).draft;
    assert_eq!(d.name, "Ashwell");
    assert_eq!(d.open.as_ref().unwrap().areas[0].name, "Ashwell");
}

// ---- a street drawn with homes along it, on a generated world ----

#[test]
fn a_street_drawn_with_homes_gets_homes_from_the_lot_mix_along_it() {
    let (c, t) = ct();
    let hamlet = generate_world(
        c,
        t,
        "country",
        4242.0,
        None,
        &mut |_| {},
        &opts(Some(TownSize::Hamlet), Some(Villages::None)),
        None,
    )
    .unwrap();
    let mut found = None;
    'roads: for r in &hamlet.roads {
        if r.area != Some(0.0) || r.kind == Some(RoadKind::Trail) || r.bridge.is_some() {
            continue;
        }
        let ls = lengths(&r.points);
        let mut s = 10.0;
        while s < ls[ls.len() - 1] - 10.0 {
            let pa = point_at(&r.points, s, &ls);
            for side in [1.0, -1.0] {
                let n = [-pa.t[1] * side, pa.t[0] * side];
                let from = [
                    pa.p[0] + n[0] * (r.width / 2.0 + 2.0),
                    pa.p[1] + n[1] * (r.width / 2.0 + 2.0),
                ];
                let points = vec![from, [from[0] + n[0] * 40.0, from[1] + n[1] * 40.0]];
                let e = draw_street(
                    &hamlet,
                    t,
                    c,
                    &StreetStroke {
                        points: points.clone(),
                        kind: RoadKind::Street,
                        asked: false,
                        oneway: None,
                        clear: true,
                        fill: true,
                        seed: 11.0,
                    },
                );
                if let Ok(e) = e
                    && e.draft.roads.len() > hamlet.roads.len()
                    && e.draft.slots.len() > hamlet.slots.len() - e.cleared.len()
                {
                    found = Some((points, e.draft, e.cleared.len()));
                    break 'roads;
                }
            }
            s += 12.0;
        }
    }
    let (points, drawn, cleared) = found.expect("no street with homes could be drawn");
    let road = drawn.roads.len() - 1;
    let e = super::super::ground::entries_of(&drawn, t);
    let along: Vec<&PlotSlot> = drawn
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| s.kind == SlotKind::House && e[*i].road == road as i64)
        .map(|(_, s)| s)
        .collect();
    assert!(!along.is_empty());
    assert_eq!(
        drawn.slots.len(),
        hamlet.slots.len() - cleared + along.len()
    );
    for s in &along {
        assert!(
            s.name
                .ends_with(&format!(" {}", drawn.roads[road].name.as_ref().unwrap()))
        );
    }
    let bare = draw_street(
        &hamlet,
        t,
        c,
        &StreetStroke {
            points,
            kind: RoadKind::Street,
            asked: false,
            oneway: None,
            clear: true,
            fill: false,
            seed: 11.0,
        },
    )
    .unwrap();
    assert_eq!(bare.draft.slots.len(), hamlet.slots.len() - cleared);
}

// ---- avenues and one-way streets drawn ----

#[test]
fn an_avenues_name_ends_as_one() {
    let none = |_: &str| false;
    let first = avenue_name("Foundry Street", &none);
    assert!(AVENUE_WAYS.iter().any(|w| first == format!("Foundry {w}")));
    assert_eq!(avenue_name("Foundry Street", &none), first);
    let mill = avenue_name("Mill Lane, Ashby", &none);
    assert!(
        AVENUE_WAYS
            .iter()
            .any(|w| mill == format!("Mill {w}, Ashby"))
    );
    for kept in ["Birch Avenue", "Linden Way", "Main Street 3", "Broadway"] {
        assert_eq!(avenue_name(kept, &none), kept);
    }
    assert_ne!(avenue_name("Foundry Street", &|n| n == first), first);
    assert_eq!(
        avenue_name("Foundry Street", &|n| n.starts_with("Foundry ")),
        "Foundry Street"
    );
}

fn past(z: f64) -> Vec<Pt> {
    vec![[240.0, MAIN_Z + 8.0], [240.0, z], [200.0, z], [100.0, z]]
}

#[test]
fn an_avenue_is_14_m_wide_and_keeps_clear() {
    let street = last(&ok(draw(&town(30.0), past(140.0))).draft);
    assert_eq!(street.width, 7.0);
    assert_ne!(
        refusal(&draw_kind(&town(30.0), past(140.0), RoadKind::Avenue)),
        ""
    );
    let avenue = last(&ok(draw_kind(&town(30.0), past(150.0), RoadKind::Avenue)).draft);
    assert_eq!(
        (avenue.kind, avenue.width, avenue.area),
        (Some(RoadKind::Avenue), 14.0, Some(0.0))
    );
    let sn = street.name.unwrap();
    let words: Vec<&str> = sn.split(' ').collect();
    let head = words[..words.len() - 1].join(" ");
    assert!(
        AVENUE_WAYS
            .iter()
            .any(|w| avenue.name.as_deref() == Some(format!("{head} {w}").as_str())),
        "{:?}",
        avenue.name
    );
    assert_eq!(
        made_kind(
            &town(30.0),
            &line(390.0, 120.0, 390.0, 280.0),
            RoadKind::Avenue,
            true
        ),
        (RoadKind::Avenue, None)
    );
    assert_eq!(
        made_kind(
            &town(30.0),
            &line(390.0, 120.0, 390.0, 280.0),
            RoadKind::Avenue,
            false
        ),
        (RoadKind::Country, None)
    );
}

#[test]
fn a_one_way_street_goes_the_way_it_is_drawn() {
    let route = vec![
        [300.0, MAIN_Z + 8.0],
        [300.0, 160.0],
        [340.0, 160.0],
        [376.0, 160.0],
    ];
    let one_way = |way: i8, pts: Vec<Pt>| {
        draw_street(
            &town(30.0),
            tt(),
            cc(),
            &StreetStroke {
                oneway: Some(way),
                ..stroke(pts, RoadKind::Street, true, 7.0)
            },
        )
    };
    for way in [1i8, -1] {
        let d = ok(one_way(way, route.clone())).draft;
        let r = last(&d);
        assert_eq!(r.ends, [RoadEnd::Join, RoadEnd::Join]);
        assert!(r.points[0][1] < r.points[r.points.len() - 1][1]);
        assert_eq!(oneway_of(r.kind, r.oneway), way);
        assert!(strongly_connected(&d.roads, false));
    }
    let back = last(&ok(one_way(1, route.iter().rev().copied().collect())).draft);
    assert_eq!(
        oneway_of(back.kind, back.oneway),
        if back.points[0][0] > back.points[back.points.len() - 1][0] {
            1
        } else {
            -1
        }
    );
    assert_eq!(refusal(&one_way(1, route[..3].to_vec())), ONE_WAY_ENDS);
}

#[test]
fn a_one_way_street_is_judged_by_which_roads_it_cuts_off() {
    let mut trapped = town(30.0);
    trapped.roads.push(RoadPlan {
        oneway: Some(1),
        ..road(
            line(250.0, MAIN_Z + 2.15, 250.0, 160.0),
            [RoadEnd::Join, RoadEnd::Join],
            RoadKind::Lane,
            Some(0.0),
            "Trap Lane",
        )
    });
    trapped.roads.push(road(
        line(180.0, 160.0, 330.0, 160.0),
        [RoadEnd::Dead, RoadEnd::Dead],
        RoadKind::Street,
        Some(0.0),
        "Pound Road",
    ));
    let (trap, pound) = (trapped.roads.len() - 2, trapped.roads.len() - 1);
    let cut = cut_off_roads(&trapped.roads, CutOffAsk::default());
    assert!(cut.contains(&trap) && cut.contains(&pound));
    let one_way = |pts: Vec<Pt>| {
        draw_street(
            &trapped,
            tt(),
            cc(),
            &StreetStroke {
                oneway: Some(1),
                ..stroke(pts, RoadKind::Street, true, 7.0)
            },
        )
    };
    let out = ok(one_way(line(300.0, 160.0, 300.0, MAIN_Z + 3.5 + 1.0)));
    assert_eq!(
        cut_off_roads(&out.draft.roads, CutOffAsk::default()),
        Vec::<usize>::new()
    );
    assert_eq!(
        refusal(&one_way(line(210.0, MAIN_Z + 3.5 + 1.0, 210.0, 160.0))),
        CUT_OFF
    );
}

#[test]
fn a_street_drawn_into_the_motorway_is_refused() {
    let d = hierarchy(None);
    assert_eq!(
        refusal(&draw(&d, vec![[250.0, 92.0], [250.0, 260.0]])),
        CROSS_MOTORWAY
    );
    assert_eq!(
        refusal(&draw_kind(
            &d,
            vec![[250.0, 92.0], [250.0, 260.0]],
            RoadKind::Trail
        )),
        CROSS_MOTORWAY
    );
    let meet = Meeting::new(&d.roads, false, 7.0);
    assert_eq!(meet.snap([250.0, 202.0]), End::Free);
    assert!(!meet.joinable(MOTORWAY_EAST));
    assert!(!meet.joinable(OFF_RAMP));
}

// ---- a road's kind and way changed ----

#[test]
fn made_an_avenue_it_clears_the_lots_in_its_way() {
    assert_eq!(
        refusal(&change_kind(
            &town(30.0),
            tt(),
            0,
            RoadKind::Avenue,
            None,
            false
        )),
        "7 lots are in its way"
    );
    let wide = ok(change_kind(
        &town(30.0),
        tt(),
        0,
        RoadKind::Avenue,
        None,
        true,
    ));
    let high = &wide.draft.roads[0];
    assert_eq!(
        (high.kind, high.width, high.area),
        (Some(RoadKind::Avenue), 14.0, Some(0.0))
    );
    assert_eq!(wide.cleared, vec![0, 1, 2, 3, 4, 5, 6]);
    for r in [1, 3] {
        assert!((wide.draft.roads[r].points[0][1] - (MAIN_Z + 7.0 - 1.35)).abs() < 0.05);
    }
    assert!(one_network(&wide.draft.roads));
    let narrow = ok(change_kind(
        &wide.draft,
        tt(),
        0,
        RoadKind::Street,
        None,
        false,
    ))
    .draft;
    assert_eq!(narrow.roads[0].width, 7.0);
    for r in [1, 3] {
        assert!((narrow.roads[r].points[0][1] - (MAIN_Z + 3.5 - 1.35)).abs() < 0.05);
    }
    assert!(one_network(&narrow.roads));
    let country = ok(change_kind(
        &town(30.0),
        tt(),
        1,
        RoadKind::Country,
        None,
        false,
    ))
    .draft;
    assert_eq!(
        (country.roads[1].kind, country.roads[1].area),
        (Some(RoadKind::Country), None)
    );
}

#[test]
fn made_wider_where_another_road_is_too_near_refused() {
    let mut crowded = town(30.0);
    crowded.roads.push(road(
        line(LANE_X + 10.0, 112.0, LANE_X + 10.0, 150.0),
        [RoadEnd::Dead, RoadEnd::Dead],
        RoadKind::Lane,
        Some(0.0),
        "Bell Lane",
    ));
    assert!(
        refusal(&change_kind(
            &crowded,
            tt(),
            1,
            RoadKind::Avenue,
            None,
            true
        ))
        .contains("there is no room for Mill Lane to be 14 m wide")
    );
}

#[test]
fn one_way_refused_with_a_dead_end_or_where_it_would_cut_homes_off() {
    assert_eq!(
        refusal(&change_kind(
            &town(30.0),
            tt(),
            1,
            RoadKind::Lane,
            Some(1),
            false
        )),
        ONE_WAY_ENDS
    );
    assert_eq!(
        refusal(&change_kind(
            &town(30.0),
            tt(),
            3,
            RoadKind::Country,
            Some(1),
            false
        )),
        CUT_OFF
    );
    let one = ok(change_kind(
        &town(30.0),
        tt(),
        0,
        RoadKind::Street,
        Some(1),
        false,
    ))
    .draft;
    assert_eq!(one.roads[0].oneway, Some(1));
    let flipped = ok(change_kind(
        &one,
        tt(),
        0,
        RoadKind::Street,
        Some(-1),
        false,
    ))
    .draft;
    assert_eq!(flipped.roads[0].oneway, Some(-1));
    assert_eq!(
        ok(change_kind(
            &flipped,
            tt(),
            0,
            RoadKind::Street,
            Some(0),
            false
        ))
        .draft
        .roads[0]
            .oneway,
        None
    );
    let lp = hierarchy(None);
    assert_eq!(
        refusal(&change_kind(
            &lp,
            tt(),
            LOOP[0],
            RoadKind::Street,
            Some(-1),
            false
        )),
        CUT_OFF
    );
    ok(change_kind(
        &lp,
        tt(),
        LOOP[0],
        RoadKind::Avenue,
        None,
        false,
    ));
    for r in [MOTORWAY_EAST, ON_RAMP] {
        assert!(
            refusal(&change_kind(&lp, tt(), r, RoadKind::Street, None, false))
                .contains("the motorway stays as it is")
        );
    }
    assert_eq!(
        refusal(&change_kind(
            &town(30.0),
            tt(),
            0,
            RoadKind::Motorway,
            None,
            false
        )),
        "only the world lays a motorway"
    );
}

#[test]
fn a_bridged_streets_way_changed_from_any_of_its_pieces() {
    let before = town(30.0);
    let d = ok(draw(
        &before,
        vec![[120.0, MAIN_Z + 6.0], [120.0, FAR_Z - 6.0]],
    ))
    .draft;
    let pieces: Vec<usize> = (before.roads.len()..d.roads.len()).collect();
    assert_eq!(pieces.len(), 3);
    let deck = *pieces
        .iter()
        .find(|&&i| d.roads[i].bridge.is_some())
        .unwrap();
    let north = |x: &NeighbourhoodDraft| -> Vec<i8> {
        pieces
            .iter()
            .map(|&i| {
                let r = &x.roads[i];
                let dz = r.points[r.points.len() - 1][1] - r.points[0][1];
                (oneway_of(r.kind, r.oneway) as f64 * dz.signum()) as i8
            })
            .collect()
    };
    let mut turned = d.clone();
    let p2 = &mut turned.roads[pieces[2]];
    p2.points.reverse();
    p2.ends = [p2.ends[1], p2.ends[0]];
    for start in [d.clone(), turned] {
        let one = ok(change_kind(
            &start,
            tt(),
            pieces[0],
            RoadKind::Street,
            Some(1),
            false,
        ))
        .draft;
        let way = north(&one)[0];
        assert_ne!(way, 0);
        assert_eq!(north(&one), vec![way, way, way]);
        assert_eq!(
            cut_off_roads(&one.roads, CutOffAsk::default()),
            Vec::<usize>::new()
        );
        let back = -oneway_of(one.roads[deck].kind, one.roads[deck].oneway);
        let flipped = ok(change_kind(
            &one,
            tt(),
            deck,
            RoadKind::Country,
            Some(back),
            false,
        ))
        .draft;
        assert_eq!(north(&flipped), vec![-way, -way, -way]);
        let k = flipped.roads[pieces[2]].kind.unwrap_or(RoadKind::Street);
        let both = ok(change_kind(&flipped, tt(), pieces[2], k, Some(0), false)).draft;
        assert_eq!(north(&both), vec![0, 0, 0]);
    }
    let dead = ok(draw(&before, vec![[120.0, MAIN_Z + 6.0], [120.0, 260.0]])).draft;
    let near = dead.roads.len() - 3;
    assert!(dead.roads.iter().any(|r| r.ends.contains(&RoadEnd::Dead)));
    assert_eq!(
        refusal(&change_kind(
            &dead,
            tt(),
            near,
            RoadKind::Street,
            Some(1),
            false
        )),
        ONE_WAY_ENDS
    );
}

// ---- the motorway removed ----

#[test]
fn removing_a_carriageway_or_a_ramp_takes_the_motorway_whole() {
    let d = hierarchy(None);
    for r in [MOTORWAY_WEST, OFF_RAMP] {
        let goes = what_goes(&d, tt(), r as i64).unwrap();
        for k in [MOTORWAY_EAST, MOTORWAY_WEST, OFF_RAMP, ON_RAMP] {
            assert!(goes.roads.contains(&k));
        }
    }
    let after = ok(remove_road(&d, tt(), MOTORWAY_EAST as i64)).draft;
    assert!(
        !after
            .roads
            .iter()
            .any(|r| matches!(r.kind, Some(RoadKind::Motorway) | Some(RoadKind::Ramp)))
    );
    let street = after
        .roads
        .iter()
        .find(|r| r.name.as_deref() == Some("Bridge Street"))
        .unwrap();
    assert_eq!(street.crosses, None);
    assert_eq!(street.ends, [RoadEnd::Join, RoadEnd::Out]);
}

#[test]
fn the_motorway_is_named_whole() {
    let laid = [
        "M36 Eastbound",
        "M36 Westbound",
        "Bridge Street",
        "M36 Junction 12 Exit",
        "M36 Junction 12 Entry",
    ];
    let mut roads = road_hierarchy().roads;
    for (i, n) in laid.iter().enumerate() {
        roads[i].name = Some(n.to_string());
    }
    let d = hierarchy(Some(roads));
    assert_eq!(motorway_name(&d.roads), "M36");
    for picked in [MOTORWAY_WEST, ON_RAMP] {
        let after = ok(rename(&d, Named::Road(picked), " M4 ")).draft;
        let names: Vec<String> = after.roads[..laid.len()]
            .iter()
            .map(|r| r.name.clone().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "M4 Eastbound",
                "M4 Westbound",
                "Bridge Street",
                "M4 Junction 12 Exit",
                "M4 Junction 12 Entry"
            ]
        );
        assert_eq!(motorway_name(&after.roads), "M4");
    }
    assert_eq!(ok(rename(&d, Named::Road(MOTORWAY_EAST), "M36")).draft, d);
    assert_eq!(
        refusal(&rename(&d, Named::Road(MOTORWAY_EAST), "Bridge Street")),
        "Bridge Street is taken"
    );
    assert_eq!(motorway_name(&road_hierarchy().roads), "Motorway");
    let w = ok(rename(
        &hierarchy(None),
        Named::Road(OFF_RAMP),
        "The Westway",
    ))
    .draft;
    assert_eq!(
        w.roads[..2]
            .iter()
            .map(|r| r.name.clone().unwrap())
            .collect::<Vec<_>>(),
        vec!["The Westway East", "The Westway West"]
    );
    let one = RoadPlan {
        name: Some("M5 Northbound".into()),
        ..road_hierarchy().roads[MOTORWAY_EAST].clone()
    };
    assert_eq!(motorway_name(&[one]), "M5");
}

#[test]
fn another_road_removed_what_the_motorway_crosses_is_numbered_as_the_roads_now_are() {
    let d = hierarchy(None);
    let after = ok(remove_road(&d, tt(), (LOOP[0] - 1) as i64)).draft;
    let east = after
        .roads
        .iter()
        .find(|r| r.name.as_deref() == Some("Motorway East"))
        .unwrap();
    let bridge_street = after
        .roads
        .iter()
        .position(|r| r.name.as_deref() == Some("Bridge Street"))
        .unwrap();
    assert_eq!(
        east.crosses,
        Some(vec![RoadCrossing {
            road: bridge_street as f64,
            s: d.roads[MOTORWAY_EAST].crosses.as_ref().unwrap()[0].s
        }])
    );
    let _ = BRIDGE_STREET;
}

#[test]
fn strongly_connected_the_fixture_a_one_way_dead_end_a_crossroads() {
    let roads = road_hierarchy().roads;
    assert!(strongly_connected(&roads, false));
    let mut dead_end = roads.clone();
    dead_end.push(RoadPlan {
        oneway: Some(1),
        ..road(
            line(210.0, 40.0, 240.0, 40.0),
            [RoadEnd::Join, RoadEnd::Dead],
            RoadKind::Street,
            None,
            "Cul",
        )
    });
    assert!(!strongly_connected(&dead_end, false));
    assert_eq!(
        cut_off_roads(&dead_end, CutOffAsk::default()),
        vec![roads.len()]
    );
    assert_eq!(
        cut_off_any_way(&roads, CutOffAsk::default()),
        Vec::<usize>::new()
    );
}
