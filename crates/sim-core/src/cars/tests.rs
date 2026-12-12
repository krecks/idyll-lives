use super::*;

/// A lane that goes a step past a road's end and back before it turns off (where one road's end
/// meets another) keeps the points it came up by: rounding the corner takes out only those
/// about it. (A work taxi's lane in Applewold, seed base 19: its corner's way in was the step
/// back, and the 130 m of road before it went, the taxi driving straight across the grass.)
/// Each seat's own door is the first it tries, a taxi's seats (1 to 4) too.
#[test]
fn a_seats_own_door_is_tried_first() {
    for seat in 0..=4 {
        assert_eq!(motion::DOOR_ORDER[seat.min(3)][0], own_door(seat));
    }
}

#[test]
fn a_corner_after_a_step_back_keeps_the_road_before_it() {
    let lane: Vec<[f32; 2]> = vec![
        [497.8137, 250.62184],
        [497.54294, 253.87134],
        [497.3321, 257.02386],
        [497.16132, 260.057],
        [496.99088, 263.9974],
        [496.8605, 267.95804],
        [496.76022, 271.9087],
        [496.70004, 275.87933],
        [496.67, 279.84],
        [496.68005, 283.81058],
        [496.73013, 287.7659],
        [496.81033, 291.7365],
        [496.92065, 295.70712],
        [497.07108, 299.6677],
        [497.26132, 303.62296],
        [497.48193, 307.5835],
        [497.74265, 311.53442],
        [498.03302, 315.4797],
        [498.36392, 319.42072],
        [498.73563, 323.38858],
        [499.08685, 326.48978],
        [499.4788, 329.6956],
        [499.92017, 332.97583],
        [500.40112, 336.3224],
        [500.92294, 339.71445],
        [501.46356, 343.12817],
        [502.02515, 346.5478],
        [502.60544, 349.93933],
        [503.1968, 353.297],
        [503.7874, 356.59033],
        [504.37732, 359.80997],
        [504.94775, 362.9223],
        [505.50842, 365.92575],
        [506.22787, 369.70285],
        [506.879, 373.18875],
        [507.59717, 377.03912],
        [508.2756, 380.8303],
        [508.36566, 381.36075],
        [510.51163, 381.43753],
        [509.77502, 378.2679],
        [507.91922, 377.908],
        [504.92474, 379.23447],
        [501.34598, 380.8985],
        [499.398, 381.86713],
        [497.2816, 381.88196],
        [498.27985, 382.7819],
        [498.2299, 379.45593],
        [498.17975, 376.0669],
        [498.09973, 372.6471],
        [498.01965, 369.19263],
        [497.91953, 365.71832],
        [497.8094, 362.2338],
        [497.6894, 358.7538],
        [497.55923, 355.2793],
        [497.4192, 351.8189],
        [497.279, 348.38397],
        [497.12897, 344.98358],
        [496.97894, 341.62277],
        [496.82867, 338.31708],
        [496.66885, 335.0712],
        [496.50854, 331.89508],
        [496.35873, 328.79837],
        [496.1586, 324.8062],
        [495.9585, 320.98364],
        [495.76865, 317.3664],
        [495.59875, 313.96884],
        [495.39883, 310.06036],
        [495.2389, 306.5716],
        [495.08926, 303.00076],
        [495.0692, 302.46964],
    ];
    let out = round_corners(&lane);
    let gap = out
        .windows(2)
        .map(|w| crate::travel::dist(w[0], w[1]))
        .fold(0.0f32, f32::max);
    assert!(gap < 8.0, "a step of {gap} m");
}

/// A body standing on the outside of a bend to the left reaches past the lane by the chord's
/// sagitta (len² / 8R); on a straight, or on the inside of a bend to the right, by none.
#[test]
fn bend_out_is_the_sagitta_on_the_outside_of_a_left_bend() {
    let (r, len) = (40.0f32, 4.7f32);
    // An arc round (0, 0) of radius `r`, a point every degree; `turn` +1 bends to the left of
    // the way it runs (forward (sin, cos), right (cos, -sin): `right_of`).
    let arc = |turn: f32| -> Vec<[f32; 2]> {
        (0..=40)
            .map(|k| {
                let a = (k as f32).to_radians();
                [r * a.cos() * turn, r * a.sin()]
            })
            .collect()
    };
    let want = len * len / (8.0 * r);
    let left = bend_out(&arc(1.0), 20, len);
    assert!((left - want).abs() < 0.01, "{left} against {want}");
    assert_eq!(bend_out(&arc(-1.0), 20, len), 0.0);
    let straight: Vec<[f32; 2]> = (0..20).map(|k| [0.0, k as f32]).collect();
    assert!(bend_out(&straight, 10, len) < 1e-5);
}
use crate::clock;

const CONTENT: &str = r#"{
        "needs":[{"id":"hunger","label":"Hunger","decayPerHour":0.02}],
        "objects":[{"id":"chair","name":"Chair","interactions":[{"id":"sit","label":"Sit","minutes":30,"tags":["lounge"]}]}],
        "careers":[{"id":"office","label":"Office","workEffects":{"hunger":-0.2},"levels":[
            {"title":"Intern","pay":100,"start":9,"hours":4,"days":[0,1,2,3,4,5,6]}]}],
        "economy":{"startingFunds":500}}"#;

/// A house on a street running along x (its middle at z = 9.5), the exits at both ends; the
/// car parked beside the house facing the street. Two grown-ups at the same office.
const TOWN: &str = r#"{"width":60,"depth":14,"exits":[[0.5,9.5],[59.5,9.5]],
        "plots":[{"name":"Home","x":20,"z":0,"w":20,"d":8,"entry":[25.5,7.5]}],
        "households":[{"name":"Ones","plot":0}],
        "sims":[{"name":"Ada","household":0,"job":{"career":"office"},"x":25.5,"z":3.5},
                {"name":"Bo","household":0,"job":{"career":"office"},"x":26.5,"z":3.5}],
        "cars":[{"plot":0,"x":34.0,"z":3.0,"yaw":0.0,"street":9.5,"len":4.4,"wid":1.8,"body":1,"paint":2}]}"#;

fn until(w: &mut World, day: u32, hour: f32) {
    let target = clock::tick_at(day, hour * 60.0).unwrap();
    while w.tick < target {
        w.tick_once();
    }
}

/// Ada's house with her car, and Cy's next door without one: both at the same office.
fn neighbours(bond: &str) -> World {
    let content = CONTENT.replace(
        r#""economy""#,
        r#""bondPresets":{"friends":{"friendship":60},"strangers":{"friendship":0}},"economy""#,
    );
    let town = format!(
        r#"{{"width":60,"depth":14,"exits":[[0.5,9.5],[59.5,9.5]],
            "plots":[{{"name":"Home","x":20,"z":0,"w":20,"d":8,"entry":[25.5,7.5]}},
                     {{"name":"Next","x":40,"z":0,"w":16,"d":8,"entry":[45.5,7.5]}}],
            "households":[{{"name":"Ones","plot":0}},{{"name":"Twos","plot":1}}],
            "sims":[{{"name":"Ada","household":0,"job":{{"career":"office"}},"x":25.5,"z":3.5}},
                    {{"name":"Cy","household":1,"job":{{"career":"office"}},"x":45.5,"z":3.5}}],
            "relationships":[{{"a":0,"b":1,"preset":"{bond}"}}],
            "cars":[{{"plot":0,"x":34.0,"z":3.0,"yaw":0.0,"street":9.5,"len":4.4,"wid":1.8,"body":1,"paint":2}}]}}"#
    );
    World::from_json(&content, &town, 1).unwrap()
}

#[test]
fn a_friend_next_door_gets_a_lift_to_work_and_back() {
    let mut w = neighbours("friends");
    w.autonomy = false;
    until(&mut w, 2, 10.0);
    let mut aboard = w.cars[0].aboard.clone();
    aboard.sort();
    assert_eq!(aboard, vec![0, 1], "Cy went in Ada's car");
    assert!(w.sims.iter().all(|s| s.away_until.is_some()));
    until(&mut w, 2, 15.0);
    assert_eq!(w.cars[0].state, CarState::Parked, "home again");
    let (x, z) = w.sims[1].tile();
    assert_eq!(w.plot_at(x, z), Some(1), "Cy walked home from next door");
    assert!(w.sims[1].away_until.is_none());
}

#[test]
fn a_neighbour_who_is_no_friend_walks() {
    let mut w = neighbours("strangers");
    w.autonomy = false;
    until(&mut w, 2, 10.0);
    assert_eq!(w.cars[0].aboard, vec![0], "only Ada in her car");
    assert!(w.sims[1].away_until.is_some(), "Cy got to work on foot");
}

#[test]
fn owners_drive_to_work_together_and_come_home_nose_in() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    assert_eq!(w.cars.len(), 1);
    assert_eq!(w.cars[0].owners, vec![0, 1], "the grown-ups own it");
    until(&mut w, 2, 0.0);
    let funds = w.households[0].funds;
    let mut seen = Vec::new();
    let target = clock::tick_at(2, 10.0 * 60.0).unwrap();
    while w.tick < target {
        w.tick_once();
        let s = w.cars[0].state;
        if seen.last() != Some(&s) {
            seen.push(s);
        }
    }
    assert_eq!(
        seen,
        [
            CarState::Parked,
            CarState::Boarding,
            CarState::Leaving,
            CarState::Away
        ],
        "off to work by car"
    );
    assert_eq!(w.cars[0].aboard.len(), 2, "both went in it");
    assert!(w.sims.iter().all(|s| s.away_until.is_some()));
    // (Done at the shift's end and the household's stay on after it, `life::commute::late`.)
    let late = crate::life::late(w.sims[0].household) as f32 / crate::TICKS_PER_MINUTE as f32;
    until(&mut w, 2, 13.0 + (late + 1.0) / 60.0);
    assert_eq!(
        w.households[0].funds,
        funds + 200,
        "a shift each, paid once"
    );
    assert!(
        homeward(&w, 0) && homeward(&w, 1),
        "waiting for the car home"
    );
    until(&mut w, 2, 14.0);
    assert_eq!(w.cars[0].state, CarState::Parked, "home again");
    assert!(
        (w.cars[0].yaw.abs() - std::f32::consts::PI).abs() < 1e-3,
        "nose in"
    );
    assert!(w.sims.iter().all(|s| s.away_until.is_none()));
    assert_eq!(w.households[0].funds, funds + 200);
    until(&mut w, 2, 14.5);
    for s in &w.sims {
        assert_eq!(
            w.plot_at(s.tile().0, s.tile().1),
            Some(0),
            "{} walked in from the car",
            s.name
        );
    }
}

/// The driver leaves town while out at work and a newcomer takes their slot at once: the car
/// still comes home (it waited for the newcomer to be done at work, away for good).
#[test]
fn a_car_whose_driver_left_town_comes_home_after_a_newcomer_takes_the_slot() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    until(&mut w, 2, 10.0);
    assert_eq!(w.cars[0].state, CarState::Away);
    let d = w.cars[0].driver.expect("someone drove") as usize;
    // (As if they'd come by taxi: no taxi home for whoever has the slot next.)
    w.taxis.rode.push((d as u32, (0, 0)));
    w.depart(d, crate::world::GoneWhy::MovedAway);
    let spawn: crate::lot::SimSpawn =
        serde_json::from_value(serde_json::json!({"name": "Newt", "x": 25.5, "z": 3.5})).unwrap();
    assert_eq!(w.spawn_at(&spawn, true).unwrap() as usize, d);
    until(&mut w, 2, 15.0);
    assert_eq!(w.cars[0].state, CarState::Parked, "home again");
    assert!(!w.taxis.rode.iter().any(|r| r.0 == d as u32));
}

/// A slot a car on a trip still names as its driver (it goes on while in the picture) isn't given
/// to a newcomer, who would be taken for them.
#[test]
fn a_trip_drivers_slot_isnt_given_to_a_newcomer() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    w.cars[0].trip = Some(Trip {
        driver: 0,
        plot: 0,
        directed: false,
        at: [0.0, 0.0],
        yaw: 0.0,
    });
    w.depart(0, crate::world::GoneWhy::MovedAway);
    let spawn: crate::lot::SimSpawn =
        serde_json::from_value(serde_json::json!({"name": "Newt", "x": 25.5, "z": 3.5})).unwrap();
    assert_ne!(w.spawn_at(&spawn, true).unwrap(), 0);
}

/// A car loading for a driver who leaves town parks at once (those in it have gone on).
#[test]
fn a_car_loading_for_a_driver_who_leaves_parks() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    w.cars[0].state = CarState::Boarding;
    w.cars[0].driver = Some(0);
    w.cars[0].aboard = vec![1];
    w.depart(0, crate::world::GoneWhy::MovedAway);
    assert_eq!(w.cars[0].state, CarState::Parked);
    assert!(w.cars[0].aboard.is_empty());
}

