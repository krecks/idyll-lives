//! `menuScene.ts` has no tests: its shots, keys, tags and picks, held to its code's values on a small hand-made town.

use super::*;
use client_base::protocol_town::default_landscape;
use serde_json::json;

const SCREEN: (f64, f64) = (1600.0, 900.0);

fn plot(
    id: usize,
    x: f64,
    z: f64,
    w: f64,
    d: f64,
    entry: Option<[f64; 2]>,
    house: bool,
) -> PlotInfo {
    serde_json::from_value(json!({
        "id": id, "name": format!("lot {id}"), "x": x, "z": z, "w": w, "d": d, "public": false,
        "entry": entry, "house": house.then_some([x + 2.0, z + 2.0, x + w - 2.0, z + d - 2.0]),
    }))
    .expect("a plot")
}

/// Three lots in the main town (an area 0 at 0..100 x 0..100), one in a village far off, a street along z = 50.
fn town() -> (Vec<PlotInfo>, WorldMeta) {
    let plots = vec![
        plot(0, 10.0, 20.0, 20.0, 40.0, Some([20.0, 60.0]), true),
        plot(1, 40.0, 10.0, 20.0, 30.0, None, false),
        plot(2, 70.0, 60.0, 20.0, 30.0, Some([80.0, 55.0]), true),
        plot(3, 400.0, 400.0, 20.0, 20.0, None, true),
    ];
    let meta = serde_json::from_value(json!({
        "areas": [
            { "name": "Main", "kind": "hamlet", "x": 0, "z": 0, "w": 100, "d": 100 },
            { "name": "Far", "kind": "hamlet", "x": 380, "z": 380, "w": 60, "d": 60 },
        ],
        "roads": [{ "points": [[0, 50], [100, 50]], "width": 8, "ends": ["out", "out"] }],
    }))
    .expect("a meta");
    (plots, meta)
}

fn look<'a>(plots: &'a [PlotInfo], meta: &'a WorldMeta) -> TownLook<'a> {
    TownLook {
        width: 600.0,
        depth: 500.0,
        plots,
        meta: Some(meta),
    }
}

fn frame() -> ShotFrame {
    ShotFrame {
        left: 100.0,
        top: 50.0,
        right: 1500.0,
        bottom: 850.0,
    }
}

#[test]
fn the_menus_shots_frame_the_built_up_main_town() {
    let (plots, meta) = town();
    let l = look(&plots, &meta);
    let built = ViewRect {
        x: 10.0,
        z: 10.0,
        w: 80.0,
        d: 80.0,
    };
    let menu = base_shot(&Shot::Menu, &l, SCREEN, 2.4);
    assert_eq!(
        menu,
        TownShot {
            focus: built.clone(),
            frame: Some(ShotFrame {
                left: 576.0,
                top: 108.0,
                right: 1584.0,
                bottom: 864.0
            }),
            alpha: Some(0.55),
            beta: Some(1.32),
            zoom: Some(1.55),
            drift: None,
            sway: Some(0.32),
            duration: Some(2.4),
            minute: Some(MENU_MINUTE),
        }
    );
    let create = base_shot(&Shot::Create, &l, SCREEN, 2.0);
    assert_eq!(
        (create.alpha, create.beta, create.zoom, create.sway),
        (Some(0.9), Some(1.3), Some(1.8), Some(0.25))
    );
    assert_eq!(create.minute, Some(CREATE_MINUTE));
    let over = base_shot(&Shot::Overview(frame()), &l, SCREEN, 1.6);
    assert_eq!(over.focus, built);
    assert_eq!(
        (over.beta, over.zoom, over.drift, over.sway),
        (Some(0.8), Some(1.04), Some(0.0), None)
    );
    assert_eq!(over.alpha, Some(-PI / 2.0 + 0.32));
    assert_eq!(over.minute, Some(OVERVIEW_MINUTE));
    let world = base_shot(&Shot::World(frame()), &l, SCREEN, 1.6);
    assert_eq!(
        world.focus,
        ViewRect {
            x: 0.0,
            z: 0.0,
            w: 600.0,
            d: 500.0
        }
    );
    assert_eq!((world.alpha, world.beta), (Some(-PI / 2.0), Some(0.62)));
    // An area: its lots and a 16 m margin; an area the world doesn't have: the whole land.
    let far = base_shot(
        &Shot::Area {
            area: 1,
            frame: frame(),
        },
        &l,
        SCREEN,
        1.6,
    );
    assert_eq!(
        far.focus,
        ViewRect {
            x: 384.0,
            z: 384.0,
            w: 52.0,
            d: 52.0
        }
    );
    assert_eq!(far.beta, Some(0.74));
    let none = base_shot(
        &Shot::Area {
            area: 5,
            frame: frame(),
        },
        &l,
        SCREEN,
        1.6,
    );
    assert_eq!(none.focus, world.focus);
}

