//! `zoneTool.test.ts` (9 cases): the zone brush and the layout's edits, on the layout town (the high street out both ways,
//! Mill Lane off it, a river 30 m across, no lots, zones empty); the same cases and values.

use client_base::protocol_town::{RoadEnd, RoadKind, TownArea, TownAreaKind};
use client_base::render_types::{LandCursorTone, UseKind};
use client_worldgen::edit::Made;
use client_worldgen::edit::uses::no_use_cells;
use client_worldgen::land_masks::rle;
use client_worldgen::open_draft::OpenWorldDraft;
use client_worldgen::town_types::{Facing, LotSize, NeighbourhoodDraft, PlotSlot, SlotKind};
use client_worldgen::uses::{USE_CELL, unpack_uses, use_code, uses_for};

use super::super::layout_api::*;
use super::super::tools::{StageTool, ZONE_SIZES};
use super::super::zone_tool::ZoneTool;
use super::*;

/// The layout: the high street out both ways, Mill Lane off it, a river 30 m across, no lots, zones empty.
fn layout() -> NeighbourhoodDraft {
    let roads = vec![
        road(
            line(0.0, MAIN_Z, W, MAIN_Z),
            [RoadEnd::Out, RoadEnd::Out],
            RoadKind::Country,
            None,
            "High Street",
        ),
        road(
            line(LANE_X, MAIN_Z + 2.15, LANE_X, 160.0),
            [RoadEnd::Join, RoadEnd::Dead],
            RoadKind::Lane,
            Some(0.0),
            "Mill Lane",
        ),
    ];
    let mut water = vec![0u8; (W * D) as usize];
    for z in 200..230 {
        for x in 0..W as usize {
            water[z * W as usize + x] = 1;
        }
    }
    let draft = NeighbourhoodDraft {
        name: "Ashby".into(),
        size: None,
        width: W,
        depth: D,
        slots: vec![],
        roads,
        greens: vec![],
        households: vec![],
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
                d: 140.0,
            }],
            zones: vec![],
            water: rle(&water),
            pads: Default::default(),
            parking: vec![],
            car_parks: None,
            places: Some(vec![]),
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
    };
    let uses = uses_for(&draft);
    NeighbourhoodDraft {
        open: Some(OpenWorldDraft {
            uses: Some(uses),
            ..draft.open.clone().unwrap()
        }),
        ..draft
    }
}

fn cell_at(d: &NeighbourhoodDraft, x: f64, z: f64) -> u8 {
    let layer = d.open.as_ref().unwrap().uses.as_ref().unwrap();
    unpack_uses(layer)
        [(z / USE_CELL).floor() as usize * layer.cols as usize + (x / USE_CELL).floor() as usize]
}

fn editor(draft: NeighbourhoodDraft) -> FakeEditor {
    let mut ed = FakeEditor::new(draft);
    ed.step = EditStep::Layout;
    ed.clip_negative = true;
    ed
}

fn set(ed: &mut FakeEditor, kind: Option<UseKind>, size: f64, beside: bool) {
    ed.choices.zone.kind = kind;
    ed.choices.zone.size = size;
    ed.choices.zone.beside = beside;
}

mod brush {
    use super::*;

    #[test]
    fn a_drag_is_one_stroke_shown_as_it_goes_one_edit_taken_when_let_go() {
        let mut ed = editor(layout());
        set(&mut ed, Some(UseKind::Homes), 16.0, false);
        let mut stage = ZoneTool::new();
        assert!(stage.down(&mut ed, 60.0, 120.0));
        let mut x = 60.0;
        while x <= 140.0 {
            stage.move_(&mut ed, x, 120.0);
            x += 7.0;
        }
        assert_eq!(ed.applied, 0);
        assert!(ed.shown_uses.iter().flatten().count() > 1);
        stage.up(&mut ed);
        assert_eq!(ed.applied, 1);
        // (A stroke changes the zones alone: no land to settle under it.)
        assert!(!needs_settle(&ed.edits[0]));
        assert!(ed.shown_uses.last().unwrap().is_none());
        // (Painted all along the drag, no gaps for a quick one.)
        let mut x = 60.0;
        while x <= 140.0 {
            assert_eq!(
                cell_at(&ed.draft, x, 120.0) as f64,
                use_code(UseKind::Homes)
            );
            x += 4.0;
        }
        assert_eq!(cell_at(&ed.draft, 60.0, 140.0), 0);
        // (The ring follows in the use's colour, as big as the brush.)
        let ring = ed.rings.last().unwrap().clone().unwrap();
        assert_eq!(
            (ring.radius, ring.tone),
            (8.0, LandCursorTone::Use(UseKind::Homes))
        );
    }