#[test]
fn only_owners_drive() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    // Bo owns it but has no job; Ada may not drive it, so walks.
    w.cars[0].owners = vec![1];
    w.sims[1].job = None;
    until(&mut w, 2, 10.0);
    assert!(w.sims[0].away_until.is_some(), "at work");
    assert_eq!(w.cars[0].state, CarState::Parked, "nobody drove it");
    assert!(w.cars[0].owners == vec![1]);
}

#[test]
fn the_rest_of_the_household_rides_along() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    // Only Bo owns it: Bo drives, Ada (setting off at the same time) rides.
    w.cars[0].owners = vec![1];
    until(&mut w, 2, 10.0);
    assert_eq!(w.cars[0].state, CarState::Away);
    assert_eq!(w.cars[0].driver, Some(1));
    assert!(w.cars[0].aboard.contains(&0), "Ada went with Bo");
}

#[test]
fn a_teenager_never_drives() {
    let content = CONTENT.replace(
            r#""economy""#,
            r#""life":{"stages":[{"id":"teen","label":"Teen","from":13,"adult":false},{"id":"youngAdult","label":"Young adult","from":18,"adult":true}]},"economy""#,
        );
    let town = TOWN.replace(
        r#""name":"Ada","household":0,"#,
        r#""name":"Ada","household":0,"age":16,"#,
    );
    let mut w = World::from_json(&content, &town, 1).unwrap();
    assert_eq!(w.cars[0].owners, vec![1], "only the grown-up owns it");
    // Even listed as an owner, a sixteen-year-old with a job doesn't drive; Bo stays home.
    w.cars[0].owners = vec![0, 1];
    w.sims[0].job = Some(crate::life::Job::new(0, 0, 0));
    w.sims[1].job = None;
    until(&mut w, 2, 10.0);
    assert!(w.sims[0].away_until.is_some(), "Ada went, on foot");
    assert_eq!(w.cars[0].state, CarState::Parked);
}

#[test]
fn a_parked_car_takes_up_its_tiles() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    let tiles: Vec<usize> = w.cars[0]
        .tiles()
        .iter()
        .map(|&(x, z)| w.lot.tile_index(x, z))
        .collect();
    assert!(tiles.len() >= 6, "{tiles:?}");
    assert!(
        tiles.iter().all(|&i| w.blocked[i]),
        "nobody walks through it, nothing goes there"
    );
    assert!(
        w.place(
            0,
            34,
            3,
            0,
            Default::default(),
            Default::default(),
            0,
            0,
            None
        )
        .is_err(),
        "no chair on it"
    );
    until(&mut w, 2, 9.5);
    assert_eq!(w.cars[0].state, CarState::Away);
    assert!(tiles.iter().all(|&i| !w.blocked[i]), "free while it's out");
    until(&mut w, 2, 14.0);
    assert_eq!(w.cars[0].state, CarState::Parked);
    assert!(tiles.iter().all(|&i| w.blocked[i]), "taken again");
}

#[test]
fn they_open_its_doors_and_set_off_before_work_starts() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    until(&mut w, 2, 0.0);
    let start = clock::tick_at(2, 9.0 * 60.0).unwrap();
    let mut opened = 0u8;
    let mut getting_in = false;
    while w.tick < start {
        w.tick_once();
        opened |= w.cars[0].shown.map_or(0, |s| s.3);
        getting_in |= w.sims.iter().any(|s| {
            s.current()
                .is_some_and(|a| matches!(a.phase, Phase::Boarding { .. }))
        });
    }
    assert!(getting_in, "they stood at its doors");
    assert_eq!(opened & 1, 1, "the driver's door opened");
    assert!(opened.count_ones() >= 2, "and the rider's: {opened:b}");
    assert_eq!(w.cars[0].state, CarState::Away, "out of town before nine");
    assert!(
        !w.events
            .iter()
            .any(|e| e.kind == crate::social::EventKind::MissedWork)
    );
    // On the road, not at work yet: the shift starts at nine.
    assert!(w.sims.iter().all(|s| s.shift_from == start));
}

#[test]
fn the_car_moves_house_with_its_household() {
    let town = TOWN
            .replace(
                r#"{"name":"Home","x":20,"z":0,"w":20,"d":8,"entry":[25.5,7.5]}"#,
                r#"{"name":"Home","x":20,"z":0,"w":20,"d":8,"entry":[25.5,7.5]},{"name":"Next","x":40,"z":0,"w":20,"d":8,"entry":[45.5,7.5]}"#,
            )
            .replace(
                r#""cars":["#,
                r#""drives":[{"plot":0,"x":34.0,"z":0.55,"front":1.0,"street":9.5},{"plot":1,"x":54.0,"z":1.0,"front":1.0,"street":9.5}],"cars":["#,
            );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    w.households[0].plot = Some(1);
    w.tick_once();
    let car = &w.cars[0];
    assert_eq!(car.plot, 1, "it went along");
    assert!(
        (car.spot[0] - 54.0).abs() < 1e-3 && (car.spot[1] - (1.0 + PARK_GAP + 2.2)).abs() < 1e-3,
        "{:?}",
        car.spot
    );
    assert!(
        (car.yaw.abs() - std::f32::consts::PI).abs() < 1e-3,
        "nose in"
    );
    let old = w.lot.tile_index(34, 3);
    assert!(!w.blocked[old], "the old driveway is free");
    assert!(
        car.tiles()
            .iter()
            .all(|&(x, z)| w.blocked[w.lot.tile_index(x, z)])
    );
}

#[test]
fn a_door_with_no_room_to_open_isnt_used() {
    // The house's wall a metre from the car's left (driver's) side: facing +z, its -x side.
    let town = TOWN
        .replace(r#""x":34.0,"z":3.0"#, r#""x":33.5,"z":3.0"#)
        .replace(
            r#""sims":"#,
            r#""walls":[[28,0,32,0],[28,0,28,6],[28,6,32,6],[32,0,32,6]],"sims":"#,
        );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    let (door, _) = w.cars[0].door(&w.nav(), 0).unwrap();
    assert_eq!(door, 1, "the driver gets in on the other side");
}

#[test]
fn the_door_shuts_before_they_are_gone() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    until(&mut w, 2, 0.0);
    let start = clock::tick_at(2, 9.0 * 60.0).unwrap();
    let (mut last_open, mut gone, mut sat) = (0, None, false);
    while w.tick < start && gone.is_none() {
        w.tick_once();
        if w.cars[0].shown.is_some_and(|s| s.3 != 0) {
            last_open = w.tick;
        }
        sat |= w
            .sims
            .iter()
            .any(|s| s.away_until.is_none() && s.pose == crate::content::Pose::Sit);
        if w.sims.iter().any(|s| s.away_until.is_some()) {
            gone = Some(w.tick);
        }
    }
    assert!(sat, "sat in the car first");
    assert!(
        gone.unwrap() >= last_open + secs(0.5),
        "the door shut ({last_open}) before they went ({gone:?})"
    );
}

#[test]
fn a_car_waits_for_someone_in_its_way_who_then_steps_aside() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    w.autonomy = false;
    // Ada drives off (at work as far as anyone can tell)...
    w.cars[0].state = CarState::Leaving;
    w.cars[0].progress = 0.0;
    w.cars[0].driver = Some(0);
    w.cars[0].aboard = vec![0];
    w.sims[0].away_until = Some(w.tick + 100_000);
    // ...and Bo stands right in front of it (it faces the street), no shift of his to set off
    // for in the while (`life::early`: he'd be off a little before it).
    w.sims[1].job = None;
    w.sims[1].pos = [34.0, 6.5];
    for _ in 0..secs(1.0) {
        w.tick_once();
    }
    assert_eq!(w.cars[0].progress, 0.0, "it waits");
    for _ in 0..secs(30.0) {
        w.tick_once();
    }
    assert!(
        w.cars[0].progress > 0.0,
        "and goes once Bo has stepped aside"
    );
    assert!(
        (w.sims[1].pos[0] - 34.0).abs() > 1.0,
        "Bo stepped aside: {:?}",
        w.sims[1].pos
    );
}

#[test]
fn someone_whose_way_turns_right_in_front_of_a_waiting_car_gets_by() {
    // (As at Crown Quarter: a walk by road turned in a junction's box right in front of the
    // nose of a car waiting there, a while already, for others before them. At each step on
    // into the ground in front of it, it stepped them back out of it to the middle of the
    // tile beside, where it doesn't wait for them but they're still in its way, so on they
    // step into it again: they never got round, and it never went on.) They walk on round the
    // turn and out of its way, and it goes after. With the car a cm further out each time:
    // just where it stands decides which tiles round it it doesn't wait for them at.
    let mut held = Vec::new();
    for k in 0..=30 {
        let z = 3.4 + k as f32 * 0.01;
        let town = TOWN.replace(r#""z":3.0,"yaw""#, &format!(r#""z":{z},"yaw""#));
        let mut w = World::from_json(CONTENT, &town, 1).unwrap();
        w.autonomy = false;
        w.cars[0].state = CarState::Leaving;
        w.cars[0].progress = 0.0;
        w.cars[0].driver = Some(0);
        w.cars[0].aboard = vec![0];
        w.sims[0].away_until = Some(w.tick + 100_000);
        // (No shift of Bo's to set off for in the while: his way there ends where it's told.)
        w.sims[1].job = None;
        // Bo, just in front of it, on his way along the front of the house...
        w.sims[1].pos = [34.5, 8.5];
        let _ = w.apply(crate::Command::MoveTo {
            sim: 1,
            x: 40.5,
            z: 8.5,
        });
        // (It has waited a while already, for others before them.)
        w.cars[0].waited = PASS_TICKS + 5;
        w.tick_once();
        // ...by the ground right in front of its nose, where his way turns.
        let Some(Phase::Routing { waypoints, next }) =
            w.sims[1].current.as_mut().map(|a| &mut a.phase)
        else {
            panic!("Bo isn't on his way");
        };
        *waypoints = vec![[34.0, 7.6], [40.5, 8.5]];
        *next = 0;
        let mut by = None;
        for t in 0..secs(20.0) {
            w.tick_once();
            if by.is_none() && w.sims[1].pos[0] > 40.0 {
                by = Some(t);
            }
        }
        if !by.is_some_and(|t| t < secs(10.0)) || w.cars[0].progress < secs(1.0) as f32 {
            held.push((z, by, w.sims[1].pos, w.cars[0].progress));
        }
    }
    assert!(
        held.is_empty(),
        "Bo never got round in front of the car, nor it on (its z, when he got by, where he \
             is, its progress): {held:?}"
    );
}

#[test]
fn nobody_walks_into_a_car_driving_by() {
    let mut c = car([10.0, 10.0], 0.0, 20.0);
    c.shown = Some(([10.0, 10.0], 0.0, true, 0));
    let cars = [c];
    let on_foot = Body::WALKER;
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [12.0, 10.0], [11.0, 10.0]),
        Some(0),
        "into its side"
    );
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [10.8, 10.0], [11.5, 10.0]),
        None,
        "out of its way"
    );
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [14.0, 10.0], [13.5, 10.0]),
        None,
        "well clear"
    );
    // (A bike's front wheel well in front of its rider.)
    let bike = Body {
        ahead: 1.2,
        behind: 0.6,
        side: 0.3,
        yaw: 0.0,
    };
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [12.4, 10.0], [12.0, 10.0]),
        None,
        "on foot, still clear"
    );
    assert_eq!(
        in_the_way(&cars, u32::MAX, bike, [12.4, 10.0], [12.0, 10.0]),
        Some(0),
        "but not on a bike"
    );
    // Nor into the ground just in front of it (it faces +z, its front at z = 12.2): stopped
    // there, they'd hold it up. Out of there is fine.
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [10.0, 15.5], [10.0, 14.0]),
        Some(0),
        "in front of it"
    );
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [10.0, 13.5], [10.0, 14.0]),
        None,
        "out from in front of it"
    );
}

#[test]
fn one_holding_up_a_car_goes_on_past_the_nose_of_one_standing_still() {
    // One waiting for those in its way, facing +z at z = 10 (its front at z = 12.2); one
    // standing still beside it facing -x at x = 16 (its front at x = 13.8, the ground it keeps
    // clear to x = 11.6).
    let mut waiting = car([10.0, 10.0], 0.0, 20.0);
    waiting.shown = Some(([10.0, 10.0], 0.0, true, 0));
    waiting.waited = 40;
    let mut standing = car([16.0, 13.0], -std::f32::consts::FRAC_PI_2, 20.0);
    standing.shown = Some(([16.0, 13.0], -std::f32::consts::FRAC_PI_2, true, 0));
    let on_foot = Body::WALKER;
    // In the first's way, on out of it across the ground in front of the second: it's not
    // coming on (it waits its turn), they don't wait for it.
    let (from, to) = ([10.6, 13.0], [11.8, 13.0]);
    let cars = [waiting.clone(), standing.clone()];
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, from, to),
        None,
        "past its nose"
    );
    // Never into its body.
    assert_eq!(
        in_the_way(&cars, u32::MAX, on_foot, [13.0, 13.0], [13.6, 13.0]),
        Some(1),
        "into it"
    );
    // On the move, they wait for it as ever; nor, holding nobody up, into the ground in
    // front of one standing.
    let mut moving = standing.clone();
    moving.moved = true;
    assert_eq!(
        in_the_way(&[waiting.clone(), moving], u32::MAX, on_foot, from, to),
        Some(1),
        "it's coming on"
    );
    let mut clear = waiting;
    clear.waited = 0;
    assert_eq!(
        in_the_way(&[clear, standing], u32::MAX, on_foot, from, to),
        Some(1),
        "holding nobody up"
    );
}