#[test]
fn a_lots_shot_looks_from_its_entry_side_and_mountains_lower_the_overview() {
    let (plots, mut meta) = town();
    let l = look(&plots, &meta);
    let lot = base_shot(
        &Shot::Lot {
            plot: 0,
            frame: frame(),
        },
        &l,
        SCREEN,
        1.6,
    );
    assert_eq!(
        lot.focus,
        ViewRect {
            x: 1.0,
            z: 10.0,
            w: 38.0,
            d: 60.0
        }
    );
    // (The entry straight down +z from the lot's middle: atan2(20, 0) = PI/2.)
    assert!((lot.alpha.unwrap() - (PI / 2.0 - PI * 0.12)).abs() < 1e-12);
    assert_eq!(lot.beta, Some(0.86));
    // Without an entry: as if it were on +z.
    assert!((lot_alpha(&plots[1]) - (PI / 2.0 - PI * 0.12)).abs() < 1e-12);
    let mut land = default_landscape();
    land.mountains = Some(300.0);
    meta.world = Some(
        serde_json::from_value(json!({ "kind": "mountain", "landscape": land }))
            .expect("a world look"),
    );
    let l = look(&plots, &meta);
    let over = base_shot(&Shot::Overview(frame()), &l, SCREEN, 1.6);
    assert_eq!(
        over.focus,
        ViewRect {
            x: 10.0,
            z: 10.0,
            w: 80.0,
            d: 270.0
        }
    );
    assert_eq!((over.beta, over.zoom), (Some(1.42), Some(1.0)));
    // Less motion: no sway or drift, a quarter second's glide at most.
    let calm = town_shot(&Shot::Menu, &l, SCREEN, 2.4, true);
    assert_eq!(
        (calm.sway, calm.drift, calm.duration),
        (Some(0.0), Some(0.0), Some(0.25))
    );
}

#[test]
fn a_shot_is_given_once_cut_first_and_again_when_its_town_or_screen_changes() {
    let (plots, meta) = town();
    let l = look(&plots, &meta);
    let mut scene = MenuScene::default();
    assert_eq!(
        scene.apply(&l, SCREEN, 0.0, false),
        None,
        "nothing asked for"
    );
    scene.shoot(Shot::Overview(frame()), 1.6, false);
    let (_, first) = scene
        .apply(&l, SCREEN, 1000.0, false)
        .expect("the first shot");
    assert!(first, "the first shot cuts");
    assert!(scene.settled(1000.0));
    assert_eq!(
        scene.apply(&l, SCREEN, 1100.0, false),
        None,
        "the same shot again"
    );
    scene.shoot(Shot::World(frame()), 1.6, false);
    let (t, cut) = scene
        .apply(&l, SCREEN, 2000.0, false)
        .expect("another shot");
    assert!(!cut);
    assert_eq!(t.duration, Some(1.6));
    assert!(!scene.settled(3599.0) && scene.settled(3600.0));
    assert!(
        scene.apply(&l, (1280.0, 720.0), 4000.0, false).is_some(),
        "another screen size"
    );
    // A cut is once: the same shot applied again later (a new town of another size) glides.
    scene.shoot(Shot::Menu, 0.0, true);
    assert!(scene.apply(&l, SCREEN, 5000.0, false).unwrap().1);
    let bigger = TownLook { width: 700.0, ..l };
    assert!(!scene.apply(&bigger, SCREEN, 6000.0, false).unwrap().1);
    // An area's shot is framed again when its box moves.
    scene.shoot(
        Shot::Area {
            area: 1,
            frame: frame(),
        },
        1.6,
        false,
    );
    assert!(scene.apply(&l, SCREEN, 7000.0, false).is_some());
    assert!(scene.apply(&l, SCREEN, 7100.0, false).is_none());
    let mut moved = meta.clone();
    moved.areas.as_mut().unwrap()[1].x = 390.0;
    assert!(
        scene
            .apply(&look(&plots, &moved), SCREEN, 7200.0, false)
            .is_some()
    );
    // A new town on screen: the next shot cuts.
    scene.attach(&l);
    assert!(scene.apply(&l, SCREEN, 8000.0, false).unwrap().1);
}