    #[test]
    fn a_stroke_dropped_right_click_esc_leaves_the_plan_as_it_was() {
        let before = layout();
        let mut ed = editor(before);
        set(&mut ed, Some(UseKind::Shops), 32.0, false);
        let was = ed.draft.clone();
        let mut stage = ZoneTool::new();
        stage.down(&mut ed, 80.0, 130.0);
        stage.move_(&mut ed, 120.0, 130.0);
        stage.cancel(&mut ed);
        stage.up(&mut ed);
        assert_eq!(ed.applied, 0);
        assert!(Arc::ptr_eq(&ed.draft, &was));
        assert!(ed.shown_uses.last().unwrap().is_none());
    }

    #[test]
    fn a_press_off_the_land_is_not_taken_a_stroke_that_changes_nothing_is_no_edit() {
        let mut ed = editor(layout());
        set(&mut ed, None, 8.0, false);
        let mut stage = ZoneTool::new();
        assert!(!stage.down(&mut ed, -5.0, 10.0));
        assert!(stage.down(&mut ed, 60.0, 130.0));
        stage.up(&mut ed);
        assert_eq!(ed.applied, 0);
    }

    #[test]
    fn erase_takes_zones_off_anywhere_and_step_the_size() {
        let mut ed = editor(layout());
        set(&mut ed, Some(UseKind::Green), 64.0, false);
        let mut stage = ZoneTool::new();
        stage.down(&mut ed, 300.0, 150.0);
        stage.up(&mut ed);
        assert_eq!(
            cell_at(&ed.draft, 300.0, 150.0) as f64,
            use_code(UseKind::Green)
        );
        ed.choices.zone.kind = None;
        ed.choices.zone.beside = true;
        stage.down(&mut ed, 300.0, 150.0);
        stage.up(&mut ed);
        assert_eq!(cell_at(&ed.draft, 300.0, 150.0), 0);
        assert_eq!(ed.applied, 2);
        assert!(stage.key(&mut ed, "["));
        assert_eq!(ed.choices.zone.size, 32.0);
        stage.key(&mut ed, "]");
        stage.key(&mut ed, "]");
        assert_eq!(ed.choices.zone.size, 64.0);
        assert_eq!(ZONE_SIZES, [8.0, 16.0, 32.0, 64.0]);
    }

    #[test]
    fn beside_streets_only_paints_within_40_m_of_a_road_and_no_further() {
        let mut ed = editor(layout());
        set(&mut ed, Some(UseKind::Homes), 64.0, true);
        let mut stage = ZoneTool::new();
        // (East of Mill Lane's end, from the high street's kerb down past the reach.)
        stage.down(&mut ed, 300.0, MAIN_Z + 20.0);
        let mut z = MAIN_Z + 20.0;
        while z <= MAIN_Z + 90.0 {
            stage.move_(&mut ed, 300.0, z);
            z += 5.0;
        }
        stage.up(&mut ed);
        let d = road_reach(&ed.draft);
        let codes = unpack_uses(ed.draft.open.as_ref().unwrap().uses.as_ref().unwrap());
        let mut near = 0;
        for k in 0..codes.len() {
            if codes[k] == 0 {
                continue;
            }
            assert!(d[k] as f64 <= BESIDE_STREETS, "cell {k}: {}", d[k]);
            near += 1;
        }
        assert!(near > 20);
        assert_eq!(
            cell_at(&ed.draft, 300.0, MAIN_Z + 20.0) as f64,
            use_code(UseKind::Homes)
        );
        assert_eq!(cell_at(&ed.draft, 300.0, MAIN_Z + 80.0), 0);
    }
}

mod layout_edits {
    use super::*;

    #[test]
    fn a_stroke_never_zones_the_water_its_shore_a_road_or_off_the_world_the_summarys_line() {
        let mut ed = editor(layout());
        set(&mut ed, Some(UseKind::Rows), 64.0, false);
        let mut stage = ZoneTool::new();
        stage.down(&mut ed, 10.0, 10.0);
        let mut z = 10.0;
        while z <= D + 30.0 {
            let xs = if ((z / 30.0) as i64) % 2 != 0 {
                [W + 30.0, 10.0]
            } else {
                [10.0, W + 30.0]
            };
            for x in xs {
                stage.move_(&mut ed, x, z);
            }
            z += 30.0;
        }
        stage.up(&mut ed);
        let codes = unpack_uses(ed.draft.open.as_ref().unwrap().uses.as_ref().unwrap());
        let none = no_use_cells(&ed.draft);
        let mut zoned = 0;
        for k in 0..codes.len() {
            if codes[k] == 0 {
                continue;
            }
            zoned += 1;
            assert_eq!(none[k], 0);
        }
        assert!(zoned > 1000);
        assert_eq!(
            summary_line(&client_worldgen::proposal::UsesSummary {
                homes: 84.0,
                shops: 12.0,
                parks: 3.0,
                public: 5.0
            }),
            "Homes ≈ 84 · Shops ≈ 12 · Parks 3 · Public 5"
        );
    }