#[test]
fn one_a_car_backing_up_waits_for_goes_on_out_of_its_way() {
    // (Swanmere's: a car backing out of a bay by a lit junction, facing +z and backing towards
    // -z, waited for a cyclist behind it, who waited for it in turn: for good.) Waited for by
    // name, they go on, but never into its body; anyone else waits for it as ever.
    let mut backing = car([10.0, 10.0], 0.0, 20.0);
    backing.shown = Some(([10.0, 10.0], 0.0, true, 0));
    backing.next = Some(([10.0, 9.3], 0.0));
    backing.on_foot = vec![7];
    let (from, to) = ([9.0, 7.0], [9.6, 7.0]);
    let cars = [backing];
    assert_eq!(
        in_the_way(&cars, 8, Body::WALKER, from, to),
        Some(0),
        "another waits for it"
    );
    assert_eq!(
        in_the_way(&cars, 7, Body::WALKER, from, to),
        None,
        "the one it waits for"
    );
    assert_eq!(
        in_the_way(&cars, 7, Body::WALKER, [9.0, 7.95], [9.6, 8.0]),
        Some(0),
        "into its body"
    );
}

#[test]
fn no_trip_parks_on_a_driveway() {
    // (Pebble Sands, a big world of the 0.7.0 samples: a bay off the road where a house's
    // driveway runs, 12 m from its mouth; a car parked out there on a trip, the car of the
    // house coming home couldn't get by it.) A spot on the driveway, one by its mouth, and one
    // down the street clear of it.
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[{{"name":"H","x":78,"z":8,"w":16,"d":18,"entry":[83.5,25.5]}}],
            "households":[{{"name":"F","plot":0}}],
            "sims":[{{"name":"D","household":0,"x":83.5,"z":17.5}}],
            "drives":[{{"plot":0,"x":90,"z":8.5,"front":1,"street":30,"road":0,"s":89.5}}],
            "cars":[{{"plot":0,"x":90,"z":11.25,"yaw":0,"street":30,"len":4.6,"wid":1.88,"body":2,"paint":0}}],
            "parking":[{{"x":91.0,"z":20.0,"yaw":3.1416,"area":0}},{{"x":93.0,"z":25.0,"yaw":3.1416,"area":0}},
                       {{"x":140.0,"z":24.0,"yaw":3.1416,"area":0}}]}}"#,
        road.join(",")
    );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    assert_eq!(w.travel.by_a_mouth, [true, true, false]);
}

#[test]
fn a_ring_with_one_at_a_red_light_someone_is_in_the_way_of_is_held_up() {
    // (Willowshore, seed base 22: a taxi at a red light with another's body in its way through
    // the junction, it in the way of one at the green on the other phase, that one in front
    // of the other's. Whatever the light, one of them was at a red one, so the ring was never
    // turned round: 16 cars stood in view for good.) Three cars round in a ring, one at a red
    // light: it waits for one in its way too, so they're held up by each other; waiting for
    // the light alone, it goes on the green, and they aren't.
    let (a, b, c) = (car_first(0), car_first(1), car_first(2));
    let ring = |a_waits: Vec<u64>| {
        move |k: u64| {
            if k == a {
                a_waits.clone()
            } else if k == b {
                vec![c]
            } else {
                vec![a]
            }
        }
    };
    let red = |k: u64| k == a;
    let held = |_: usize| Some(false);
    let (cars, ok, parked) = held_round(1, ring(vec![b]), red, held);
    assert_eq!(cars, [1, 2, 0]);
    assert!(ok && !parked, "held up by each other");
    let (_, ok, _) = held_round(1, ring(vec![]), red, held);
    assert!(!ok, "it waits for the light alone");
    let (_, ok, _) = held_round(1, ring(vec![b]), red, |o| (o != 2).then_some(false));
    assert!(!ok, "one of them on its way");
}

#[test]
fn of_two_held_up_by_each_other_the_one_that_can_back_up_does() {
    // Two cars on their way, each waiting for the other, neither holding a claim: the later
    // backs up (`waits_back`); can it back up no further, the earlier does instead.
    let town = TOWN.replace(
            r#""cars":[{"plot":0"#,
            r#""cars":[{"plot":0,"x":30.0,"z":3.0,"yaw":0.0,"street":9.5,"len":4.4,"wid":1.8,"body":1,"paint":1},{"plot":0"#,
        );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    assert_eq!(w.cars.len(), 2);
    let (a, b) = (car_first(0), car_first(1));
    w.cars[0].waits_for = Some(b);
    w.cars[1].waits_for = Some(a);
    assert!(waits_back(&w, a, b), "the later backs up");
    assert!(!waits_back(&w, b, a), "the earlier doesn't");
    w.cars[1].jam.2 = true;
    assert!(!waits_back(&w, a, b), "the later can't");
    assert!(waits_back(&w, b, a), "so the earlier does");
    w.cars[0].jam.2 = true;
    assert!(
        !waits_back(&w, b, a) && !waits_back(&w, a, b),
        "neither can"
    );
}

#[test]
fn of_two_held_up_by_each_other_the_one_backing_up_goes_on() {
    // (Willowbrook, a big world of the 0.7.0 samples: a car and a taxi meeting round a bend
    // took turns backing up a tick each as their claims changed, for good.) The earlier backing
    // up already goes on backing up, though the later would otherwise; backed up as far as it
    // can, the later does.
    let town = TOWN.replace(
            r#""cars":[{"plot":0"#,
            r#""cars":[{"plot":0,"x":30.0,"z":3.0,"yaw":0.0,"street":9.5,"len":4.4,"wid":1.8,"body":1,"paint":1},{"plot":0"#,
        );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    let (a, b) = (car_first(0), car_first(1));
    w.cars[0].waits_for = Some(b);
    w.cars[1].waits_for = Some(a);
    w.cars[0].jam = (200, 3, false);
    assert!(waits_back(&w, b, a), "the earlier goes on backing up");
    assert!(!waits_back(&w, a, b), "the later doesn't");
    w.cars[0].jam.2 = true;
    assert!(waits_back(&w, a, b), "the earlier can't: the later does");
    assert!(!waits_back(&w, b, a));
}

#[test]
fn a_garage_takes_up_its_ground() {
    let town = TOWN.replace(
        r#""cars":["#,
        r#""garages":[{"plot":0,"x0":40.0,"z0":1.0,"x1":43.2,"z1":6.4}],"cars":["#,
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    for (x, z) in [(40, 1), (42, 5), (41, 3)] {
        assert!(
            w.blocked[w.lot.tile_index(x, z)],
            "({x}, {z}) is the garage's"
        );
    }
    assert!(
        w.place(
            0,
            41,
            3,
            0,
            Default::default(),
            Default::default(),
            0,
            0,
            None
        )
        .is_err(),
        "no chair in it"
    );
    // Not lost on a save, nor freed as cars come and go.
    until(&mut w, 2, 10.0);
    let back = World::from_save_json(CONTENT, &w.save_json()).unwrap();
    assert_eq!(back.garages, w.garages);
    assert!(back.blocked[back.lot.tile_index(41, 3)]);
}

#[test]
fn a_car_built_over_stays_put_and_survives_a_save() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    for x in 30..38 {
        w.lot.set_h(x, 3, crate::lot::Edge::Fence);
    }
    w.nav_version += 1;
    until(&mut w, 2, 10.0);
    assert!(w.cars[0].blocked);
    assert_eq!(w.cars[0].state, CarState::Parked);
    assert!(w.cars[0].shown.is_none(), "not drawn");
    assert!(w.sims.iter().all(|s| s.away_until.is_some()), "they walked");

    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    until(&mut w, 2, 9.5);
    assert_eq!(w.cars[0].state, CarState::Away);
    let saved = w.save_json();
    let mut back = World::from_save_json(CONTENT, &saved).unwrap();
    assert_eq!(back.cars[0].state, CarState::Away);
    assert_eq!(back.cars[0].aboard, w.cars[0].aboard);
    until(&mut back, 2, 14.0);
    assert_eq!(
        back.cars[0].state,
        CarState::Parked,
        "back after the load too"
    );
}

fn car(spot: [f32; 2], yaw: f32, street: f32) -> Car {
    Car::from_raw(
        &CarRaw {
            plot: 0,
            x: spot[0],
            z: spot[1],
            yaw,
            street,
            len: 4.4,
            wid: 1.8,
            body: 0,
            paint: 0,
        },
        0,
    )
}

/// On the traffic's clock a car on a country road goes about a metre a tick
/// (`crate::DRIVE_SCALE`): one driven straight through the smallest junction's box at that
/// speed, never slowing for it, still has its route sampled finer than the box, and asks for
/// the box's claim before its body is in it, whichever tick it gets there.
#[test]
fn a_car_at_country_speed_cannot_skip_a_junction_box() {
    cannot_skip_a_junction_box(crate::travel::COUNTRY_SPEED);
}

/// At the motorway's speed, 2 m a tick: no box skipped either (a motorway's road under a deck is
/// another level, but a carriageway's merge and a ramp's T are the same as any).
#[test]
fn a_car_at_motorway_speed_cannot_skip_a_junction_box() {
    cannot_skip_a_junction_box(crate::travel::MOTORWAY_SPEED);
}

/// A car along a straight way at `speed` (m/s of drive time) through the smallest junction's box:
/// sampled finer than the box, coming into sight looked along finer than it (`sight_steps`), and
/// into it only asking for its claim first.
fn cannot_skip_a_junction_box(speed: f32) {
    assert!(
        speed / crate::DRIVE_TICKS_PER_SECOND > 1.0,
        "a metre a tick or more"
    );
    // (Along x through a box at x = 100, the smallest: `traffic::boxes`' 6 m.)
    let (centre, r) = ([100.0, 0.0], 6.0);
    let mut legs = Legs::default();
    for k in 0..=50 {
        legs.push_lane([k as f32 * 4.0, 0.0], speed, 0.0, Some(LANE));
    }
    let route = legs.timed(false, false);
    let (len, wid) = (4.4, 1.8);
    // The way sampled no further apart than `SAMPLE` and a little: finer than the box.
    let trace = crate::traffic::trace(|t| route.at(t), route.ticks());
    let most = trace
        .windows(2)
        .map(|w| crate::travel::dist(w[0].1, w[1].1))
        .fold(0.0f32, f32::max);
    assert!(
        most < crate::traffic::SAMPLE + 0.5 && most < r,
        "{most} m between samples"
    );
    let n = sight_steps(&route, 0.0, route.ticks());
    let apart = (0..n)
        .map(|i| {
            let k = route.ticks() / n as f32;
            crate::travel::dist(route.at(k * i as f32).0, route.at(k * (i + 1) as f32).0)
        })
        .fold(0.0f32, f32::max);
    assert!(apart < r, "looked along every {apart} m coming into sight");
    let pass = vec![0.0; trace.len()];
    let claims = crate::traffic::claims(&trace, &pass, len, wid, &[(centre, r)], &[], &[]);
    assert_eq!(claims.len(), 1, "the box's claim");
    let c = &claims[0];
    // (Whether its body `t` ticks along touches the box.)
    let touches = |t: f32| {
        let (p, yaw, _) = route.at(t);
        let (dx, dz) = (centre[0] - p[0], centre[1] - p[1]);
        let along = dx * yaw.sin() + dz * yaw.cos();
        let across = dx * yaw.cos() - dz * yaw.sin();
        let off = ((along.abs() - len / 2.0).max(0.0)).hypot((across.abs() - wid / 2.0).max(0.0));
        off <= r
    };
    // Each tick it goes on from `t` to `t + 1` (`drive_on`, `Traffic::may_go`): into the box
    // only asking for its claim first.
    let mut asked = false;
    let mut t = 0.0;
    while t < route.ticks() {
        let asks = t + 1.0 > c.from && t < c.to;
        asked |= asks;
        assert!(
            !touches(t + 1.0) || touches(t) || asks,
            "at {t} it drives into the box ({:?}) unasked",
            route.at(t + 1.0).0
        );
        if touches(t + 1.0) {
            assert!(asked, "in the box at {} before asking", t + 1.0);
        }
        t += 1.0;
    }
    assert!(asked);
}