#[test]
fn the_menus_picture_cuts_there_and_back_or_glides_and_stays() {
    let mut scene = MenuScene::default();
    let lit = LotHighlight {
        selected: Some(2.0),
        ..no_highlight()
    };
    scene.highlight(lit.clone());
    scene.shoot(Shot::Overview(frame()), 1.6, false);
    let before = scene.begin_still(false);
    assert_eq!(scene.lit(), &no_highlight());
    assert_eq!(
        scene.wanted.as_ref().map(|w| (&w.shot, w.duration, w.cut)),
        Some((&Shot::Menu, 0.0, true))
    );
    scene.end_still(before);
    assert_eq!(scene.lit(), &lit);
    assert_eq!(
        scene.wanted.as_ref().map(|w| (&w.shot, w.cut)),
        Some((&Shot::Overview(frame()), true))
    );
    let before = scene.begin_still(true);
    assert_eq!(
        scene.wanted.as_ref().map(|w| (w.duration, w.cut)),
        Some((2.4, false))
    );
    scene.end_still(before);
    assert_eq!(
        scene.wanted.as_ref().map(|w| &w.shot),
        Some(&Shot::Menu),
        "a glide stays"
    );
    // The picture: as the screen is, at most 1920 wide.
    assert_eq!(still_size((1600.0, 900.0), 2.0), (1920, 1080));
    assert_eq!(still_size((800.0, 600.0), 1.0), (800, 600));
    assert_eq!(still_size((1280.0, 720.0), 0.0), (1280, 720));
}

#[test]
fn tags_stand_over_their_roofs_inside_the_stage_and_the_framed_town() {
    let (plots, meta) = town();
    let l = look(&plots, &meta);
    let mut scene = MenuScene::default();
    scene.shoot(Shot::Overview(frame()), 1.6, false);
    scene.apply(&l, SCREEN, 0.0, false);
    for p in 0..4 {
        scene.pin(&l, p, 0.0, true);
    }
    // A plain projection: 10 px a metre, from (100, 100) on screen; anchors' heights lift them.
    let mut project = |a: [f64; 3]| Some((100.0 + a[0] * 10.0, 100.0 + a[2] * 10.0 - a[1]));
    let placed = scene.place_tags(&l, SCREEN, &[], &mut project);
    let by = |p: usize| placed.iter().find(|t| t.plot == p).copied();
    // Lot 0's tag over its house's roof (x 20, z 40, 7.2 m up): (300, 492.8) is inside the stage and has room.
    let t0 = by(0).expect("lot 0");
    assert!(t0.shown && t0.moved && !t0.edge);
    assert!((t0.x - 300.0).abs() < 1e-9 && (t0.y - 492.8).abs() < 1e-9);
    // Lot 3 lies far outside the framed town, and off the stage: no tag (it was never shown, so not told either).
    assert!(by(3).is_none());
    // The same frame again: nothing moved.
    let again = scene.place_tags(&l, SCREEN, &[], &mut project);
    assert!(again.iter().all(|t| !t.moved));
    // Selected, lot 3 wins a tag wherever it is.
    scene.highlight(LotHighlight {
        selected: Some(3.0),
        ..no_highlight()
    });
    let won = scene.place_tags(&l, SCREEN, &[], &mut project);
    assert!(won.iter().any(|t| t.plot == 3 && t.shown));
    // Behind the camera: told hidden once.
    scene.highlight(no_highlight());
    let mut behind = |_: [f64; 3]| None;
    let gone = scene.place_tags(&l, SCREEN, &[], &mut behind);
    assert!(gone.iter().all(|t| !t.shown && t.moved));
    assert!(scene.place_tags(&l, SCREEN, &[], &mut behind).is_empty());
}

#[test]
fn what_is_under_a_point() {
    let (plots, meta) = town();
    let l = look(&plots, &meta);
    assert_eq!(plot_at(&l, 15.0, 30.0), Some(0));
    assert_eq!(
        plot_at(&l, 30.0, 30.0),
        None,
        "a lot's far edge is not in it"
    );
    assert_eq!(plot_at(&l, 5.0, 5.0), None);
    let (road, s) = road_at(&l, 30.0, 52.0).expect("on the street");
    assert_eq!(road, 0);
    assert!((s - 30.0).abs() < 1e-9);
    assert_eq!(road_at(&l, 30.0, 60.0), None, "past its sidewalk");
    let mut scene = MenuScene::default();
    assert_eq!(scene.scale(None, Some([0.0; 3])), 1.0);
    assert!((scene.scale(Some([0.0, 0.0, 0.0]), Some([8.0, 0.0, 0.0])) - 1.0).abs() < 1e-12);
    assert!((scene.scale(Some([0.0, 0.0, 0.0]), Some([4.0, 0.0, 0.0])) - 0.5).abs() < 1e-12);
    assert!(
        (scene.scale(None, None) - 0.5).abs() < 1e-12,
        "the last scale found"
    );
}
