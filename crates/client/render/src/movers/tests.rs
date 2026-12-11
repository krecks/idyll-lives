//! The traffic lights' draws.

use super::*;
use std::cell::Cell;
use std::rc::Rc;

/// Two heads, the first showing `first` (the sim's state), the second red.
fn snapshot(layout: &SnapshotLayout, first: f64) -> Vec<f32> {
    let f = layout.light.as_ref().unwrap();
    let mut snap = vec![0.0f32; layout.capacity as usize];
    snap[layout.header.light_count.unwrap() as usize] = 2.0;
    for (k, [x, z, state]) in [[10.0, 20.0, first], [30.0, 40.0, f.states.red]]
        .into_iter()
        .enumerate()
    {
        let o = (layout.light_base.unwrap() + k as f64 * layout.light_stride.unwrap()) as usize;
        for (at, v) in [
            (f.shown, 1.0),
            (f.x, x),
            (f.z, z),
            (f.yaw, 0.0),
            (f.state, state),
        ] {
            snap[o + at as usize] = v as f32;
        }
    }
    snap
}

#[test]
fn a_lamp_changing_lights_the_glow_where_its_pole_stands_not_looking_the_ground_up_again() {
    let layout = sim_layout();
    let states = layout.light.as_ref().unwrap().states.clone();
    let mut signals = Signals::new();
    // (The model as `load` builds it: no far version, no pedestrians' head.)
    signals.set_model(false, false);
    let looks = Rc::new(Cell::new(0));
    let l = looks.clone();
    signals.set_ground(Some(Box::new(move |x, _| {
        l.set(l.get() + 1);
        x / 10.0
    })));
    assert!(signals.update(&snapshot(&layout, states.green), &layout, false));
    assert_eq!(looks.get(), 2);
    looks.set(0);
    assert!(signals.update(&snapshot(&layout, states.amber), &layout, false));
    assert_eq!(looks.get(), 0);
    // The first head's amber glow where its pole stands, on the ground there (1 m up at x 10).
    let d = &signals.draws;
    assert_eq!(
        d.glows[usize::from(client_scene::street::signals::AMBER)],
        vec![d.near[0]]
    );
    assert!((d.near[0][13] - 1.0).abs() < 1e-6);
}

// ---- right-hand traffic ----
// Traffic keeps to the right as the game shows it (German rules), pinned end to end with sim-core's
// `travel_hierarchy::traffic_keeps_to_the_right_as_the_game_draws_it`: the simulation's one right (`cars::right_of`)
// taken through the game's own camera to the screen. Game space is drawn as it is (no world root's mirror to go
// through: `camera/game.rs`).

mod right_hand {
    use client_base::lens::Lens;
    use client_base::protocol_town::RoadPlan;
    use client_scene::camera::game::GameCamera;
    use client_scene::cars::{CARS, car_door};
    use client_scene::roads::markings::lane_layout;
    use client_scene::roads::motorway::inside_of;

    /// sim-core's `LANE` (crate-private: read from its source).
    fn lane() -> f64 {
        let src = include_str!("../../../../sim-core/src/cars/mod.rs");
        let at = src.find("const LANE: f32 = ").expect("LANE in cars/mod.rs")
            + "const LANE: f32 = ".len();
        src[at..src[at..].find(';').unwrap() + at].parse().unwrap()
    }

    fn right(d: [f64; 2]) -> [f64; 2] {
        sim_core::cars::right_of([d[0] as f32, d[1] as f32]).map(f64::from)
    }

    /// The game's view: a 1920 × 1080 picture through the game's camera.
    fn camera() -> GameCamera {
        GameCamera::new(Lens {
            fov: std::f64::consts::FRAC_PI_4,
            near: 0.1,
            far: 1000.0,
            near_share: 0.0,
        })
    }

    fn screen_x(c: &GameCamera, x: f64, z: f64) -> f64 {
        c.project(x, 0.0, z, 1920.0, 1080.0).expect("in view")[0]
    }

    // A car at the origin going +x (the sim's yaw a quarter turn: forward (sin, cos)).
    const YAW: f64 = std::f64::consts::FRAC_PI_2;
    fn forward() -> [f64; 2] {
        [YAW.sin(), YAW.cos()]
    }

    /// The camera 20 m behind the car (`behind` 1) or in front of it (-1), looking at it.
    fn look(c: &mut GameCamera, behind: f64) {
        let f = forward();
        c.set_pose(
            (-f[1] * behind).atan2(-f[0] * behind),
            1.1,
            20.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        );
    }

