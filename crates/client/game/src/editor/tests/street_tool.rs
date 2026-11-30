//! `streetTool.test.ts` (31 cases): the Street tool and its live checks on the hand-made town (a high street across the
//! world with a lane off it, a river south of it and a far lane past the river); the same cases and values.

use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, WorldMeta};
use client_worldgen::edit::Edited;
use client_worldgen::edit::streets::{CROSS_MOTORWAY, ONE_WAY_ENDS, StreetStroke, draw_street};
use client_worldgen::land::{LAND_CELL, Land, blank_land};
use client_worldgen::land_follow::{FollowParts, measure_land};
use client_worldgen::roads::Pt;
use client_worldgen::town_types::NeighbourhoodDraft;

use super::super::street_live::*;
use super::super::street_tool::*;
use super::super::tools::{Along, StageTool, StreetKindChoice};
use super::*;
use client_base::render_types::GhostRoadTone;
use client_worldgen::built_surface::profile_of;

fn live(draft: &NeighbourhoodDraft, pts: &[Pt], ask: StreetOptions) -> LiveStreet {
    live_street(draft, &LiveContext::new(draft, &tt()), pts, ask)
}

fn opts(kind: RoadKind) -> StreetOptions {
    StreetOptions::of(kind)
}

fn asked(kind: RoadKind) -> StreetOptions {
    StreetOptions {
        asked: true,
        ..StreetOptions::of(kind)
    }
}

fn drawn(draft: &NeighbourhoodDraft, points: &[Pt], kind: RoadKind) -> Edited {
    draw_street(
        draft,
        &tt(),
        &cc(),
        &StreetStroke {
            points: points.to_vec(),
            kind,
            asked: false,
            oneway: None,
            clear: true,
            fill: false,
            seed: 7.0,
        },
    )
}

fn refusal(e: &Edited) -> Option<String> {
    e.as_ref().err().cloned()
}

/// The live checks' verdict and `draw_street`'s on the same stroke.
fn both(draft: &NeighbourhoodDraft, points: &[Pt], kind: RoadKind) -> (LiveStreet, Edited) {
    (live(draft, points, opts(kind)), drawn(draft, points, kind))
}

fn tap(tool: &mut StreetTool, ed: &mut FakeEditor, x: f64, y: f64) {
    tool.down(ed, x, y);
    tool.up(ed);
}

fn bad_stretches(l: &LiveStreet) -> Vec<Stretch> {
    l.stretches
        .iter()
        .copied()
        .filter(|s| s.tone == StretchTone::Bad)
        .collect()
}

mod drawing {
    use super::*;

    #[test]
    fn points_are_set_taken_back_and_dropped_the_pointer_is_its_last_point() {
        let mut s = StreetDrawing::default();
        assert!(!s.drawing());
        s.add([10.0, 10.0]);
        s.add([10.2, 10.1]); // (as good as the same point: not set again)
        s.add([40.0, 10.0]);
        s.cursor = Some([60.0, 20.0]);
        assert_eq!(s.line(), vec![[10.0, 10.0], [40.0, 10.0], [60.0, 20.0]]);
        assert!(s.back());
        assert_eq!(s.points, vec![[10.0, 10.0]]);
        s.clear();
        assert!(!s.drawing());
        assert!(!s.back());
    }

    #[test]
    fn where_a_street_would_start_a_t_on_the_road_nearby_a_dead_end_carried_on_or_the_open() {
        let draft = town(30.0, None);
        let off = start_at(&draft, [120.0, MAIN_Z - 9.0], RoadKind::Street).unwrap();
        assert_eq!(off.road, 0);
        assert!(!off.extend);
        assert!((off.at[0] - 120.0).abs() < 0.5);
        assert!((off.at[1] - MAIN_Z).abs() < 0.05);
        let on = start_at(&draft, [LANE_X + 3.0, 136.0], RoadKind::Street).unwrap();
        assert_eq!((on.road, on.extend, on.at), (1, true, [LANE_X, 130.0]));
        assert!(start_at(&draft, [250.0, 40.0], RoadKind::Street).is_none());
    }
}

mod agree_with_draw_street {
    use super::*;

    #[test]
    fn a_street_from_the_high_street_across_the_river_to_far_lane_a_bridge_finished_no_reason_against_it()
     {
        let draft = town(30.0, None);
        let (l, d) = both(
            &draft,
            &[[87.0, MAIN_Z + 8.0], [87.0, FAR_Z - 8.0]],
            RoadKind::Street,
        );
        assert_eq!(l.why, None);
        assert!(l.reached);
        assert_eq!(
            l.joins.iter().map(|j| j.ok).collect::<Vec<_>>(),
            vec![true, true]
        );
        assert_eq!(l.bridges, vec![30.0]);
        assert_eq!(
            l.stretches
                .iter()
                .filter(|s| s.tone == StretchTone::Bridge)
                .count(),
            1
        );
        assert_eq!(
            runs_of(&l.line, &l.stretches)
                .iter()
                .map(|r| r.tone)
                .collect::<Vec<_>>(),
            vec![RunTone::New, RunTone::Bridge, RunTone::New]
        );
        assert_eq!(refusal(&d), None);
        // Once draw_street has had its say, the ghosts are the roads it makes: the bridge pale; and Far Lane, which it
        // finishes on, green.
        assert_eq!(l.finish_on, 2);
        let g = street_ghosts(&draft, &tt(), &l, Some(&d), None);
        let mut tones: Vec<String> = g.roads.iter().map(|r| format!("{:?}", r.tone)).collect();
        tones.sort();
        assert_eq!(tones, vec!["Bridge", "Join", "New", "New"]);
        assert_eq!(
            g.roads
                .iter()
                .find(|r| r.tone == GhostRoadTone::Join)
                .unwrap()
                .points,
            draft.roads[2].points
        );
    }