    #[test]
    fn a_street_drawn_across_zones_the_overlay_draws_none_under_it_the_zones_kept_beside_it() {
        let e = paint_uses(
            &layout(),
            &[UseStamp {
                x: 120.0,
                z: 140.0,
                size: 32.0,
            }],
            Some(UseKind::Homes),
            None,
        )
        .unwrap();
        let zoned = e.draft;
        assert_eq!(
            shown_uses(&zoned),
            zoned.open.as_ref().unwrap().uses.clone()
        );
        // (A street across the zone, as a drawn one leaves it: the cells under it still painted.)
        let mut crossed = zoned.clone();
        crossed.roads.push(road(
            line(100.0, 140.0, 140.0, 140.0),
            [RoadEnd::Dead, RoadEnd::Dead],
            RoadKind::Street,
            Some(0.0),
            "New Street",
        ));
        assert_eq!(
            cell_at(&crossed, 120.0, 140.0) as f64,
            use_code(UseKind::Homes)
        );
        let drawn = shown_uses(&crossed).unwrap();
        let shown_at = |x: f64, z: f64| {
            unpack_uses(&drawn)[(z / USE_CELL).floor() as usize * drawn.cols as usize
                + (x / USE_CELL).floor() as usize]
        };
        assert_eq!(shown_at(120.0, 140.0), 0);
        assert_eq!(shown_at(120.0, 130.0) as f64, use_code(UseKind::Homes));
        assert_eq!(shown_at(120.0, 150.0) as f64, use_code(UseKind::Homes));
        let mut none = crossed.clone();
        none.open.as_mut().unwrap().uses = None;
        assert_eq!(shown_uses(&none), None);
    }

    #[test]
    fn clear_zones_takes_every_zone_clear_all_leaves_bare_land_and_the_main_town() {
        let painted = paint_uses(
            &layout(),
            &[UseStamp {
                x: 100.0,
                z: 130.0,
                size: 60.0,
            }],
            Some(UseKind::Shops),
            None,
        )
        .unwrap();
        let zones = clear_zones(&painted.draft).unwrap();
        assert!(
            unpack_uses(zones.draft.open.as_ref().unwrap().uses.as_ref().unwrap())
                .iter()
                .all(|c| *c == 0)
        );
        let all = clear_all(&painted.draft).unwrap();
        assert!(all.draft.roads.is_empty());
        assert!(all.draft.slots.is_empty());
        assert_eq!(
            all.draft
                .open
                .as_ref()
                .unwrap()
                .areas
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Ashby"]
        );
        assert!(
            unpack_uses(all.draft.open.as_ref().unwrap().uses.as_ref().unwrap())
                .iter()
                .all(|c| *c == 0)
        );
    }

    #[test]
    fn the_village_tools_village_in_step_2_its_lots_go_painted_as_the_zones_they_stood_for() {
        let draft = layout();
        let lot = |index: usize, x: f64, kind: SlotKind, area: f64| PlotSlot {
            index: index as f64,
            kind,
            area: Some(area),
            template: "h".into(),
            name: format!("{index}"),
            x,
            z: 300.0,
            facing: Facing::North,
            lot: Some(LotSize::Medium),
            w: Some(14.0),
            d: Some(18.0),
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        };
        let mut open = draft.open.clone().unwrap();
        open.areas.push(TownArea {
            name: "Brook".into(),
            kind: TownAreaKind::Hamlet,
            x: 240.0,
            z: 280.0,
            w: 80.0,
            d: 60.0,
        });
        let placed = Made::of(
            NeighbourhoodDraft {
                slots: vec![
                    lot(0, 250.0, SlotKind::House, 1.0),
                    lot(1, 280.0, SlotKind::Shop, 1.0),
                ],
                open: Some(open),
                ..draft.clone()
            },
            vec![],
        );
        let zoned = village_as_layout(&draft, Ok(placed), &tt()).unwrap();
        assert!(zoned.draft.slots.is_empty());
        assert_eq!(zoned.draft.open.as_ref().unwrap().areas.len(), 2);
        assert_eq!(
            cell_at(&zoned.draft, 256.0, 308.0) as f64,
            use_code(UseKind::Homes)
        );
        assert_eq!(
            cell_at(&zoned.draft, 286.0, 308.0) as f64,
            use_code(UseKind::Shops)
        );
    }
}