/// (Station Cross, the real town's city of seed base 0: a car held up on a country road turned round
/// in a driveway's mouth behind it. Every pose of the turn was looked at against the car parked up
/// the driveway but the first, the deepest in the mouth; it backed in to that one, stood nose to
/// tail with the parked car and waited for it for good, and the riders on the verge behind it
/// with it.) With a car parked a little nearer the deepest pose than cars keep apart, the mouth is
/// no place to turn round; parked further up, it is.
#[test]
fn no_car_turns_round_in_a_mouth_with_a_car_parked_up_against_its_turn() {
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[{{"name":"H","x":78,"z":8,"w":16,"d":18,"entry":[83.5,25.5]}}],
            "drives":[{{"plot":0,"x":90,"z":8.5,"front":1,"street":30,"road":0,"s":89.5}}],
            "households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    w.cars.push(car([0.0, 0.0], 0.0, 30.0));
    // (It came east along the street, past the mouth.)
    let ways: Vec<Route> = [TIGHT_LANE, -TIGHT_LANE]
        .into_iter()
        .map(|lane| {
            let mut legs = Legs::default();
            for k in 0..=50 {
                legs.push_lane([20.0 + k as f32 * 2.0, 30.0 + lane], 5.0, 0.0, Some(LANE));
            }
            legs.timed(true, true)
        })
        .collect();
    let (route, m) = ways
        .iter()
        .find_map(|r| mouth_behind(&w, 0, r, 0.0, r.ticks() - 1.0, &|_| true).map(|(_, m)| (r, m)))
        .expect("a mouth to turn round in");
    let t = route.ticks() - 1.0;
    let bay = mouth_turn(&m, &w.travel, w.cars[0].len).expect("a turn in it");
    let mut into = Legs::default();
    bay.leave(&mut into, m.go);
    let deep = into.pts[0].0;
    // (A car 4.6 m long parked up the driveway, `gap` from the deepest pose's end.)
    let parked = |gap: f32| Rect {
        at: [
            deep[0] - m.way[0] * (w.cars[0].len / 2.0 + 2.3 + gap),
            deep[1] - m.way[1] * (w.cars[0].len / 2.0 + 2.3 + gap),
        ],
        yaw: m.way[0].atan2(m.way[1]),
        half: [2.3, 0.94],
    };
    let clear_of = |b: Rect| {
        move |r: &Rect| {
            crate::travel::dist(b.at, r.at) > b.half[0] + r.half[0] + GAP + 0.5 || b.gap(r) >= GAP
        }
    };
    assert!(
        mouth_behind(&w, 0, route, 0.0, t, &clear_of(parked(GAP / 3.0))).is_none(),
        "a car parked up against the deepest pose"
    );
    assert!(
        mouth_behind(&w, 0, route, 0.0, t, &clear_of(parked(GAP * 2.0))).is_some(),
        "one parked clear of it"
    );
}

/// (Farm, the play-test's farm city: a taxi held up going south down a country lane turned round in
/// a driveway's mouth on its left, backing across the other lane. A car came up that lane beside
/// it and stood waiting for it to go; the taxi waited for that car to get out of its way, and that
/// car could back up no further, into the junction behind it. They stood there for good, the
/// lane, the junction and the motorway's off-ramp backed up behind them.) A car turns round only
/// in a mouth on its own side of the road, its right: going east past a driveway on the south side
/// it does; going west past it, the driveway on its left, it doesn't.
#[test]
fn a_car_turns_round_only_in_a_mouth_on_its_right() {
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[{{"name":"H","x":78,"z":8,"w":16,"d":18,"entry":[83.5,25.5]}}],
            "drives":[{{"plot":0,"x":90,"z":8.5,"front":1,"street":30,"road":0,"s":89.5}}],
            "households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    w.cars.push(car([0.0, 0.0], 0.0, 30.0));
    // (Past the mouth in its own lane, on its right: going east, the south side; west, the north.)
    let way = |east: bool| {
        let (x0, dx) = if east { (20.0, 2.0) } else { (160.0, -2.0f32) };
        let right = right_of([dx.signum(), 0.0]);
        let mut legs = Legs::default();
        for k in 0..=50 {
            let x = x0 + k as f32 * dx;
            legs.push_lane([x, 30.0 + right[1] * TIGHT_LANE], 5.0, 0.0, Some(LANE));
        }
        legs.timed(true, true)
    };
    let found = |r: &Route| mouth_behind(&w, 0, r, 0.0, r.ticks() - 1.0, &|_| true).is_some();
    assert!(found(&way(true)), "going east, the driveway on its right");
    assert!(!found(&way(false)), "going west, the driveway on its left");
}

/// (Skerry Island, the real town's island of seed base 0: a work taxi held up in a morning queue
/// turned round, and as it backed up along the street a car came up behind it, into the ground
/// it backed over. Each waited for the other: the one behind could back up no further, a car
/// behind it, and the taxi would turn round no second time. They stood there the rest of the day,
/// and the riders behind them with them.) A car backing up as it turns round, one come up behind
/// it that waits for it, and one behind that: none of them can turn round, so the one turning
/// round gives it up where it stands and drives on.
#[test]
fn one_turning_round_held_up_by_one_come_up_behind_it_gives_the_turn_up() {
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[],"households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    // (Each on its way east along the street's lane.)
    let mut legs = Legs::default();
    for k in 0..=80 {
        legs.push_lane(
            [20.0 + k as f32 * 2.0, 30.0 + TIGHT_LANE],
            5.0,
            0.0,
            Some(LANE),
        );
    }
    let had = legs.timed(true, true);
    let at = |x: f32| had.points.iter().find(|p| p.0[0] >= x).unwrap().2;
    let rp = w.travel.graph.near([100.0, 30.0], ROAD_REACH, 1, Mode::Car)[0];
    // The turning one: held up at x 100, backing up towards x 70, a few metres back already.
    let mut a = car([20.0, 10.0], 0.0, 30.0);
    let d = Detour {
        home: false,
        from: at(100.0),
        back: at(70.0),
        avoid: rp.edge,
        same: false,
        mouth: None,
    };
    let turned = a
        .detoured(&w.exits, &w.travel, false, &d, &had)
        .expect("a way on");
    a.route = Some((false, turned));
    a.detour = Some(d);
    a.progress = 4.0;
    // The one behind it, in the ground it backs over, and one behind that one.
    let mut b = car([24.0, 10.0], 0.0, 30.0);
    b.route = Some((false, had.clone()));
    b.progress = at(90.0);
    let mut c = car([28.0, 10.0], 0.0, 30.0);
    c.route = Some((false, had.clone()));
    c.progress = at(84.5);
    for k in [&mut a, &mut b, &mut c] {
        k.state = CarState::Leaving;
        let (p, yaw, _) = k.route.as_ref().unwrap().1.at(k.progress);
        k.shown = Some((p, yaw, true, 0));
        k.stall = (k.progress, 0);
    }
    assert!(
        a.route.as_ref().unwrap().1.at(a.progress + 1.0).2,
        "backing up"
    );
    a.waits_for = Some(car_first(1));
    b.waits_for = Some(car_first(0));
    c.waits_for = Some(car_first(1));
    w.cars = vec![a, b, c];
    w.tick = UNJAM_TICKS * 4;
    let was = w.cars[0].shown.unwrap().0;
    unjam(&mut w);
    let a = &w.cars[0];
    assert!(
        !a.route.as_ref().unwrap().1.at(a.progress + 1.0).2,
        "it gave the turn round up"
    );
    assert!(a.waits_for.is_none(), "and waits for nobody");
    let (p, ..) = a.route.as_ref().unwrap().1.at(a.progress);
    assert!(
        crate::travel::dist(p, was) < 0.1,
        "from where it stands ({p:?}, was {was:?})"
    );
    // On from there, east, the way it faces, to the way out there: not back towards where it
    // turned round to.
    let ahead = a.route.as_ref().unwrap().1.at(a.progress + 20.0).0;
    assert!(ahead[0] > p[0] + 1.0, "on east ({ahead:?} from {p:?})");
}

/// (Eaglescar, world 231441 of seed base 16: a car turned round where the way it came ran a
/// little off the lane it turned round to; it stepped sideways onto that lane and, facing along
/// the step, swung its tail half across a road too narrow for more as it drove on, into one
/// coming the other way: both held up for good.) A car that came east along a street on its
/// middle line backs up and drives on east: onto its lane ahead of where it stands, facing
/// the way it goes all along.
#[test]
fn a_car_turned_round_off_its_lane_drives_on_facing_the_way_it_goes() {
    let road: Vec<String> = (0..=99).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":100,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":99.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[],"households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    let c = car([50.0, 10.0], 0.0, 30.0);
    let mut legs = Legs::default();
    for k in 0..=20 {
        legs.push_lane([20.0 + k as f32 * 2.0, 30.0], 5.0, 0.0, Some(LANE));
    }
    let had = legs.timed(true, true);
    let at = |x: f32| had.points.iter().find(|p| p.0[0] >= x).unwrap().2;
    let rp = w.travel.graph.near([40.0, 30.0], ROAD_REACH, 1, Mode::Car)[0];
    let d = Detour {
        home: false,
        from: at(50.0),
        back: at(36.0),
        avoid: rp.edge,
        same: false,
        mouth: None,
    };
    let r = c
        .detoured(&w.exits, &w.travel, false, &d, &had)
        .expect("a way on");
    let on = r.points.iter().position(|p| !p.3).expect("it drives on");
    assert!(
        r.points[on..].iter().all(|p| !p.3),
        "backs up, then drives on"
    );
    // (At each point it drives on from, it faces the way it goes, as near as a step's curve.)
    let mut lane = 0.0f32;
    for k in r.points[on..].windows(2) {
        let (a, b) = (k[0], k[1]);
        lane = lane.max((b.0[1] - 30.0).abs());
        if crate::travel::dist(a.0, b.0) < 0.05 {
            continue;
        }
        let way = (b.0[0] - a.0[0]).atan2(b.0[1] - a.0[1]);
        assert!(
            wrap_angle(a.1 - way).abs() < 0.2,
            "at {:?} it faces {} going {way}",
            a.0,
            a.1
        );
    }
    assert!(lane > 0.5, "it comes to its lane ({lane} m off the middle)");
}

#[test]
fn pulls_out_and_drives_to_the_nearer_end() {
    // Street along x at z = 20, exits at both ends; the car faces the street.
    let exits = [[0.5, 20.0], [99.5, 20.0]];
    let mut c = car([70.0, 10.0], 0.0, 20.0);
    let r = Route::new(&c, &exits, false);
    let last = r.points.last().unwrap().0;
    assert!(last[0] > 99.5, "drives to the east end: {last:?}");
    // (Heading east, its right is the south, -z: `right_of`.)
    assert!((last[1] - (20.0 - TIGHT_LANE)).abs() < 1e-3, "in its lane");
    // Starts from the spot facing the street, ends heading east.
    assert!((r.points[0].0[0] - 70.0).abs() < 1e-3);
    assert!(r.points[0].1.abs() < 0.2);
    assert!((r.points.last().unwrap().1 - std::f32::consts::FRAC_PI_2).abs() < 0.1);
    // Takes a while, but not forever (seconds of drive time).
    let secs = r.ticks() / DRIVE_TICKS_PER_SECOND;
    assert!(secs > 5.0 && secs < 40.0, "{secs} s");
    // The pose follows the route.
    c.state = CarState::Leaving;
    assert!(
        c.pose(&exits)
            .is_some_and(|(p, _, moving)| moving && (p[0] - 70.0).abs() < 1e-3)
    );
    c.progress = r.ticks() + 1.0;
    assert!(c.pose(&exits).is_none());
}

#[test]
fn backs_out_when_parked_nose_in_and_comes_home_nose_in() {
    let exits = [[0.5, 20.0], [99.5, 20.0]];
    // Facing the house (away from the street at +z).
    let c = car([30.0, 10.0], std::f32::consts::PI, 20.0);
    let r = Route::new(&c, &exits, false);
    // Backing out, it faces the house still.
    assert!(
        (r.points[1].1.abs() - std::f32::consts::PI).abs() < 0.2,
        "{}",
        r.points[1].1
    );
    assert!(r.points.last().unwrap().0[0] < 0.5, "west, the nearer end");
    let home = Route::new(&c, &exits, true);
    let end = *home.points.last().unwrap();
    assert!((end.0[0] - 30.0).abs() < 1e-3 && (end.0[1] - 10.0).abs() < 1e-3);
    assert!(
        (end.1.abs() - c.nose_in()).abs() < 0.1,
        "nose in: {}",
        end.1
    );
}