    #[test]
    fn over_a_footpath_by_the_bank_and_the_river_into_the_open_on_the_far_side_a_bridge_the_footpath_crossed()
     {
        let mut draft = town(30.0, None);
        let mut pts = line(60.0, MAIN_Z + 3.5, 60.0, 192.0);
        pts.extend(line(60.0, 192.0, 200.0, 192.0).into_iter().skip(1));
        let mut trail = road(
            pts,
            [RoadEnd::Join, RoadEnd::Dead],
            RoadKind::Trail,
            Some(0.0),
            "Ashmouth Fishing Jetty Trail",
        );
        trail.width = 2.0;
        draft.roads.push(trail);
        let (l, d) = both(
            &draft,
            &[[130.0, MAIN_Z + 8.0], [126.0, 190.0], [120.0, 265.0]],
            RoadKind::Street,
        );
        assert_eq!(l.why, None);
        assert_eq!(l.open, None);
        assert_eq!(l.bridges.len(), 1);
        assert_eq!(refusal(&d), None);
        let made = d.unwrap().draft;
        assert_eq!(
            made.roads
                .iter()
                .filter(|r| r.name.as_deref().is_some_and(|n| n.starts_with("Ashmouth")))
                .count(),
            2
        );
    }

    #[test]
    fn a_crossing_too_wide_for_a_bridge_red_over_the_water_the_same_reason() {
        let (l, d) = both(
            &town(80.0, None),
            &[[87.0, MAIN_Z + 8.0], [87.0, FAR_Z - 8.0]],
            RoadKind::Street,
        );
        assert!(l.why.is_some());
        assert_eq!(l.why, refusal(&d));
        let bad = bad_stretches(&l)[0];
        // (Its stretch: the water and the straight run onto it either side.)
        assert!(bad.from < RIVER_Z - MAIN_Z);
        assert!(bad.to > RIVER_Z + 80.0 - MAIN_Z - 10.0);
    }

    #[test]
    fn a_tight_bend_red_where_it_bends_the_same_reason() {
        let (l, d) = both(
            &town(30.0, None),
            &[
                [250.0, MAIN_Z - 8.0],
                [250.0, 60.0],
                [262.0, 66.0],
                [250.0, 30.0],
            ],
            RoadKind::Street,
        );
        assert_eq!(l.why.as_deref(), Some("it bends tighter than 9 m"));
        assert_eq!(refusal(&d), l.why);
        assert!(
            l.stretches
                .iter()
                .any(|s| s.tone == StretchTone::Bad && s.to - s.from < 40.0)
        );
    }

    #[test]
    fn a_junction_within_14_m_of_another_slides_along_the_road_to_where_there_is_room_with_none_either_side_its_mark_red()
     {
        let (l, d) = both(
            &town(30.0, None),
            &[[LANE_X + 6.0, MAIN_Z - 8.0], [LANE_X + 6.0, 62.0]],
            RoadKind::Street,
        );
        assert_eq!(l.why, None);
        assert_eq!(refusal(&d), None);
        assert_eq!(l.joins.len(), 1);
        // (Off the high street 6 m from Mill Lane: slid 8 m on, 14 m from it.)
        assert!((l.joins[0].at[0] - (LANE_X + 14.0)).abs() < 0.5);
        assert!((l.joins[0].at[1] - MAIN_Z).abs() < 0.05);
        // (Bell Lane north of the high street 24 m from Mill Lane: 16 m either way is too near one or the other.)
        let mut crowded = town(30.0, None);
        crowded.roads.push(road(
            line(LANE_X + 24.0, MAIN_Z - 2.15, LANE_X + 24.0, 70.0),
            [RoadEnd::Join, RoadEnd::Dead],
            RoadKind::Lane,
            Some(0.0),
            "Bell Lane",
        ));
        let (l, d) = both(
            &crowded,
            &[[LANE_X + 10.0, MAIN_Z - 8.0], [LANE_X + 10.0, 62.0]],
            RoadKind::Street,
        );
        assert!(
            l.why
                .as_deref()
                .unwrap()
                .contains("within 14 m of another junction")
        );
        assert_eq!(refusal(&d), l.why);
        assert!(l.joins.iter().any(|j| !j.ok));
    }

    #[test]
    fn a_road_alongside_another_red_where_it_runs_alongside_the_same_reason() {
        let (l, d) = both(
            &town(30.0, None),
            &[
                [100.0, MAIN_Z - 30.0],
                [100.0, MAIN_Z - 12.0],
                [300.0, MAIN_Z - 12.0],
            ],
            RoadKind::Street,
        );
        assert!(l.why.is_some());
        assert_eq!(refusal(&d), l.why);
        assert!(l.stretches.iter().any(|s| s.tone == StretchTone::Bad));
    }

    #[test]
    fn a_footpath_over_the_water_the_same_reason() {
        let (l, d) = both(
            &town(30.0, None),
            &[[87.0, MAIN_Z + 8.0], [87.0, FAR_Z - 8.0]],
            RoadKind::Trail,
        );
        assert_eq!(
            l.why.as_deref(),
            Some("a footpath does not cross the water")
        );
        assert_eq!(refusal(&d), l.why);
    }