    #[test]
    fn the_sims_right_of_going_x_is_minus_z() {
        let r = right(forward());
        assert!(r[0].abs() < 1e-9 && (r[1] + 1.0).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn seen_from_behind_a_car_keeps_to_the_right_half_of_the_road_from_in_front_to_the_left() {
        let (r, l) = (right(forward()), lane());
        let mut c = camera();
        look(&mut c, 1.0);
        assert!(screen_x(&c, r[0] * l, r[1] * l) > 960.0 + 10.0);
        assert!(screen_x(&c, -r[0] * l, -r[1] * l) < 960.0 - 10.0);
        look(&mut c, -1.0);
        assert!(screen_x(&c, r[0] * l, r[1] * l) < 960.0 - 10.0);
    }

    #[test]
    fn the_driver_sits_on_the_cars_left_door_0_on_the_left_half_of_the_picture_from_behind() {
        let mut c = camera();
        look(&mut c, 1.0);
        let body = &CARS[0];
        for d in [0, 1] {
            // (A door's side across the car, +x as the car is made; turned by its yaw, +x is (cos, -sin).)
            let s = car_door(body, d).side * (body.wid / 2.0);
            let at = screen_x(&c, YAW.cos() * s, -YAW.sin() * s);
            if d == 0 {
                assert!(at < 960.0 - 10.0, "{at}");
            } else {
                assert!(at > 960.0 + 10.0, "{at}");
            }
        }
    }

    #[test]
    fn an_avenues_lanes_and_a_motorways_pair_on_the_sides_the_sim_drives_them() {
        let road = |z: f64, width: f64, kind: &str, oneway: Option<i8>| -> RoadPlan {
            let points: Vec<[f64; 2]> = (0..=100).map(|k| [f64::from(k), z]).collect();
            serde_json::from_value(serde_json::json!({ "points": points, "width": width, "ends": ["out", "out"], "kind": kind, "oneway": oneway })).unwrap()
        };
        let avenue = road(0.0, 14.0, "avenue", None);
        let lay = lane_layout(&[avenue], 0).unwrap();
        let mut c = camera();
        look(&mut c, 1.0);
        for l in &lay.lanes {
            let at = screen_x(&c, 0.0, -l.off);
            // (Going along its points, +x, as the car: on the right; the other way, on the left.)
            if l.way == 1 {
                assert!(at > 960.0 + 10.0);
            } else {
                assert!(at < 960.0 - 10.0);
            }
        }
        // (Two carriageways along +x: going +x at z = 0, its pair going -x at z = 9, on its left.)
        let roads = [
            road(0.0, 9.0, "motorway", Some(1)),
            road(9.0, 9.0, "motorway", Some(-1)),
        ];
        // (Its inside, towards the pair: -1, the other side from (t.z, -t.x), +z.)
        assert_eq!(inside_of(&roads, 0), -1);
        assert!(screen_x(&c, 0.0, 9.0) < 960.0 - 10.0);
    }
}

#[test]
fn a_car_standing_on_new_games_stage_is_drawn_where_laid_and_the_simulations_on_its_lot_is_not() {
    let layout = sim_layout();
    let f = layout.car.clone().unwrap();
    // The simulation's one car, row 0, parked at (10, 20).
    let mut snap = vec![0.0f32; layout.capacity as usize];
    snap[layout.header.car_count.unwrap() as usize] = 1.0;
    let o = car_row_at(&layout, 0).unwrap();
    for (at, v) in [(f.shown, 1.0), (f.x, 10.0), (f.z, 20.0)] {
        snap[o + at as usize] = v as f32;
    }
    let car = |x: f64| CarInfo {
        body: 1.0,
        paint: 2.0,
        age: None,
        x,
        z: 20.0,
        yaw: 0.0,
    };
    let mut poses = CarPoses::default();
    poses.build(&[car(10.0)]);
    poses.set_view(None, 10.0, 20.0);
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    assert!(poses.cars[0].near);
    // Its lot laid otherwise: its own car stands in the drive, the simulation's is not drawn.
    poses.stand(&[car(14.0), car(FAR * 2.0)], vec![0]);
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    let near: Vec<(usize, bool, f64)> = poses.cars.iter().map(|c| (c.row, c.near, c.x)).collect();
    assert_eq!(
        near,
        [
            (0, false, 10.0),
            (STANDING, true, 14.0),
            (STANDING, false, FAR * 2.0)
        ]
    );
    // Laid as the simulation has it again: none standing, its own shown.
    poses.stand(&[], Vec::new());
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    assert_eq!(poses.cars.len(), 1);
    assert!(poses.cars[0].near);
}

#[test]
fn a_car_on_the_ground_dug_away_over_the_basement_is_drawn_neither_near_nor_in_the_town_view() {
    let layout = sim_layout();
    let f = layout.car.clone().unwrap();
    // The simulation's one car, row 0, parked in the drive at (10, 20); one more standing on the stage at (30, 20).
    let mut snap = vec![0.0f32; layout.capacity as usize];
    snap[layout.header.car_count.unwrap() as usize] = 1.0;
    let o = car_row_at(&layout, 0).unwrap();
    for (at, v) in [(f.shown, 1.0), (f.x, 10.0), (f.z, 20.0)] {
        snap[o + at as usize] = v as f32;
    }
    let car = |x: f64| CarInfo {
        body: 1.0,
        paint: 2.0,
        age: None,
        x,
        z: 20.0,
        yaw: 0.0,
    };
    let mut poses = CarPoses::default();
    poses.build(&[car(10.0)]);
    poses.stand(&[car(30.0)], Vec::new());
    poses.set_view(None, 10.0, 20.0);
    let drawn = |p: &CarPoses| p.cars.iter().map(|c| (c.shown, c.near)).collect::<Vec<_>>();
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    assert_eq!(drawn(&poses), [(1, true), (1, true)]);
    // The basement in view: the ground over both dug away, neither drawn (not left to the town view either).
    poses.hidden = Some([0.0, 0.0, 40.0, 40.0]);
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    assert_eq!(drawn(&poses), [(0, false), (0, false)]);
    // The ground storey in view again.
    poses.hidden = None;
    poses.pose(&snap, &snap, &layout, 1.0, 1.0, 0.0);
    assert_eq!(drawn(&poses), [(1, true), (1, true)]);
}

/// A car door shut sits at its hinge on the car's side; opened, its rear edge swings out from the side, the hinge
/// staying put, on either side.
#[test]
fn a_car_door_swings_its_rear_edge_out_about_its_hinge() {
    let body = &CARS[0];
    let at = |m: &[f64; 16], p: [f64; 3]| {
        [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
    };
    for d in 0..DOORS {
        let door = client_scene::cars::car_door(body, d);
        let shut = door_matrix(body, d, 62.0, 0.0);
        let open = door_matrix(body, d, 62.0, 1.0);
        let hinge = at(&shut, [0.0; 3]);
        assert_eq!(hinge, [door.side * body.wid / 2.0, 0.0, door.hinge]);
        assert_eq!(at(&open, [0.0; 3]), hinge);
        // (Half a metre back from the hinge, along the shut door.)
        let rear_shut = at(&shut, [0.0, 0.0, -0.5]);
        let rear_open = at(&open, [0.0, 0.0, -0.5]);
        assert!((rear_shut[0] - hinge[0]).abs() < 1e-9, "{rear_shut:?}");
        assert!(
            door.side * (rear_open[0] - hinge[0]) > 0.4,
            "door {d}: {rear_open:?}"
        );
    }
}

/// The snapshot's layout as sim-core writes it, from its own constants (`snapshot.rs` `layout_json`): the header, the
/// cars with their trails and the signal heads. A layout that moves fails there rather than reading the wrong floats.
pub fn sim_layout() -> client_base::snapshot_layout::SnapshotLayout {
    use sim_core::snapshot as s;
    let json = serde_json::json!({
        "capacity": s::CAPACITY, "headerLen": s::HEADER_LEN, "simStride": s::SIM_STRIDE, "maxSims": sim_core::world::MAX_SIMS,
        "maxStaff": sim_core::staff::MAX_STAFF,
        "header": { "tick": 0, "day": 1, "minute": 2, "speed": 3, "simCount": 4, "structureVersion": 5, "carCount": s::header::CAR_COUNT, "lightCount": s::header::LIGHT_COUNT },
        "carBase": s::CAR_BASE, "carStride": s::CAR_STRIDE,
        "car": { "shown": s::car::SHOWN, "x": s::car::X, "z": s::car::Z, "yaw": s::car::YAW, "doors": s::car::DOORS, "kind": s::car::KIND, "kinds": { "household": s::car::HOUSEHOLD, "taxi": s::car::TAXI }, "trail": s::car::TRAIL, "trailLen": s::car::TRAIL_LEN },
        "trailBase": s::TRAIL_BASE, "trailStride": s::TRAIL_STRIDE,
        "trail": { "t": s::trail::T, "x": s::trail::X, "z": s::trail::Z, "yaw": s::trail::YAW },
        "lightBase": s::LIGHT_BASE, "lightStride": s::LIGHT_STRIDE, "maxLights": s::MAX_LIGHTS,
        "light": { "shown": s::light::SHOWN, "x": s::light::X, "z": s::light::Z, "yaw": s::light::YAW, "state": s::light::STATE, "states": { "red": s::light::RED, "amber": s::light::AMBER, "green": s::light::GREEN, "walk": s::light::WALK } },
    });
    serde_json::from_value(json).expect("the layout reads")
}