#[test]
fn a_car_faces_within_a_half_turn_either_way_backing_out_too() {
    // (Its riders sit facing as it does: a yaw past a full turn was a resident facing 6.3.)
    let exits = [[0.5, 20.0], [99.5, 20.0]];
    for yaw in [std::f32::consts::PI, -std::f32::consts::FRAC_PI_2, 0.0, 3.0] {
        let c = car([30.0, 10.0], yaw, 20.0);
        for home in [false, true] {
            let r = Route::new(&c, &exits, home);
            let mut t = 0.0;
            while t <= r.ticks() {
                let (_, a, _) = r.at(t);
                assert!(
                    (-std::f32::consts::PI..=std::f32::consts::PI).contains(&a),
                    "parked at {yaw}, home {home}: {a} at {t}"
                );
                t += 0.25;
            }
        }
    }
}

#[test]
fn pulling_back_in_beside_one_waiting_for_it_a_car_keeps_the_gap() {
    // Pulled over 0.5 m to its right beside one coming the other way that waits for it, it
    // pulls back in a step at a time (`pull_over`: nothing but the guard keeps it from that
    // one). In its lane its body would touch the other's: it stops short by the gap the cars
    // keep, waiting for that one.
    let (len, wid) = (4.6, 1.88);
    // (Facing +z, its right is +x: `right_of`; the other on its left.)
    let them = [Driving {
        at: [-wid, 0.0],
        yaw: std::f32::consts::PI,
        len,
        wid,
        ahead: AHEAD,
        behind: 0.0,
        first: car_first(1),
        layer: crate::travel::Layer::GROUND,
    }];
    let body = |shift: f32| Rect {
        at: shifted([0.0, 0.0], 0.0, shift),
        yaw: 0.0,
        half: [len / 2.0, wid / 2.0],
    };
    let mut shift: f32 = 0.5;
    let mut held = None;
    while shift > 0.0 && held.is_none() {
        let to = (shift - PULL_RATE).max(0.0);
        held = guard(
            &body(shift),
            &body(to),
            crate::travel::Layer::GROUND,
            them.iter(),
        );
        if held.is_none() {
            shift = to;
        }
    }
    // (Side by side, as far apart as it's pulled over.)
    assert!(
        shift >= 0.149,
        "pulled back in to {shift:.3} m from it (`GAP`)"
    );
    assert_eq!(held, Some(car_first(1)), "never held for it");
    // (And on along its lane so near it: no nearer, as near as it is.)
    let on = |r: Rect| Rect {
        at: [r.at[0], r.at[1] + 0.3],
        ..r
    };
    assert_eq!(
        guard(
            &body(shift),
            &on(body(shift)),
            crate::travel::Layer::GROUND,
            them.iter()
        ),
        None
    );
}

/// The way along `pts`: the turn at each point between its steps (radians), and whether any
/// step goes back against the one before.
fn turns(pts: &[[f32; 2]]) -> (f32, bool) {
    let mut most = 0.0f32;
    let mut back = false;
    for w in pts.windows(3) {
        let (a, b) = (unit2(w[0], w[1]), unit2(w[1], w[2]));
        most = most.max(turned(a, b).abs());
        back |= dot2(a, b) < 0.0;
    }
    (most, back)
}

#[test]
fn a_lane_turns_a_corner_on_an_arc() {
    // Along x, then right (-z: `right_of`) at (12, 0): a street corner, a point every 4 m.
    let lane = [
        [0.0, 0.0],
        [4.0, 0.0],
        [8.0, 0.0],
        [12.0, 0.0],
        [12.0, -4.0],
        [12.0, -8.0],
        [12.0, -12.0],
    ];
    let round = round_corners(&lane);
    assert_eq!(round.first(), lane.first());
    assert_eq!(round.last(), lane.last());
    let (most, back) = turns(&round);
    assert!(!back);
    assert!(most <= ARC_STEP + 1e-3, "turns {most} at a point");
    // On an arc as wide as a right turn's, its middle in from the corner.
    let r = RIGHT_TURN;
    let mid = round
        .iter()
        .min_by(|a, b| {
            crate::travel::dist(**a, [12.0, 0.0]).total_cmp(&crate::travel::dist(**b, [12.0, 0.0]))
        })
        .copied()
        .unwrap();
    let inset = crate::travel::dist(mid, [12.0, 0.0]);
    assert!(
        (inset - r * (std::f32::consts::SQRT_2 - 1.0)).abs() < 0.05,
        "{inset}"
    );
    // Turning left, wider.
    let left: Vec<[f32; 2]> = lane.iter().map(|p| [p[0], -p[1]]).collect();
    let round = round_corners(&left);
    let mid = round
        .iter()
        .min_by(|a, b| {
            crate::travel::dist(**a, [12.0, 0.0]).total_cmp(&crate::travel::dist(**b, [12.0, 0.0]))
        })
        .copied()
        .unwrap();
    let inset = crate::travel::dist(mid, [12.0, 0.0]);
    assert!(
        (inset - LEFT_TURN * (std::f32::consts::SQRT_2 - 1.0)).abs() < 0.05,
        "{inset}"
    );
}

#[test]
fn a_lane_through_a_junction_where_it_doubles_back_turns_smoothly() {
    // Two roads' lanes meeting at a junction: the one in goes on 0.8 m past the corner, the
    // one out begins 0.6 m short of the line in, and the way doubles back between them.
    let lane = [
        [0.0, 0.0],
        [4.0, 0.0],
        [8.0, 0.0],
        [12.8, 0.0],
        [12.0, -0.6],
        [12.0, 3.0],
        [12.0, 7.0],
        [12.0, 11.0],
    ];
    let round = round_corners(&lane);
    let (most, back) = turns(&round);
    assert!(!back, "{round:?}");
    assert!(
        most <= ARC_STEP + 1e-3,
        "turns {most} at a point: {round:?}"
    );
    // On through the corner, no point further than the lines either side.
    assert!(
        round.iter().all(|p| p[0] <= 12.0 + 1e-3 && p[1] >= -1e-3),
        "{round:?}"
    );
}

#[test]
fn a_car_faces_along_its_lane_where_the_next_step_is_a_hair_across_it() {
    // (King'ston and Pebble Quay: where a taxi stood at the kerb, the way on began 2 to 8 mm
    // from it, mostly across the lane, and it stood 25 to 37 degrees across its lane.) Along
    // +z, standing at z = 8, the next point 5 mm across: it faces along the lane there.
    let mut legs = Legs::default();
    for p in [
        [0.0, 0.0],
        [0.0, 4.0],
        [0.0, 8.0],
        [0.005, 8.001],
        [0.0, 12.0],
        [0.0, 16.0],
    ] {
        legs.push_lane(p, FAST, 0.0, Some(LANE));
    }
    let route = legs.timed(true, true);
    for &(at, yaw, ..) in &route.points[1..route.points.len() - 1] {
        assert!(
            yaw.abs().to_degrees() < 4.0,
            "{}° across its lane at {:?}",
            yaw.to_degrees(),
            at
        );
    }
}

#[test]
fn a_car_faces_the_way_it_goes_round_a_corner() {
    let lane = round_corners(&[
        [0.0, 0.0],
        [4.0, 0.0],
        [8.0, 0.0],
        [12.0, 0.0],
        [12.0, 4.0],
        [12.0, 8.0],
    ]);
    let mut legs = Legs::default();
    for p in lane {
        legs.push_lane(p, FAST, 0.0, Some(LANE));
    }
    let route = legs.timed(true, true);
    let mut was = route.at(0.0).0;
    let mut t = 1.0;
    let mut worst = 0.0f32;
    while t < route.ticks() {
        // (The way it goes over a tick against the way it faces half way through it: at the
        // tick's end its nose is ahead of that chord of the bend by half the tick's turn, the
        // more the longer a tick.)
        let p = route.at(t).0;
        let yaw = route.at(t - 0.5).1;
        let (dx, dz) = (p[0] - was[0], p[1] - was[1]);
        if dx.hypot(dz) > 1e-3 {
            worst = worst.max(wrap_angle(dx.atan2(dz) - yaw).abs());
        }
        was = p;
        t += 1.0;
    }
    assert!(
        worst.to_degrees() < 4.0,
        "its nose {}° off the way it goes",
        worst.to_degrees()
    );
}

/// A rider and a car waiting for each other (Otter Weir, seed base 0: a car turning at a junction,
/// its tail swinging out a tick on, waited for a cyclist beside it by name, `Car::on_foot`; their
/// way ran through where the car stood, so they waited for it in turn). Stepped out of its way,
/// the cyclist rode straight back towards it, into the ground it would turn through, and the two
/// waited for each other for good, 27 residents on their bikes behind them for over two hours.
/// Someone a car waits for by name doesn't come back into that ground (where it would be a tick
/// on, `Car::next`), though they may step out of it, or on across it from inside it.
#[test]
fn rider_and_car_waiting_on_them_never_come_back_into_its_turn() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    let body = Body {
        ahead: 1.2,
        behind: 0.6,
        side: 0.3,
        yaw: 0.0,
    };
    let c = [30.0f32, 6.0];
    // Turning tight: a tick on turned 1.1 rad further, its tail swinging out.
    let (now, next) = (-0.4f32, 0.7f32);
    let car = &mut w.cars[0];
    car.state = CarState::Leaving;
    car.shown = Some((c, now, true, 0));
    car.next = Some((c, next));
    car.on_foot = vec![1];
    let (len, wid) = (car.len, car.wid);
    // Beside its tail as it will be: a metre behind its middle, just out of its ground there.
    let (h, n) = ([next.sin(), next.cos()], [next.cos(), -next.sin()]);
    let across = -(wid / 2.0 + 1.2 + 0.1);
    let at = [c[0] - h[0] + n[0] * across, c[1] - h[1] + n[1] * across];
    let step = |d: f32| [at[0] + n[0] * d, at[1] + n[1] * d];
    // (Nowhere near its body as it stands now: a step towards it was taken before.)
    assert!(!walks_into(c, now, len, wid, 0.0, body, at, step(0.1)));
    assert_eq!(
        in_the_way(&w.cars, 1, body, at, step(0.1)),
        Some(0),
        "back towards its turn: they wait"
    );
    assert_eq!(
        in_the_way(&w.cars, 1, body, at, step(-0.1)),
        None,
        "out of its way: on they go"
    );
    // Inside its ground, crossing it: on they go too.
    let inside = [c[0] - h[0] * 3.0, c[1] - h[1] * 3.0];
    let across_it = [inside[0] + n[0] * 0.1, inside[1] + n[1] * 0.1];
    assert_eq!(in_the_way(&w.cars, 1, body, inside, across_it), None);
    // One it doesn't wait for by name keeps clear as ever (`walks_into`, it and a tick on).
    w.cars[0].on_foot.clear();
    assert_eq!(in_the_way(&w.cars, 1, body, at, step(-0.1)), None);
}