    #[test]
    fn a_dead_end_longer_than_a_court_is_drawn_as_it_is_a_bridge_with_no_road_beyond_it_is_not_finished_yet()
     {
        let (l, d) = both(
            &town(30.0, None),
            &[[250.0, MAIN_Z - 8.0], [250.0, 30.0]],
            RoadKind::Street,
        );
        assert_eq!(l.why, None);
        assert_eq!(l.open, None);
        assert_eq!(refusal(&d), None);
        // (Over the river and ending 5 m past it: the bridge has no road on beyond it yet.)
        let (l, d) = both(
            &town(30.0, None),
            &[[87.0, MAIN_Z + 8.0], [87.0, RIVER_Z + 35.0]],
            RoadKind::Street,
        );
        assert_eq!(l.why, None);
        assert!(!l.reached);
        assert!(
            l.open
                .as_deref()
                .unwrap()
                .starts_with("a bridge needs a road on at each end")
        );
        assert!(bad_stretches(&l).is_empty());
        assert!(unfinished(&refusal(&d).unwrap()));
        // (A street joining no road is unfinished too; a tight bend is not.)
        let none = drawn(
            &town(30.0, None),
            &[[250.0, 20.0], [250.0, 70.0]],
            RoadKind::Street,
        );
        assert!(unfinished(&refusal(&none).unwrap()));
        assert!(!unfinished("it bends tighter than 9 m"));
    }

    #[test]
    fn a_street_up_a_steep_slope_is_tinted_where_it_would_need_more_cut_or_fill_than_the_settle_allows()
     {
        let mut steep = blank_land(W, D, "drawn");
        // (Rising 30 m over 40 m north of the high street: z 60 to 20.)
        let cols = steep.cols as usize;
        for j in 0..steep.rows as usize {
            for i in 0..cols {
                steep.h[j * cols + i] = client_base::js::round(
                    ((60.0 - j as f64 * 2.0) * 0.75).clamp(0.0, 30.0) * 100.0,
                ) as i16;
            }
        }
        let up: Vec<Pt> = vec![[250.0, MAIN_Z - 8.0], [250.0, 20.0], [250.0, 2.0]];
        // (Out of the town's box: inside it the settle lays the land to the town's plane first.)
        let mut draft = town(30.0, Some(steep.clone()));
        let a = draft.open.as_mut().unwrap().areas[0].clone();
        draft.open.as_mut().unwrap().areas[0] = client_base::protocol_town::TownArea {
            z: MAIN_Z - 5.0,
            d: 150.0,
            ..a
        };
        let l = live(&draft, &up, opts(RoadKind::Street));
        assert!(l.steep);
        // (In the settle's own words: `over_words`.)
        let slope = l.slope.clone().unwrap();
        assert!(
            slope.starts_with("the ground under it would have to be dug out or built up ")
                && slope.ends_with(" m (4.0 m at most)"),
            "{slope}"
        );
        assert!(l.excess);
        assert_eq!(l.why, None);
        assert!(l.stretches.iter().any(|s| s.tone == StretchTone::Bad));
        let flat = live(
            &town(30.0, Some(blank_land(W, D, "drawn"))),
            &up,
            opts(RoadKind::Street),
        );
        assert!(!flat.steep);
        assert_eq!(flat.why, None);
        // Inside the town's box the same slope is not judged.
        let mut in_town = town(30.0, Some(steep));
        let a = in_town.open.as_ref().unwrap().areas[0].clone();
        in_town.open.as_mut().unwrap().areas[0] = client_base::protocol_town::TownArea {
            z: 0.0,
            d: 250.0,
            ..a
        };
        assert!(!live(&in_town, &up, opts(RoadKind::Street)).steep);
    }
}

#[test]
fn a_country_road_whose_dead_end_stretch_draw_street_makes_a_street_says_so_once_draw_street_has_had_its_say()
 {
    let draft = town(30.0, None);
    // (South off Far Lane, out of the town's box: a country road as the live checks have it; drawn, a street of no area.)
    let pts: Vec<Pt> = vec![[200.0, FAR_Z + 6.0], [200.0, 380.0]];
    let l = live(&draft, &pts, opts(RoadKind::Street));
    assert_eq!(l.kind, Some(RoadKind::Country));
    assert_eq!(kind_line(&draft, &l, None), "A country road");
    let v = verdict_of(&draft, &tt(), &cc(), &pts, opts(RoadKind::Street), 7.0);
    assert_eq!(kind_line(&draft, &l, Some(&v)), "A street");
    // (A short one stays a country road.)
    let short: Vec<Pt> = vec![[200.0, FAR_Z + 6.0], [200.0, FAR_Z + 40.0]];
    let sl = live(&draft, &short, opts(RoadKind::Street));
    let sv = verdict_of(&draft, &tt(), &cc(), &short, opts(RoadKind::Street), 7.0);
    assert_eq!(kind_line(&draft, &sl, Some(&sv)), "A country road");
    // Split at a bridge, the stretch before it a country road and the one past it made a street.
    let r = |kind: RoadKind, bridge: Option<[f64; 2]>| RoadPlan {
        bridge,
        ..road(
            line(0.0, 0.0, 0.0, 40.0),
            [RoadEnd::Join, RoadEnd::Join],
            kind,
            None,
            "x",
        )
    };
    let mut roads = draft.roads.clone();
    roads.extend([
        r(RoadKind::Country, None),
        r(RoadKind::Country, Some([5.0, 30.0])),
        r(RoadKind::Street, None),
    ]);
    let split = client_worldgen::edit::Made {
        made: Some(vec![4, 5, 6]),
        ..client_worldgen::edit::Made::of(
            NeighbourhoodDraft {
                roads,
                ..draft.clone()
            },
            vec![],
        )
    };
    let with = LiveStreet {
        bridges: vec![24.0],
        ..l
    };
    assert_eq!(
        kind_line(&draft, &with, Some(&Ok(split))),
        "A country road with a 24 m bridge, then a street to its dead end"
    );
}

mod tool {
    use super::*;

    #[test]
    fn clicks_set_points_the_one_on_a_road_ends_the_street_which_is_drawn_and_picked() {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tool.hover(&mut ed, 87.0, MAIN_Z + 12.0);
        assert!(
            ed.hint()
                .unwrap()
                .contains("Click to start a street off High Street"),
            "{:?}",
            ed.hint()
        );
        tap(&mut tool, &mut ed, 87.0, MAIN_Z + 8.0);
        tool.hover(&mut ed, 87.0, 160.0);
        assert!(!ed.said.ghosts.as_ref().unwrap().roads.is_empty());
        tap(&mut tool, &mut ed, 87.0, 160.0);
        // (Not on a road yet: still drawing, nothing drawn.)
        assert_eq!(ed.draft.roads.len(), 4);
        tool.hover(&mut ed, 87.0, FAR_Z - 3.0);
        let hint = ed.hint().unwrap().to_string();
        assert!(
            hint.contains("with a 30 m bridge. Joins Far Lane — click to finish"),
            "{hint}"
        );
        tap(&mut tool, &mut ed, 87.0, FAR_Z - 3.0);
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        assert!(ed.draft.roads.iter().any(|r| r.bridge.is_some()));
        // Split at its bridge: the stretch picked is the one nearest the last click (on to Far Lane), not the deck nor
        // the stretch before the bridge; the card lists all three.
        let stretches = drawn_stretches(&ed.draft.roads, &ed.choices.street.drawn);
        assert_eq!(
            stretches.iter().map(|x| x.deck).collect::<Vec<_>>(),
            vec![false, true, false]
        );
        let Some(super::super::super::pick::Picked::Road(picked)) = ed.said.selected else {
            panic!("a road picked")
        };
        assert!(stretches.iter().any(|x| x.road == picked));
        let r = &ed.draft.roads[picked];
        assert!(r.bridge.is_none());
        assert!(
            r.points
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max)
                > FAR_Z - 10.0
        );
        // Nothing left being drawn: a key goes to the editor (Esc puts the tool down).
        assert!(!tool.key(&mut ed, "Escape"));
    }

    #[test]
    fn the_stretch_picked_after_a_split_the_nearest_the_point_given_a_deck_only_when_nothing_else_is_near()
     {
        let r = |points: Vec<Pt>, bridge: Option<[f64; 2]>| RoadPlan {
            bridge,
            width: 7.0,
            ..road(
                points,
                [RoadEnd::Join, RoadEnd::Join],
                RoadKind::Street,
                None,
                "",
            )
        };
        let mut roads = vec![
            r(line(0.0, 0.0, 0.0, 50.0), None),
            r(line(0.0, 50.0, 0.0, 80.0), Some([0.0, 30.0])),
            r(line(0.0, 80.0, 0.0, 140.0), None),
        ];
        for x in roads.iter_mut() {
            x.name = None;
        }
        assert_eq!(stretch_near(&roads, &[0, 1, 2], [2.0, 130.0]), Some(2));
        assert_eq!(stretch_near(&roads, &[0, 1, 2], [2.0, 10.0]), Some(0));
        // (On the deck itself, the stretch it leads onto from the nearer bank.)
        assert_eq!(stretch_near(&roads, &[0, 1, 2], [0.0, 70.0]), Some(2));
        assert_eq!(stretch_near(&roads, &[1], [0.0, 70.0]), Some(1));
        assert_eq!(stretch_near(&roads, &[], [0.0, 70.0]), None);
        // The card lists them while the draft has them as named; not once one is gone or renamed.
        let named: Vec<(usize, String)> = (0..3).map(|i| (i, String::new())).collect();
        assert_eq!(
            drawn_stretches(&roads, &named)
                .iter()
                .map(|x| x.deck)
                .collect::<Vec<_>>(),
            vec![false, true, false]
        );
        let mut renamed = named.clone();
        renamed[0].1 = "Other Road".into();
        assert_eq!(drawn_stretches(&roads, &renamed), vec![]);
        assert_eq!(drawn_stretches(&roads, &named[..1]), vec![]);
    }

    #[test]
    fn backspace_takes_the_last_point_back_esc_drops_the_street_enter_ends_it_as_a_dead_end() {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        for (x, y) in [(250.0, MAIN_Z - 8.0), (250.0, 75.0), (250.0, 60.0)] {
            tap(&mut tool, &mut ed, x, y);
        }
        assert!(tool.key(&mut ed, "Backspace"));
        assert!(tool.key(&mut ed, "Escape"));
        assert!(!tool.key(&mut ed, "Enter"));
        assert_eq!(ed.draft.roads.len(), 4);
        tap(&mut tool, &mut ed, 250.0, MAIN_Z - 8.0);
        tap(&mut tool, &mut ed, 250.0, 70.0);
        assert!(tool.key(&mut ed, "Enter"));
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        assert_eq!(ed.draft.roads[4].ends, [RoadEnd::Join, RoadEnd::Dead]);
        assert_eq!(
            ed.said.selected,
            Some(super::super::super::pick::Picked::Road(4))
        );
    }

    #[test]
    fn enter_on_a_bridge_with_no_road_beyond_it_or_a_street_refused_keeps_what_was_drawn_and_says_why()
     {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tap(&mut tool, &mut ed, 87.0, MAIN_Z + 8.0);
        tap(&mut tool, &mut ed, 87.0, RIVER_Z + 35.0);
        tool.key(&mut ed, "Enter");
        assert!(
            ed.said
                .refusals
                .last()
                .unwrap()
                .contains("a bridge needs a road on at each end")
        );
        assert_eq!(ed.draft.roads.len(), 4);
        assert!(tool.key(&mut ed, "Backspace"));
    }

    #[test]
    fn enter_ends_the_street_where_the_pointer_rests_as_the_hint_says_the_last_click_over_the_water_the_pointer_on_the_far_bank()
     {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tap(&mut tool, &mut ed, 87.0, MAIN_Z + 8.0);
        tap(&mut tool, &mut ed, 87.0, RIVER_Z + 15.0);
        // (Ended at the last click, it would be a bridge with no road beyond it.)
        tool.hover(&mut ed, 87.0, RIVER_Z + 55.0);
        assert!(
            ed.hint()
                .unwrap()
                .contains("Enter or a double click ends it here as a dead end"),
            "{:?}",
            ed.hint()
        );
        tool.key(&mut ed, "Enter");
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        let made = &ed.draft.roads[4..];
        assert!(made.iter().any(|r| r.bridge.is_some()));
        let far = made
            .iter()
            .find(|r| r.ends.contains(&RoadEnd::Dead))
            .unwrap();
        assert!((far.points.last().unwrap()[1] - (RIVER_Z + 55.0)).abs() < 0.5);
    }

    #[test]
    fn a_freehand_drag_from_a_road_to_another_draws_the_street_when_let_go() {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tool.down(&mut ed, 87.0, MAIN_Z - 8.0);
        let mut y = MAIN_Z - 10.0;
        while y >= 40.0 {
            tool.move_(&mut ed, 87.0 + (MAIN_Z - y) * 0.3, y);
            y -= 3.0;
        }
        tool.move_(&mut ed, LANE_X + 0.5, 40.0);
        // (The lane runs only to z 130, south of the high street: this one ends in the open.)
        tool.up(&mut ed);
        assert_eq!(ed.draft.roads.len(), 4);
        tool.key(&mut ed, "Escape");
        // From the high street south over the river to Far Lane, drawn in one drag.
        tool.down(&mut ed, 87.0, MAIN_Z + 8.0);
        let mut y = MAIN_Z + 12.0;
        while y <= FAR_Z - 6.0 {
            tool.move_(&mut ed, 87.0, y);
            y += 3.0;
        }
        tool.up(&mut ed);
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        assert!(ed.draft.roads.iter().any(|r| r.bridge.is_some()));
        assert!(matches!(
            ed.said.selected,
            Some(super::super::super::pick::Picked::Road(_))
        ));
    }
}