/// A car standing a moment, held up by nobody (its claim just granted, say), goes on: it pulls
/// over for one coming the other way only as far as it can go on with, as on the move. (A taxi
/// let through stood at the start of its claim beside one standing the other way, pulled over
/// as far as it had room where it stood, more than it had on its way a tick on; it had to pull
/// back in first, couldn't beside that one, and waited for it to pass; that one waited for the
/// car behind the first, which waited for the first, for good, Clover Acres.)
#[test]
fn a_car_held_up_by_nobody_pulls_over_only_as_far_as_it_goes_on_with() {
    let town = TOWN.replace(
        r#""cars":[{"plot":0"#,
        r#""cars":[{"plot":0,"x":30.0,"z":3.0,"yaw":0.0,"street":9.5,"len":4.4,"wid":1.8,"body":1,"paint":1},{"plot":0"#,
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    // Car 0 east along z = 9.5, its room running out a little ahead; car 1 coming west beside
    // it, standing, their bodies 0.2 m apart.
    let lane = |from: f32, to: f32, z: f32, room: &dyn Fn(f32) -> f32| {
        let mut legs = Legs::default();
        let n = ((to - from).abs() / 2.0) as i32;
        for k in 0..=n {
            let x = from + (to - from).signum() * 2.0 * k as f32;
            legs.push_lane([x, z], 5.0, room(x), Some(LANE));
        }
        let mut r = legs.timed(true, true);
        r.claim(4.4, 1.8, None);
        r
    };
    let mine = lane(10.0, 50.0, 9.5, &|x| if x < 31.0 { 0.215 } else { 0.0 });
    let t = mine.points.iter().find(|p| p.0[0] >= 29.0).unwrap().2;
    let (p, yaw, _) = mine.at(t);
    let right = shifted([0.0, 0.0], yaw, 1.0);
    let theirs = lane(50.0, 10.0, 9.5 - right[1] * 2.0, &|_| 0.0);
    let u = theirs
        .points
        .iter()
        .find(|q| q.0[0] <= p[0] + 1.0)
        .unwrap()
        .2;
    let (q, qyaw, _) = theirs.at(u);
    for (c, route, at, (pos, facing)) in [(0, mine, t, (p, yaw)), (1, theirs, u, (q, qyaw))] {
        let car = &mut w.cars[c];
        car.state = if c == 0 {
            CarState::Leaving
        } else {
            CarState::Arriving
        };
        car.route = Some((c == 1, route));
        car.progress = at;
        car.shown = Some((pos, facing, true, 0));
    }
    let room_on = route_room(&w.cars[0], t + 1.0);
    assert!(room_on < 0.01 && w.cars[0].route.as_ref().unwrap().1.room_here(t) > 0.2);
    let others = vehicles(&w.cars, Some(0));
    pull_over(&mut w, 0, &others, false, None);
    assert!(
        w.cars[0].shift <= room_on + 1e-4,
        "pulled over {:.3} m, with {room_on:.3} m to go on with",
        w.cars[0].shift
    );
    // (Held up by that one, it pulls over for it as far as it has room where it stands.)
    let others = vehicles(&w.cars, Some(0));
    pull_over(&mut w, 0, &others, false, Some(car_first(1)));
    assert!(
        w.cars[0].shift > 0.0,
        "held up, it pulls over to let that one by"
    );
}

/// A taxi whose room runs out: pulled over for another car (no further than `PULL_MOST`), it's
/// back in its lane at once, as any car; parked beside the road in its bay (`park_shift`), it
/// eases back in a `PULL_RATE` a tick.
#[test]
fn only_a_taxi_parked_in_its_bay_eases_back_in() {
    let mut w = World::from_json(CONTENT, TOWN, 1).unwrap();
    let mut legs = Legs::default();
    for k in 0..=20 {
        legs.push_lane([10.0 + 2.0 * k as f32, 9.5], 5.0, 0.0, Some(LANE));
    }
    let route = legs.timed(true, true);
    let t = route.points[10].2;
    let (p, yaw, _) = route.at(t);
    let car = &mut w.cars[0];
    car.taxi = true;
    car.state = CarState::Leaving;
    car.route = Some((false, route));
    car.progress = t;
    car.shown = Some((p, yaw, true, 0));
    for (from, to) in [
        (PULL_MOST, 0.0),
        (park_shift(car.wid), park_shift(car.wid) - PULL_RATE),
    ] {
        w.cars[0].shift = from;
        pull_over(&mut w, 0, &[], false, None);
        assert!(
            (w.cars[0].shift - to).abs() < 1e-5,
            "from {from:.3} m over: {:.3}, not {to:.3}",
            w.cars[0].shift
        );
    }
}

/// A road of `kind` through `pts` (a point every metre), `oneway` (`OneWay`).
fn road_raw(
    pts: &[[f32; 2]],
    kind: crate::travel::RoadKind,
    oneway: crate::travel::OneWay,
) -> crate::travel::RoadRaw {
    let mut points = vec![pts[0]];
    for w in pts.windows(2) {
        let n = crate::travel::dist(w[0], w[1]).ceil() as usize;
        points.extend((1..=n).map(|i| {
            let t = i as f32 / n as f32;
            [
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]
        }));
    }
    crate::travel::RoadRaw {
        points,
        width: if kind == crate::travel::RoadKind::Ramp {
            5.0
        } else {
            7.0
        },
        kind,
        area: None,
        oneway,
    }
}

fn travel_on(roads: Vec<crate::travel::RoadRaw>) -> Travel {
    Travel::new(
        crate::travel::OpenWorld {
            roads,
            ..Default::default()
        },
        &serde_json::json!({}),
    )
}

/// A car leaving town by a motorway (its end of town further by road than the street's, nearer
/// by time) drives the shorter way on beyond it: `MOTORWAY_OFF_MAP_TICKS` rather than
/// `OFF_MAP_TICKS`.
#[test]
fn a_car_leaving_by_the_motorway_is_off_the_map_for_less() {
    use crate::travel::{OneWay, RoadKind};
    // A street north from its end of town to a ramp east onto a motorway's carriageway east.
    let travel = travel_on(vec![
        road_raw(
            &[[50.0, 0.5], [50.0, 300.0]],
            RoadKind::Street,
            OneWay::Both,
        ),
        road_raw(
            &[[50.0, 300.0], [80.0, 304.0]],
            RoadKind::Ramp,
            OneWay::Along,
        ),
        road_raw(
            &[[80.0, 304.0], [199.5, 304.0]],
            RoadKind::Motorway,
            OneWay::Along,
        ),
    ]);
    let exits = [[50.0, 0.5], [199.5, 304.0]];
    // Its driveway onto the street, 285 m from the street's end of town, 170 m from the motorway's.
    let mut c = car([45.0, 285.0], std::f32::consts::FRAC_PI_2, 285.0);
    c.settle(&exits, Some(&travel));
    let out = c.route(&exits, Some(&travel), false).clone();
    let last = out.points.last().unwrap().0;
    assert!(last[0] > 199.5, "out by the motorway: {last:?}");
    assert!(out.by_motorway);
    assert_eq!(c.off_map_ticks(), MOTORWAY_OFF_MAP_TICKS);
    // Nearer the street's end of town, by the street, as ever.
    let mut c = car([45.0, 8.0], std::f32::consts::FRAC_PI_2, 8.0);
    c.settle(&exits, Some(&travel));
    let last = c
        .route(&exits, Some(&travel), false)
        .points
        .last()
        .unwrap()
        .0;
    assert!(last[1] < 0.5, "out by the street: {last:?}");
    assert_eq!(c.off_map_ticks(), OFF_MAP_TICKS);
}

/// Nobody on foot or on a bike leaves town by a motorway's end (its ground kept from them, no road
/// they go along there), however much nearer it is in a straight line: their way out is the
/// street's end. (Timed to the motorway's, as the straight line there, riders in Fernglade and
/// Kingston found no way to it and stood on their bikes at home for hours.)
#[test]
fn nobody_on_foot_leaves_by_the_motorways_end() {
    use crate::travel::{OneWay, RoadKind};
    let travel = travel_on(vec![
        road_raw(
            &[[50.0, 0.5], [50.0, 300.0]],
            RoadKind::Street,
            OneWay::Both,
        ),
        road_raw(
            &[[50.0, 300.0], [80.0, 304.0]],
            RoadKind::Ramp,
            OneWay::Along,
        ),
        road_raw(
            &[[80.0, 304.0], [199.5, 304.0]],
            RoadKind::Motorway,
            OneWay::Along,
        ),
    ]);
    let exits = [[50.0, 0.5], [199.5, 304.0]];
    assert!(travel.exit_on_foot(exits[0]));
    assert!(!travel.exit_on_foot(exits[1]));
    // 285 m up the street from its end of town, 150 m from the motorway's in a straight line.
    let at = [45.0, 285.0];
    assert_eq!(crate::world::quickest_exit(&travel, &exits, at), Some(0));
    assert_eq!(nearest_exit(&travel, &exits, at), Some(0));
    // With no road there, a way out is left by on foot.
    assert!(travel.exit_on_foot([400.0, 400.0]));
}

/// Home round a one-way loop: the way in is a way of its own from the end of town to the
/// driveway, round the loop the way it goes, not the way out turned round against it.
#[test]
fn home_round_a_one_way_loop_keeps_to_its_way() {
    use crate::travel::{OneWay, RoadKind};
    // A loop clockwise seen from above (+z north): east along the south side, north up the east
    // side, west along the north side (its points running east), south down the west side; a
    // two-way street east from its north-east corner to the end of town.
    let travel = travel_on(vec![
        road_raw(
            &[[20.0, 20.0], [80.0, 20.0]],
            RoadKind::Street,
            OneWay::Along,
        ),
        road_raw(
            &[[80.0, 20.0], [80.0, 60.0]],
            RoadKind::Street,
            OneWay::Along,
        ),
        road_raw(
            &[[20.0, 60.0], [80.0, 60.0]],
            RoadKind::Street,
            OneWay::Against,
        ),
        road_raw(
            &[[20.0, 60.0], [20.0, 20.0]],
            RoadKind::Street,
            OneWay::Along,
        ),
        road_raw(
            &[[80.0, 60.0], [199.5, 60.0]],
            RoadKind::Street,
            OneWay::Both,
        ),
    ]);
    let exits = [[199.5, 60.0]];
    // Its driveway south of the south side.
    let c = car([50.0, 10.0], 0.0, 20.0);
    let by = |r: &Route, x: f32| {
        r.points
            .iter()
            .any(|p| (p.0[0] - x).abs() < 4.0 && (p.0[1] - 40.0).abs() < 4.0)
    };
    let out = Route::on_roads(&c, &exits, &travel, false).expect("a way out");
    assert!(by(&out, 80.0) && !by(&out, 20.0), "out up the east side");
    let home = Route::on_roads(&c, &exits, &travel, true).expect("a way home");
    assert!(
        by(&home, 20.0) && !by(&home, 80.0),
        "home down the west side"
    );
}

/// Each kind's lanes (`lane_off`), right of its middle line the way a car goes: a street's and a
/// lane's as ever; an avenue's two each way between its median and its kerbs; a one-way street's
/// and a ramp's down the middle; a motorway carriageway's out from its pair, whichever way its
/// points run.
#[test]
fn each_kind_has_its_lanes() {
    use crate::travel::{Graph, OneWay, RoadKind};
    let mut avenue = road_raw(
        &[[0.0, 100.0], [100.0, 100.0]],
        RoadKind::Avenue,
        OneWay::Both,
    );
    avenue.width = 14.0;
    let mut lane = road_raw(
        &[[0.0, 120.0], [100.0, 120.0]],
        RoadKind::Lane,
        OneWay::Both,
    );
    lane.width = 6.0;
    let mut east = road_raw(
        &[[0.0, 0.0], [100.0, 0.0]],
        RoadKind::Motorway,
        OneWay::Along,
    );
    let mut west = road_raw(
        &[[0.0, 9.0], [100.0, 9.0]],
        RoadKind::Motorway,
        OneWay::Against,
    );
    east.width = 9.0;
    west.width = 9.0;
    let g = Graph::build(&[
        road_raw(
            &[[0.0, 50.0], [100.0, 50.0]],
            RoadKind::Street,
            OneWay::Both,
        ),
        lane,
        avenue,
        road_raw(
            &[[0.0, 140.0], [100.0, 140.0]],
            RoadKind::Street,
            OneWay::Against,
        ),
        road_raw(
            &[[0.0, 160.0], [100.0, 160.0]],
            RoadKind::Ramp,
            OneWay::Along,
        ),
        east,
        west,
    ]);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    for along in [true, false] {
        assert!(near(lane_off(&g, 0, 0, along), LANE));
        assert!(near(lane_off(&g, 1, 0, along), TIGHT_LANE));
        // (Its median's half and its two lanes' 2.175 m: the kerbs 5.65 m out.)
        assert!(near(lane_off(&g, 2, 0, along), 1.3 + 2.175 * 1.5));
        assert!(near(lane_off(&g, 2, 1, along), 1.3 + 2.175 * 0.5));
        assert!(near(lane_off(&g, 2, 5, along), 1.3 + 2.175 * 0.5));
        assert!(near(lane_off(&g, 3, 0, along), 0.0));
        assert!(near(lane_off(&g, 4, 0, along), 0.0));
    }
    // (The eastbound's pair on its left going east, the +z side (its right is -z: `right_of`):
    // its outer lane right of its middle, its inner left; the westbound's, going west, its pair on
    // its left as well. Traffic on the right.)
    assert_eq!(g.inside[5], 1);
    assert_eq!(g.inside[6], -1);
    assert!(near(lane_off(&g, 5, 0, true), 1.3));
    assert!(near(lane_off(&g, 5, 1, true), -2.2));
    assert!(near(lane_off(&g, 6, 0, false), 1.3));
    assert!(near(lane_off(&g, 6, 1, false), -2.2));
    // (Into a driveway or out of one: `TIGHT_LANE` on a street, the outer lane on an avenue, the
    // middle of a one-way street.)
    assert!(near(kerb_lane(&g.roads[0]), TIGHT_LANE));
    assert!(near(kerb_lane(&g.roads[2]), 1.3 + 2.175 * 1.5));
    assert!(near(kerb_lane(&g.roads[3]), 0.0));
}

/// A way along roads cars always drove (two-way streets and lanes) is laid as it always was: its
/// own points, each `lane_on` right of its road's middle.
#[test]
fn a_classic_way_keeps_its_points_and_lanes() {
    use crate::travel::{Graph, OneWay, RoadKind};
    let mut lane = road_raw(&[[50.0, 0.0], [50.0, 60.0]], RoadKind::Lane, OneWay::Both);
    lane.width = 6.0;
    let g = Graph::build(&[
        road_raw(&[[0.0, 0.0], [50.0, 0.0]], RoadKind::Street, OneWay::Both),
        lane,
    ]);
    let a = g.nearest([5.0, 0.0], 5.0, Mode::Car).unwrap();
    let b = g.nearest([50.0, 55.0], 5.0, Mode::Car).unwrap();
    let path = g.path(a, b, Mode::Car, 16.0).unwrap();
    let pts: Vec<[f32; 2]> = path.pts.iter().map(|p| p.0).collect();
    let line = LaneLine::new(&g, pts.clone(), path.roads.clone());
    assert_eq!(line.pts, pts);
    let offs: Vec<f32> = path.pts.iter().map(|p| lane_on(p.1, p.2)).collect();
    assert_eq!(line.offs, offs);
}

/// Off a motorway's carriageway by a ramp (a merge: no box), a car's lane eases from the
/// carriageway's outer lane to the ramp's middle over `TAPER` m of the ramp, never in a step.
#[test]
fn a_ramp_eases_out_of_the_carriageways_lane() {
    use crate::travel::{Graph, OneWay, RoadKind};
    let mut east = road_raw(
        &[[0.0, 0.0], [200.0, 0.0]],
        RoadKind::Motorway,
        OneWay::Along,
    );
    east.width = 9.0;
    let ramp = road_raw(
        &[[50.0, 0.0], [70.0, 6.0], [150.0, 6.0]],
        RoadKind::Ramp,
        OneWay::Along,
    );
    let g = Graph::build(&[east, ramp]);
    assert_eq!(g.merge_nodes().count(), 1);
    let a = g.nearest([5.0, 0.0], 5.0, Mode::Car).unwrap();
    let b = g.nearest([140.0, 6.0], 5.0, Mode::Car).unwrap();
    let path = g.path(a, b, Mode::Car, 16.0).unwrap();
    let pts: Vec<[f32; 2]> = path.pts.iter().map(|p| p.0).collect();
    let line = LaneLine::new(&g, pts, path.roads.clone());
    let outer = lane_off(&g, 0, 0, true);
    assert!(outer.abs() > 1.0);
    let mut s = 0.0;
    for k in 1..line.pts.len() {
        let step = crate::travel::dist(line.pts[k - 1], line.pts[k]);
        s += step;
        let (was, now) = (line.offs[k - 1], line.offs[k]);
        assert!(
            (now - was).abs() <= outer.abs() / TAPER * step + 1e-3,
            "a step at {:?}: {was} to {now}",
            line.pts[k]
        );
        // (On the carriageway in its lane; along the ramp past the taper, in its middle.)
        if line.pts[k][0] < 49.0 {
            assert!((now - outer).abs() < 1e-4, "{:?}: {now}", line.pts[k]);
        }
        if s > 50.0 + TAPER + 1.0 {
            assert!(now.abs() < 1e-4, "{:?}: {now}", line.pts[k]);
        }
    }
}

#[test]
fn two_turned_round_one_backing_up_behind_the_other_both_back_up_clear() {
    // Two cars turned round in the same tick (`unjam`), both to back up west along the street's
    // lane, B a body's length and a little behind A, in the ground A backs over: B backs up out of
    // it (kept off A only by A's body, `guard`), and A after it, never nearer each other than they
    // started. Kept off each other's ground as well, each waited for the other at the start of its
    // way back for good (Oakton).
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[],"households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    // (Each on its way east along the street's lane, B's a little behind A's.)
    let behind = 4.4 + GAP - 0.02;
    let way = |x0: f32| {
        let mut legs = Legs::default();
        for k in 0..=80 {
            legs.push_lane(
                [x0 + k as f32 * 2.0, 30.0 + TIGHT_LANE],
                5.0,
                0.0,
                Some(LANE),
            );
        }
        legs.timed(true, true)
    };
    let at = |r: &Route, x: f32| r.points.iter().find(|p| p.0[0] >= x - 1e-3).unwrap().2;
    let rp = w.travel.graph.near([100.0, 30.0], ROAD_REACH, 1, Mode::Car)[0];
    let mut cars = Vec::new();
    for (x0, back) in [(20.0, 70.0), (20.0 - behind, 60.0 - behind)] {
        let had = way(x0);
        let d = Detour {
            home: false,
            from: at(&had, 100.0 - (20.0 - x0)),
            back: at(&had, back),
            avoid: rp.edge,
            same: false,
            mouth: None,
        };
        let mut k = car([20.0, 10.0], 0.0, 30.0);
        k.route = Some((
            false,
            k.detoured(&w.exits, &w.travel, false, &d, &had)
                .expect("a way on"),
        ));
        k.detour = Some(d);
        k.progress = 0.01;
        k.state = CarState::Leaving;
        let (p, yaw, _) = k.route.as_ref().unwrap().1.at(k.progress);
        k.shown = Some((p, yaw, true, 0));
        k.stall = (k.progress, 0);
        cars.push(k);
    }
    w.cars = cars;
    let gap = |w: &World| {
        w.cars[0]
            .shown_rect()
            .unwrap()
            .gap(&w.cars[1].shown_rect().unwrap())
    };
    let start = gap(&w);
    assert!(start < GAP + 0.05, "B starts just behind A ({start:.2} m)");
    let backing = |w: &World, c: usize| {
        let k = &w.cars[c];
        k.route.as_ref().unwrap().1.at(k.progress + 1.0).2
    };
    for i in 0..crate::drive_secs(120.0) {
        if !backing(&w, 0) && !backing(&w, 1) {
            break;
        }
        // (Their ground as `unjam` has it each tick.)
        w.traffic.turning = (w.cars.iter().enumerate())
            .filter_map(|(c, k)| backing_ground(c, k))
            .collect();
        drill::step(&mut w);
        assert!(
            gap(&w) >= start - 1e-3,
            "nearer each other at tick {i}: {:.2} m",
            gap(&w)
        );
        if i == crate::drive_secs(2.0) {
            assert!(w.cars[1].progress >= 1.0, "B never backed up");
        }
    }
    assert!(
        !backing(&w, 0) && !backing(&w, 1),
        "not both backed up and on their way"
    );
}

#[test]
fn a_taxi_parked_beside_the_road_is_not_turned_round() {
    // A work taxi parked up on the pavement (`park_beside`) is in nobody's lane: `unjam` doesn't
    // turn it round (it would back up along the pavement); in its lane it has the room to.
    let road: Vec<String> = (0..=199).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":200,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":199.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[],"households":[],"objects":[],"sims":[],"cars":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    let mut legs = Legs::default();
    for k in 0..=80 {
        legs.push_lane(
            [20.0 + k as f32 * 2.0, 30.0 + TIGHT_LANE],
            5.0,
            0.0,
            Some(LANE),
        );
    }
    let mut k = car([20.0, 10.0], 0.0, 30.0);
    k.route = Some((false, legs.timed(true, true)));
    k.progress = 40.0;
    k.state = CarState::Leaving;
    let (p, yaw, _) = k.route.as_ref().unwrap().1.at(k.progress);
    k.shown = Some((p, yaw, true, 0));
    w.cars = vec![k];
    assert_ne!(
        turn_round(&w, 0).err(),
        Some("no room"),
        "in its lane it has room"
    );
    w.cars[0].shift = park_shift(w.cars[0].wid);
    assert_eq!(turn_round(&w, 0).err(), Some("no room"));
}

/// A car leaving along a straight street, turned round back along it.
fn turned_round_on_a_straight_road() -> World {
    let road: Vec<String> = (0..=99).map(|x| format!("[{x}.5,30]")).collect();
    let town = format!(
        r#"{{"width":100,"depth":60,
            "exits":[{{"x":0.5,"z":30,"kind":"road"}},{{"x":99.5,"z":30,"kind":"road"}}],
            "roads":[{{"points":[{}],"width":7,"kind":"street","ends":["out","out"]}}],
            "plots":[{{"name":"Home","x":10,"z":10,"w":10,"d":10,"entry":[15.5,19.5]}}],
            "households":[{{"name":"Ash","plot":0,"player":true}}],
            "objects":[],"sims":[]}}"#,
        road.join(",")
    );
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    let mut k = car([15.5, 22.0], 0.0, 30.0);
    k.household = 0;
    k.state = CarState::Leaving;
    let plain = Route::on_roads(&k, &w.exits, &w.travel, false).expect("plain way");
    let rp = w.travel.graph.near([60.0, 30.0], ROAD_REACH, 1, Mode::Car)[0];
    let d = Detour {
        home: false,
        from: plain.ticks() * 0.6,
        back: plain.ticks() * 0.2,
        avoid: rp.edge,
        same: false,
        mouth: None,
    };
    k.route = Some((false, plain));
    w.cars = vec![k];
    turned_round(&mut w, 0, d);
    w
}