/// The town with Hill Road east-west at z 140 (joining Round Road), the land 12 m up from z 125 north of the high street,
/// and the town's box moved west out of the way.
fn hill_town() -> NeighbourhoodDraft {
    let mut land = blank_land(W, D, "drawn");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            land.h[j * cols + i] = if j as f64 * LAND_CELL >= 125.0 {
                1200
            } else {
                0
            };
        }
    }
    let mut draft = town(30.0, Some(land));
    draft.roads.push(road(
        line(200.0, 140.0, 380.0, 140.0),
        [RoadEnd::Dead, RoadEnd::Join],
        RoadKind::Country,
        None,
        "Hill Road",
    ));
    let a = draft.open.as_ref().unwrap().areas[0].clone();
    draft.open.as_mut().unwrap().areas[0] = client_base::protocol_town::TownArea {
        x: 50.0,
        z: 20.0,
        w: 150.0,
        d: 60.0,
        ..a
    };
    draft
}

mod climb {
    use super::*;

    #[test]
    fn a_roads_steepest_climb_from_its_profile_is_measure_lands_over_a_gentle_slope_and_a_steep_one_a_street_and_a_country_road()
     {
        for rise in [0.05, 0.1, 0.2] {
            for kind in [RoadKind::Street, RoadKind::Country] {
                let mut land: Land = blank_land(W, D, "drawn");
                let cols = land.cols as usize;
                for j in 0..land.rows as usize {
                    for i in 0..cols {
                        land.h[j * cols + i] = client_base::js::round(
                            ((i as f64 * LAND_CELL).min(120.0) - 100.0).max(0.0) * rise * 100.0,
                        ) as i16;
                    }
                }
                let points: Vec<Pt> = (0..151)
                    .map(|k| [60.0 + k as f64, 200.0 + (k as f64 / 20.0).sin() * 10.0])
                    .collect();
                let mut meta: WorldMeta = serde_json::from_value(serde_json::json!({})).unwrap();
                meta.roads = Some(vec![RoadPlan {
                    width: 7.0,
                    ..road(
                        points.clone(),
                        [RoadEnd::Dead, RoadEnd::Dead],
                        kind,
                        None,
                        "",
                    )
                }]);
                meta.roads.as_mut().unwrap()[0].name = None;
                let world = FollowParts {
                    width: W,
                    depth: D,
                    plots: vec![],
                    meta: Some(meta),
                    junctions: vec![],
                };
                let measured = measure_land(&world, &land, &land, 0.0, false);
                let l = climb_of(&profile_of(&points, kind, &land, (None, None)), kind, None);
                let grade = measured
                    .slopes
                    .grade
                    .iter()
                    .find(|(k, _)| *k == kind)
                    .unwrap()
                    .1;
                assert!(
                    (l.steepest - grade).abs() < 5e-7,
                    "{kind:?} {rise}: {} vs {grade}",
                    l.steepest
                );
                assert_eq!(!l.over.is_empty(), measured.roads.contains(&0));
                assert!(l.steepest <= client_base::road_kinds::kind_info(Some(kind)).grade + 1e-4);
            }
        }
    }

    #[test]
    fn a_street_between_two_roads_at_different_heights_red_said_in_the_settles_words_clearly_too_steep_the_tool_refuses_it()
     {
        let draft = hill_town();
        let up: Vec<Pt> = vec![[250.0, MAIN_Z - 8.0], [250.0, 142.0]];
        let l = live(&draft, &up, opts(RoadKind::Street));
        assert_eq!(l.why, None);
        assert!(l.reached);
        assert_eq!(l.kind, Some(RoadKind::Country));
        assert!(
            l.climb
                > client_base::road_kinds::kind_info(Some(RoadKind::Country)).grade + 0.01 + 0.03
        );
        let slope = l.slope.clone().unwrap();
        assert!(
            slope.starts_with("it would climb ")
                && slope.ends_with(" %, more than a country may (12 %)"),
            "{slope}"
        );
        assert!(l.excess);
        assert!(l.stretches.iter().any(|x| x.tone == StretchTone::Bad));
        // The same street on flat land is not.
        let mut flat = hill_town();
        flat.open.as_mut().unwrap().land = Some(blank_land(W, D, "drawn"));
        let f = live(&flat, &up, opts(RoadKind::Street));
        assert!(!f.steep && !f.excess && f.slope.is_none());
        // The tool refuses it when it reaches Hill Road, and keeps drawing.
        let mut ed = FakeEditor::new(draft);
        let mut tool = StreetTool::new(&mut ed);
        tap(&mut tool, &mut ed, 250.0, MAIN_Z - 8.0);
        tool.hover(&mut ed, 250.0, 142.0);
        let hint = ed.hint().unwrap().to_string();
        assert!(
            hint.starts_with("It would climb ") && hint.contains("Draw it another way"),
            "{hint}"
        );
        tap(&mut tool, &mut ed, 250.0, 142.0);
        assert_eq!(ed.said.refusals.last(), l.slope.as_ref());
        assert_eq!(ed.draft.roads.len(), 5);
        assert!(tool.key(&mut ed, "Backspace"));
    }
}

mod magnet {
    use super::*;

    #[test]
    fn the_pointer_is_pulled_to_a_road_a_dead_end_or_the_edge_within_28_px_not_back_to_the_road_it_starts_on_near_its_start()
     {
        assert_eq!(pull_reach(1.0), 28.0);
        assert_eq!(pull_reach(0.1), 10.0);
        assert_eq!(pull_reach(5.0), 40.0);
        let draft = town(30.0, None);
        let (at, pull) = pull_at(&draft, [120.0, 80.0], 28.0, RoadKind::Street, None);
        let pull = pull.unwrap();
        assert_eq!(
            (pull.kind, pull.road),
            (client_worldgen::edit::streets::MagnetKind::Road, 0)
        );
        assert!((at[1] - (MAIN_Z - 5.5)).abs() < 1e-6);
        assert_eq!(
            pull_at(&draft, [120.0, 80.0], 10.0, RoadKind::Street, None),
            ([120.0, 80.0], None)
        );
        // (A street begun by the high street at x 120: not pulled back onto it within 30 m, but further along.)
        assert!(
            pull_at(
                &draft,
                [125.0, 75.0],
                28.0,
                RoadKind::Street,
                Some([120.0, 92.0])
            )
            .1
            .is_none()
        );
        assert_eq!(
            pull_at(
                &draft,
                [160.0, 75.0],
                28.0,
                RoadKind::Street,
                Some([120.0, 92.0])
            )
            .1
            .map(|p| p.road),
            Some(0)
        );
    }

    #[test]
    fn a_click_20_m_off_a_road_starts_the_street_on_it_with_the_ground_ten_times_nearer_zoomed_in_not()
     {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tool.hover(&mut ed, 120.0, 80.0);
        assert!(
            ed.hint()
                .unwrap()
                .contains("Click to start a street off High Street")
        );
        tap(&mut tool, &mut ed, 120.0, 80.0);
        tap(&mut tool, &mut ed, 120.0, 62.0);
        tool.key(&mut ed, "Enter");
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        assert_eq!(ed.draft.roads[4].ends, [RoadEnd::Join, RoadEnd::Dead]);
        // (The editor's own scale: 0.1 m a px, so the magnet reaches its least, 10 m.)
        let mut near = FakeEditor::new(town(30.0, None));
        near.scale = Some(0.1);
        let mut zoomed = StreetTool::new(&mut near);
        zoomed.hover(&mut near, 120.0, 80.0);
        assert!(
            near.hint()
                .unwrap()
                .contains("Click on a road to start a street off it")
        );
    }