#[test]
fn a_car_that_gave_up_its_turn_round_loads_at_the_same_spot() {
    let mut w = turned_round_on_a_straight_road();
    // Advance halfway along the backing-up segment, then give up the turn round.
    w.cars[0].progress = 5.0;
    let at_give_up = w.cars[0].route.as_ref().unwrap().1.at(5.0).0;
    assert!(give_up_turn(&mut w, 0));
    let after_give_up = w.cars[0].route.as_ref().unwrap().1.at(w.cars[0].progress).0;
    assert!(
        crate::travel::dist(at_give_up, after_give_up) < 0.3,
        "stays where it stood: {at_give_up:?} vs {after_give_up:?}"
    );
    let saved = w.save_json();
    let mut loaded = World::from_save_json(CONTENT, &saved).unwrap();
    let prog = loaded.cars[0].progress;
    let at_load = loaded.cars[0]
        .route(&loaded.exits, Some(&loaded.travel), false)
        .at(prog)
        .0;
    assert!(
        crate::travel::dist(after_give_up, at_load) < 0.3,
        "loads at the same spot: {after_give_up:?} vs {at_load:?}"
    );
}

#[test]
fn a_car_at_the_end_of_its_reverse_segment_can_give_up_its_turn_round() {
    let mut w = turned_round_on_a_straight_road();
    // Position the car on the final tick of its reverse stretch (`at(t).2 && !at(t + 1).2`).
    let end_rev = {
        let r = &w.cars[0].route.as_ref().unwrap().1;
        let first_fwd = r.first_forward().unwrap();
        (first_fwd - 0.5).max(1.0)
    };
    w.cars[0].progress = end_rev;
    {
        let r = &w.cars[0].route.as_ref().unwrap().1;
        assert!(r.at(end_rev).2 && !r.at(end_rev + 1.0).2);
    }
    assert!(give_up_turn(&mut w, 0));
    let r = &w.cars[0].route.as_ref().unwrap().1;
    assert!(
        !r.at(w.cars[0].progress).2,
        "advances onto forward segment so it is not stuck at the reverse boundary"
    );
}

/// A road of `main` along x (z = 60) and one of `side` up z (x = 100) meeting it at (100, 60):
/// across it to the south too (`cross`: a crossroads), else a T. Every end a way out of town;
/// `extra` the town file's further parts (its sims, its plots).
fn junction(main: &str, side: &str, cross: bool, extra: &str) -> World {
    let along: Vec<String> = (0..=199).map(|x| format!("[{x}.5,60]")).collect();
    let z0 = if cross { 0 } else { 61 };
    let mut up: Vec<String> = (z0..=119).map(|z| format!("[100,{z}.5]")).collect();
    if !cross {
        up.insert(0, "[100,60]".into());
    }
    let ends = if cross { "out" } else { "join" };
    let town = format!(
        r#"{{"width":200,"depth":120,
            "exits":[[0.5,60],[199.5,60],[100,0.5],[100,119.5]],
            "roads":[{{"points":[{}],"width":7,"kind":"{main}","ends":["out","out"]}},
                     {{"points":[{}],"width":7,"kind":"{side}","ends":["{ends}","out"]}}],
            "households":[],"objects":[],"cars":[],{extra}}}"#,
        along.join(","),
        up.join(","),
    );
    World::from_json(CONTENT, &town, 1).unwrap()
}

/// What `stream` saw of the drill.
#[derive(Default)]
struct Seen {
    /// When each car turned off the main road (by its index), and when it was first past x = 100.
    off_main: Vec<Option<u64>>,
    past: Vec<Option<u64>>,
    /// Whether each car laid a way out round one turning left (`PassBy`, on the right), and how far
    /// right of the main road's middle its middle went at most (m, going east: south of z = 60).
    passed: Vec<bool>,
    out_most: Vec<f32>,
    /// How many ticks each car stood still.
    still: Vec<u64>,
}