    #[test]
    fn a_corner_set_near_a_road_stays_where_it_is_set_when_the_street_pulled_there_would_be_refused()
     {
        let mut ed = FakeEditor::new(town(30.0, None));
        let mut tool = StreetTool::new(&mut ed);
        tap(&mut tool, &mut ed, 100.0, MAIN_Z - 8.0);
        // (25 m north of the high street, 60 m along from where the street starts: pulled down onto it, the street would
        // run alongside it; so it stays a corner.)
        tap(&mut tool, &mut ed, 160.0, 75.0);
        assert_eq!(ed.draft.roads.len(), 4);
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        // (The line as drawn ends at the corner, not on the high street.)
        let ends: Vec<Pt> = ed
            .said
            .ghosts
            .as_ref()
            .unwrap()
            .roads
            .iter()
            .map(|r| *r.points.last().unwrap())
            .collect();
        assert!(ends.iter().any(|[x, z]| (x - 160.0).hypot(z - 75.0) < 1.0));
    }

    #[test]
    fn enter_carries_a_street_ended_short_of_a_road_on_to_it_within_24_m_past_that_it_ends_as_a_dead_end()
     {
        let draft = town(30.0, None);
        let ask = StreetAsk {
            kind: RoadKind::Street,
            asked: false,
            clear: true,
            along: Along::None,
            oneway: None,
        };
        // (From Far Lane north towards the high street, ended 20 m short of its middle.)
        let pts: Vec<Pt> = vec![[350.0, FAR_Z], [350.0, 120.0]];
        let ctx = LiveContext::new(&draft, &tt());
        let (points, on) = carry_on(&draft, &ctx, &pts, &ask).unwrap();
        assert!((points.last().unwrap()[1] - MAIN_Z).abs() < 0.5);
        assert_eq!(on.finish_on, 0);
        assert!(carry_on(&draft, &ctx, &[[350.0, FAR_Z], [350.0, 150.0]], &ask).is_none());
        // The tool, zoomed in so the click is not pulled there itself.
        let mut ed = FakeEditor::new(town(30.0, None));
        ed.scale = Some(0.1);
        let mut tool = StreetTool::new(&mut ed);
        for [x, y] in &pts {
            tap(&mut tool, &mut ed, *x, *y);
        }
        assert_eq!(ed.draft.roads.len(), 4);
        // (Once the pointer rests there, the hint says what Enter does: carries it on.)
        tool.hover(&mut ed, pts[1][0], pts[1][1]);
        ed.clock += 300.0;
        tool.tick(&mut ed);
        assert!(
            ed.hint()
                .unwrap()
                .ends_with("Enter or a double click carries it on to High Street just ahead."),
            "{:?}",
            ed.hint()
        );
        tool.key(&mut ed, "Enter");
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        let made = &ed.draft.roads[4..];
        assert!(!made.is_empty());
        assert!(
            made.iter()
                .all(|r| r.ends.iter().all(|e| *e == RoadEnd::Join))
        );
    }

    #[test]
    fn a_street_asked_for_on_the_card_stays_a_street_out_of_town_with_no_area() {
        let mut draft = hill_town();
        draft.open.as_mut().unwrap().land = Some(blank_land(W, D, "drawn"));
        let mut ed = FakeEditor::new(draft);
        let mut tool = StreetTool::new(&mut ed);
        ed.choices.street.kind = StreetKindChoice::Kind(RoadKind::Street);
        tap(&mut tool, &mut ed, 250.0, MAIN_Z - 8.0);
        tap(&mut tool, &mut ed, 250.0, 142.0);
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        let r = &ed.draft.roads[5];
        assert_eq!(r.kind, Some(RoadKind::Street));
        assert_eq!(r.area, None);
    }

    #[test]
    fn on_bare_land_after_clear_all_the_hint_says_the_first_street_runs_from_road_to_road() {
        let bare = NeighbourhoodDraft {
            roads: vec![],
            slots: vec![],
            ..town(30.0, None)
        };
        let mut ed = FakeEditor::new(bare);
        let mut tool = StreetTool::new(&mut ed);
        tool.hover(&mut ed, 200.0, 150.0);
        assert_eq!(ed.hint(), Some(FIRST_STREET));
        tool.leave(&mut ed);
        assert_eq!(ed.said.hints.last().unwrap(), &None);
        // From the edge to the edge: drawn, a way out at both ends.
        tap(&mut tool, &mut ed, 5.0, 150.0);
        tap(&mut tool, &mut ed, 395.0, 150.0);
        assert_eq!(ed.said.refusals, Vec::<String>::new());
        assert_eq!(
            ed.draft.roads.iter().map(|r| r.ends).collect::<Vec<_>>(),
            vec![[RoadEnd::Out, RoadEnd::Out]]
        );
    }
}

mod hierarchy {
    use super::*;

    #[test]
    fn an_avenue_the_live_checks_agree_with_draw_street_14_m_wide() {
        let draft = town(30.0, None);
        let ok: Vec<Pt> = vec![
            [240.0, MAIN_Z + 8.0],
            [240.0, 150.0],
            [200.0, 150.0],
            [100.0, 150.0],
        ];
        let l = live(&draft, &ok, asked(RoadKind::Avenue));
        assert_eq!(l.why, None);
        assert_eq!(l.width, 14.0);
        assert_eq!(l.kind, Some(RoadKind::Avenue));
        let made = verdict_of(&draft, &tt(), &cc(), &ok, asked(RoadKind::Avenue), 7.0).unwrap();
        assert_eq!(made.draft.roads.last().unwrap().width, 14.0);
        // (10 m past Mill Lane's dead end: a street passes, an avenue touches it.)
        let near: Vec<Pt> = vec![
            [240.0, MAIN_Z + 8.0],
            [240.0, 140.0],
            [200.0, 140.0],
            [100.0, 140.0],
        ];
        assert_eq!(live(&draft, &near, asked(RoadKind::Street)).finish_on, -1);
        assert_eq!(live(&draft, &near, asked(RoadKind::Avenue)).finish_on, 1);
    }

    #[test]
    fn the_cards_one_way_and_flip_the_way_asked_never_a_footpaths() {
        let mut c = super::super::super::tools::Choices::default();
        c.street.oneway = true;
        assert_eq!(ask_of(&c).oneway, Some(1));
        c.street.flip = true;
        assert_eq!(ask_of(&c).oneway, Some(-1));
        c.street.kind = StreetKindChoice::Kind(RoadKind::Trail);
        assert_eq!(ask_of(&c).oneway, None);
        let c = super::super::super::tools::Choices::default();
        assert_eq!(ask_of(&c).oneway, None);
    }

    #[test]
    fn arrows_along_a_one_way_line_the_way_cars_go() {
        let l = line(0.0, 50.0, 100.0, 50.0);
        assert!(arrow_ghosts(&l, 0, GhostRoadTone::Join).is_empty());
        let ahead = arrow_ghosts(&l, 1, GhostRoadTone::Join);
        assert_eq!(ahead.len(), 5);
        // (Each a chevron: its tip, the middle point, ahead of its arms.)
        for a in &ahead {
            assert!(a.points[1][0] > a.points[0][0]);
        }
        for a in arrow_ghosts(&l, -1, GhostRoadTone::Join) {
            assert!(a.points[1][0] < a.points[0][0]);
        }
        assert_eq!(line_way(&l, 1, [100.0, 50.0]), -1);
        assert_eq!(line_way(&l, -1, [0.0, 50.0]), -1);
    }

    #[test]
    fn a_one_way_street_drawn_open_till_it_ends_on_a_road_arrows_along_it_drawn_one_way_the_way_the_card_says()
     {
        for flip in [false, true] {
            let mut ed = FakeEditor::new(town(30.0, None));
            let mut tool = StreetTool::new(&mut ed);
            ed.choices.street.oneway = true;
            ed.choices.street.flip = flip;
            tap(&mut tool, &mut ed, 300.0, MAIN_Z + 8.0);
            tap(&mut tool, &mut ed, 300.0, 160.0);
            tool.hover(&mut ed, 340.0, 160.0);
            assert!(
                ed.hint()
                    .unwrap()
                    .contains("A one-way street ends on a road at both ends"),
                "{:?}",
                ed.hint()
            );
            let arrows: Vec<_> = ed
                .said
                .ghosts
                .as_ref()
                .unwrap()
                .roads
                .iter()
                .filter(|g| g.width < 1.0)
                .collect();
            assert!(!arrows.is_empty());
            // (Up from the high street, then east: the last arrow points east, or west flipped.)
            let last = arrows.last().unwrap();
            let sign = (last.points[1][0] - last.points[0][0]).signum();
            assert_eq!(sign, if flip { -1.0 } else { 1.0 });
            // Enter here: a one-way street may not end in the open.
            assert!(tool.key(&mut ed, "Enter"));
            assert_eq!(
                ed.said.refusals.last().map(String::as_str),
                Some(ONE_WAY_ENDS)
            );
            tap(&mut tool, &mut ed, 376.0, 160.0);
            let r = ed.draft.roads.last().unwrap();
            assert_eq!(r.ends, [RoadEnd::Join, RoadEnd::Join]);
            assert_eq!(r.oneway, Some(if flip { -1 } else { 1 }));
            assert!(r.points[0][1] < r.points.last().unwrap()[1]);
        }
        assert!(unfinished(ONE_WAY_ENDS));
    }

    #[test]
    fn a_street_drawn_across_the_motorway_refused_live_as_draw_street_refuses_it() {
        let h = client_worldgen::road_hierarchy_fixture::road_hierarchy();
        let draft = NeighbourhoodDraft {
            name: "Junction".into(),
            width: h.width,
            depth: h.depth,
            slots: vec![],
            roads: h.roads.clone(),
            greens: vec![],
            households: vec![],
            ..town(30.0, None)
        };
        let draft = NeighbourhoodDraft {
            open: None,
            ..draft
        };
        let pts: Vec<Pt> = vec![[250.0, 92.0], [250.0, 260.0]];
        assert_eq!(
            live(&draft, &pts, opts(RoadKind::Street)).why.as_deref(),
            Some(CROSS_MOTORWAY)
        );
        assert_eq!(
            refusal(&verdict_of(
                &draft,
                &tt(),
                &cc(),
                &pts,
                opts(RoadKind::Street),
                7.0
            ))
            .as_deref(),
            Some(CROSS_MOTORWAY)
        );
        assert!(start_at(&draft, [250.0, 202.0], RoadKind::Street).is_none());
    }
}