/// Drives `w` (`drill::step`) with a stream coming west along the main road (`junction`), a car
/// as soon as the one before is clear of the road's end, for 40 s of drive time (and a few on their way already, but by `skip`), till
/// everyone's gone (at most 240 s): no two cars' bodies ever overlap, everyone gets through, and
/// every claim is let go.
fn stream(w: &mut World, skip: &[f32], mut each: impl FnMut(&World)) -> Seen {
    let mut x = 190.0f32;
    while x > 105.0 {
        if skip.iter().all(|s| (x - s).abs() > 4.0) {
            drill::add_on(w, [x, 60.0], [2.0, 60.0], 0.0).unwrap();
        }
        x -= 9.0;
    }
    let mut seen = Seen::default();
    for i in 0..crate::drive_secs(240.0) {
        if i > crate::drive_secs(40.0) && w.cars.iter().all(|k| k.state == CarState::Away) {
            break;
        }
        // (One coming in once the one before is clear of the road's end.)
        let clear = w.cars.iter().all(|k| {
            k.shown
                .is_none_or(|s| crate::travel::dist(s.0, [199.0, 60.0]) > 8.0)
        });
        if clear && i < crate::drive_secs(40.0) {
            drill::add_on(w, [199.0, 60.0], [2.0, 60.0], 0.0).unwrap();
        }
        let was: Vec<f32> = w.cars.iter().map(|k| k.progress).collect();
        drill::step(w);
        each(w);
        let n = w.cars.len();
        seen.off_main.resize(n, None);
        seen.past.resize(n, None);
        seen.passed.resize(n, false);
        seen.out_most.resize(n, 0.0);
        seen.still.resize(n, 0);
        let bodies: Vec<(usize, Rect)> = (w.cars.iter().enumerate())
            .filter(|(_, k)| k.state == CarState::Leaving)
            .filter_map(|(c, k)| Some((c, k.shown_rect()?)))
            .collect();
        for (k, (c, a)) in bodies.iter().enumerate() {
            for (o, b) in &bodies[k + 1..] {
                assert!(a.gap(b) > 0.0, "cars {c} and {o} overlap at tick {i}");
            }
            let at = a.at;
            if (at[1] - 60.0).abs() > 5.0 {
                seen.off_main[*c].get_or_insert(i);
            }
            if at[0] > 100.0 {
                seen.past[*c].get_or_insert(i);
            }
            if w.cars[*c].pass_by.is_some_and(|p| p.off > 0.0) {
                seen.passed[*c] = true;
            }
            if at[0] < 100.0 - 4.0 && (at[1] - 60.0).abs() < 5.0 {
                seen.out_most[*c] = seen.out_most[*c].max(60.0 - at[1]);
            }
            if was
                .get(*c)
                .is_some_and(|&t| w.cars[*c].progress <= t + 1e-4)
            {
                seen.still[*c] += 1;
            }
        }
    }
    assert!(w.cars.iter().all(|k| k.state == CarState::Away), "all gone");
    assert_eq!(w.traffic.claims_out(), (0, 0), "every claim let go");
    seen
}

/// Whether car `b` is ahead of car `a` (further east) while `a` is still on the main road
/// (`junction`), not yet turned off it.
fn ahead(w: &World, b: usize, a: usize) -> bool {
    match (w.cars[a].shown, w.cars[b].shown) {
        (Some(pa), Some(pb)) => (pa.0[1] - 60.0).abs() < 1.5 && pb.0[0] > pa.0[0] + 1.0,
        _ => false,
    }
}

/// A car turning left across a stream coming the other way takes its turn through the box in the
/// order it asked (`traffic::Traffic::begin`), not after the whole stream: the car going straight
/// behind it is held up only that long. On a 7 m street it doesn't go round it: on its right is
/// the sidewalk, its furniture where the game can't see it (`pass_stands`). Two turning left from
/// either side, with others going straight behind them, all get through: nobody waits for good.
#[test]
fn on_a_street_a_car_waiting_to_turn_left_holds_up_the_one_behind_only_for_its_turn() {
    let mut w = junction("street", "street", true, r#""plots":[],"sims":[]"#);
    assert!(w.travel.signals.iter().any(|s| s.lit), "a lit crossroads");
    // (East along z = 60, A turning left (north) and B going on straight behind it, then C and D
    // the same; a stream coming west, E among it turning left (south).)
    let a = drill::add_on(&mut w, [40.0, 60.0], [100.0, 115.0], 0.0).unwrap();
    let b = drill::add_on(&mut w, [30.0, 60.0], [195.0, 60.0], 0.0).unwrap();
    let c = drill::add_on(&mut w, [20.0, 60.0], [100.0, 115.0], 0.0).unwrap();
    let d = drill::add_on(&mut w, [10.0, 60.0], [195.0, 60.0], 0.0).unwrap();
    let e = drill::add_on(&mut w, [160.0, 60.0], [100.0, 5.0], 0.0).unwrap();
    let mut by = false;
    let seen = stream(&mut w, &[160.0], |w| by |= ahead(w, b, a));
    assert!(!by, "B never gets by A waiting to turn");
    assert!(
        seen.passed.iter().all(|&p| !p),
        "nobody goes round on a street"
    );
    assert!(
        seen.still[b] < crate::drive_secs(8.0),
        "B held up {} ticks",
        seen.still[b]
    );
    for k in [c, d, e] {
        assert!(
            seen.off_main[k].is_some() || seen.past[k].is_some(),
            "car {k} through"
        );
    }
}

/// On a country road (no sidewalk, its verge open) a car going on straight comes up behind one
/// waiting to turn left across a stream coming the other way and goes by it on its right, partly
/// on the verge, back into its lane past it; and one turning right there turns from beside it. The
/// one turning left still turns, in its turn.
#[test]
fn on_a_country_road_cars_go_by_one_waiting_to_turn_left_on_its_right() {
    for (cross, to) in [(false, [195.0, 60.0]), (true, [100.0, 5.0])] {
        let mut w = junction("country", "country", cross, r#""plots":[],"sims":[]"#);
        assert!(!w.travel.signals.iter().any(|s| s.lit), "it gives way");
        let a = drill::add_on(&mut w, [40.0, 60.0], [100.0, 115.0], 0.0).unwrap();
        let b = drill::add_on(&mut w, [26.0, 60.0], to, 0.0).unwrap();
        let mut by = false;
        let seen = stream(&mut w, &[], |w| by |= ahead(w, b, a));
        assert!(seen.off_main[a].is_some(), "A turned");
        assert!(seen.passed[b], "B went round A");
        assert!(by, "B by A before A turned (cross {cross})");
        // (Out on the right no further than its edge's verge: its middle on the asphalt.)
        let most = seen.out_most[b];
        assert!(
            most > 2.5 && most < 3.5,
            "B {most:.2} m right of the middle"
        );
    }
}

/// Nobody goes round one waiting to turn left on its right where someone stands on the verge
/// there: the car behind waits, as ever.
#[test]
fn nobody_goes_round_on_the_right_through_someone_on_the_verge() {
    let sims = r#""plots":[],"sims":[{"name":"Ada","x":86.0,"z":56.0}]"#;
    let mut w = junction("country", "country", false, sims);
    let a = drill::add_on(&mut w, [40.0, 60.0], [100.0, 115.0], 0.0).unwrap();
    let b = drill::add_on(&mut w, [26.0, 60.0], [195.0, 60.0], 0.0).unwrap();
    let mut by = false;
    let seen = stream(&mut w, &[], |w| by |= ahead(w, b, a));
    assert!(!seen.passed[b] && !by, "B didn't go round");
}

/// At a country crossroads, cars turning left from both sides, others behind them going on
/// straight, turning right and left too: everyone gets through, no two ever overlapping, and those
/// going straight or right behind one turning left go round it.
#[test]
fn cars_going_round_those_turning_left_never_jam() {
    let mut w = junction("country", "country", true, r#""plots":[],"sims":[]"#);
    let n = [100.0, 115.0];
    let s = [100.0, 5.0];
    let e = [195.0, 60.0];
    let mut ours = Vec::new();
    for (x, to) in [(40.0, n), (28.0, e), (16.0, s), (4.0, n)] {
        ours.push(drill::add_on(&mut w, [x, 60.0], to, 0.0).unwrap());
    }
    // (And coming west, one turning left (south) among the stream, and one up from the south
    // turning left (west) across both.)
    ours.push(drill::add_on(&mut w, [160.0, 60.0], s, 0.0).unwrap());
    ours.push(drill::add_on(&mut w, [100.0, 20.0], [2.0, 60.0], 0.0).unwrap());
    let seen = stream(&mut w, &[160.0], |_| {});
    assert!(
        seen.passed[ours[1]] || seen.passed[ours[2]],
        "someone went round"
    );
}

/// How far the edge of `car`'s body is from `p` (m; below 0 inside it).
fn off_body(car: &Car, p: [f32; 2]) -> f32 {
    let (s, c) = car.yaw.sin_cos();
    let (dx, dz) = (p[0] - car.spot[0], p[1] - car.spot[1]);
    let (a, b) = (
        (dx * s + dz * c).abs() - car.len / 2.0,
        (dx * c - dz * s).abs() - car.wid / 2.0,
    );
    a.max(0.0).hypot(b.max(0.0)) + a.max(b).min(0.0)
}

#[test]
fn someone_walking_round_a_parked_car_keeps_clear_of_its_body() {
    // In the middle of a tile's column, 1.8 m wide: it covered only that column at half a tile
    // each way, and those passing walked 0.4 m into its sides.
    let town = TOWN.replace(r#""x":34.0,"z":3.0"#, r#""x":34.5,"z":3.0"#);
    let mut w = World::from_json(CONTENT, &town, 1).unwrap();
    w.autonomy = false;
    for s in &mut w.sims {
        s.job = None;
    }
    // Bo, along its side from its street end to beside its back.
    w.sims[1].pos = [33.5, 7.5];
    let to = [33.5, 0.5];
    w.apply(crate::Command::MoveTo {
        sim: 1,
        x: to[0],
        z: to[1],
    })
    .unwrap();
    let mut closest = f32::INFINITY;
    for _ in 0..secs(60.0) {
        w.tick_once();
        closest = closest.min(off_body(&w.cars[0], w.sims[1].pos));
    }
    assert!(
        crate::travel::dist(w.sims[1].pos, to) < 0.5,
        "never got round it"
    );
    assert!(closest >= BODY * 0.8, "came within {closest:.2} m of it");
}

#[test]
fn a_slanted_car_takes_up_the_tiles_under_its_corners() {
    // A bay on a bend, 40° off square: at half a tile each way of a box square to the grid, its
    // corners stuck out up to 1.6 m over free tiles. Now only a corner's tip does, its shrunk
    // corner's diagonal (a quarter metre each way).
    let town = TOWN.replace(
        r#""x":34.0,"z":3.0,"yaw":0.0"#,
        r#""x":34.5,"z":3.0,"yaw":0.7"#,
    );
    let w = World::from_json(CONTENT, &town, 1).unwrap();
    let car = &w.cars[0];
    let taken = car.body_tiles(car.spot, car.yaw, super::parts::BODY_DEEP);
    let mut deepest: f32 = 0.0;
    for i in 0..=40 {
        for j in 0..=40 {
            let p = car.local(
                car.len * (i as f32 / 40.0 - 0.5),
                car.wid * (j as f32 / 40.0 - 0.5),
            );
            if !taken.contains(&(p[0].floor() as i32, p[1].floor() as i32)) {
                deepest = deepest.max(-off_body(car, p));
            }
        }
    }
    assert!(
        deepest <= BODY * 1.45,
        "{deepest:.2} m of it over free tiles"
    );
}

#[test]
fn a_car_pulling_over_is_drawn_turned_into_the_move() {
    let mut car = World::from_json(CONTENT, TOWN, 1).unwrap().cars[0].clone();
    // A tick of `side` m to its right while `along` m on (facing +z), `n` times over.
    let run = |car: &mut Car, along: f32, side: f32, n: usize| {
        for _ in 0..n {
            let was = car.shown.map(|s| s.0);
            let at = was.unwrap_or([0.0, 0.0]);
            car.shown = Some(([at[0] + side, at[1] + along], 0.0, along != 0.0, 0));
            car.shift += side;
            super::bodies::steer(car, was);
        }
        car.steer
    };
    car.shown = Some(([0.0, 0.0], 0.0, true, 0));
    let on = (0.05f32 / 0.5).atan();
    assert!(
        (run(&mut car, 0.5, 0.05, 40) - on).abs() < 1e-4,
        "on the move, its way's angle"
    );
    assert!(
        run(&mut car, 0.5, 0.0, 40).abs() < 1e-6,
        "and back once it's done"
    );
    assert!(
        (run(&mut car, -0.5, 0.05, 40) + on).abs() < 1e-4,
        "backing, the other way"
    );
    run(&mut car, 0.5, 0.0, 40);
    assert!(
        (run(&mut car, 0.0, 0.02, 40) - 0.25).abs() < 1e-4,
        "standing, as far as a car steers"
    );
    let first = {
        let mut c = car.clone();
        run(&mut c, 0.5, 0.0, 40);
        run(&mut c, 0.5, 0.05, 1)
    };
    assert!(
        first > 0.0 && first < on,
        "it turns into it over a few ticks: {first}"
    );
}
