//! The cars' tests: bodies, doors, paint, rows, ways, a house's car, the car part of the built dump and the pose of a
//! ride, and the meshes, parked cars, doors, garages and ways held to their golden (`cars.json`, recorded once).

use super::way::{Way, WayPose, pose_on_way, way_of};
use super::*;
use crate::geometry::{Geo, Indices, MeshOptions};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::testing::{check_golden, public_file};
use serde_json::Value;

fn golden() -> &'static Value {
    static G: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    G.get_or_init(|| serde_json::from_str(include_str!("../../tests/golden/cars.json")).unwrap())
}

fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
    Rect { x, z, w, d }
}

fn rect_of(v: &Value) -> Rect {
    rect(
        v["x"].as_f64().unwrap(),
        v["z"].as_f64().unwrap(),
        v["w"].as_f64().unwrap(),
        v["d"].as_f64().unwrap(),
    )
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

/// serde_json reads a float to within an ulp of the golden's (no `float_roundtrip`): held to 1e-12 relative.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * b.abs().max(1.0)
}

fn all_near(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(*a, *b))
}

/// A car's mesh as `mesh_data` has it, painted by `paint`.
fn mesh(paint: impl FnOnce(&mut Painter)) -> crate::geometry::MeshData {
    let mut p = Painter::new(Geo::new());
    p.at(0.0, 0.0, 0.0, 0.0);
    paint(&mut p);
    p.geo.mesh_data(MeshOptions {
        colors: true,
        cut: false,
    })
}

// ---- carBodies ----

fn careers() -> Value {
    serde_json::from_str(&public_file("content/careers.json")).unwrap()
}

#[test]
fn the_bodies_are_contents_in_its_order_and_of_its_size() {
    let careers = careers();
    let bodies = careers["carBodies"].as_array().unwrap();
    assert_eq!(
        CARS.iter().map(|b| b.id).collect::<Vec<_>>(),
        bodies
            .iter()
            .map(|b| b["id"].as_str().unwrap())
            .collect::<Vec<_>>()
    );
    for (k, b) in bodies.iter().enumerate() {
        assert_eq!([CARS[k].len, CARS[k].wid], [num(&b["len"]), num(&b["wid"])]);
    }
    // (The town's own pick among the first, the family cars, as before there were more.)
    assert_eq!(
        CARS[..FAMILY_CARS].iter().map(|b| b.id).collect::<Vec<_>>(),
        ["saloon", "hatchback", "suv", "estate"]
    );
}

#[test]
fn every_fields_and_tracks_car_is_a_body_from_a_grade_there_is() {
    let careers = careers();
    let bodies: Vec<&str> = careers["carBodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].as_str().unwrap())
        .collect();
    let grades: Vec<&str> = careers["grades"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    for c in careers["careerCategories"].as_array().unwrap() {
        assert!(c.get("car").is_some());
        let tracks = c["tracks"].as_array().unwrap().iter().map(|t| &t["car"]);
        for map in std::iter::once(&c["car"]).chain(tracks) {
            for (g, b) in map.as_object().into_iter().flatten() {
                assert!(grades.contains(&g.as_str()));
                assert!(bodies.contains(&b.as_str().unwrap()));
            }
        }
    }
    for g in careers["grades"].as_array().unwrap() {
        assert!(
            g.get("carAge")
                .is_none_or(|a| ["old", "used", "new"].contains(&a.as_str().unwrap()))
        );
    }
}

#[test]
fn the_bodies_are_drawn_within_their_size_on_the_ground() {
    for body in &CARS {
        for age in 0..3 {
            let m = mesh(|p| paint_car(p, body, "#808080", false, true, age));
            let pos = &m.positions;
            let (mut x0, mut x1, mut y0, mut z0, mut z1) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for v in pos.chunks(3) {
                (x0, x1, y0) = (x0.min(v[0]), x1.max(v[0]), y0.min(v[1]));
                (z0, z1) = (z0.min(v[2]), z1.max(v[2]));
            }
            let (w, l) = (f64::from(x1 - x0), f64::from(z1 - z0));
            // (Its mirrors stand out of its width, as a real car's do: 0.12 m each side.)
            assert!(w <= body.wid + 2.0 * 0.12 + 0.05, "{} wide {w}", body.id);
            // (Its bumpers and plates out of its length, as the family cars' always were: 0.2 m at most.)
            assert!(l <= body.len + 0.2, "{} long {l}", body.id);
            assert!(l > body.len - 0.15);
            // (The wheels' dark arches reach a little under the ground, out of sight, as they always did.)
            assert!(f64::from(y0) >= -0.071);
        }
    }
}

#[test]
fn the_side_profiles_are_convex_and_the_doors_on_the_sides() {
    for body in &CARS {
        let low = body.low;
        for i in 0..low.len() {
            let (a, b, c) = (low[i], low[(i + 1) % low.len()], low[(i + 2) % low.len()]);
            let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
            assert!(cross > 0.0, "{}", body.id);
        }
        let [br, bf, ..] = body.cabin;
        for d in 0..DOORS {
            let door = car_door(body, d);
            // Hinged at their front edge, their back edge behind it, within the cab's length.
            assert!(door.hinge > door.rear_belt);
            assert!(door.hinge > door.rear_low);
            assert!(door.hinge <= bf + 1e-6);
            assert!(door.rear_belt >= br - 1e-6);
            assert!(door.sill < body.cabin[4]);
        }
    }
}

#[test]
fn a_point_is_in_a_car_where_its_box_seen_from_above_holds_it_however_it_is_turned() {
    let mut rand = 7.0f64;
    let mut next = || {
        rand = (rand * 16807.0) % 2147483647.0;
        (rand / 2147483647.0) * 2.0 - 1.0
    };
    let mut ins = 0;
    for body in &CARS {
        for _ in 0..4000 {
            let pose = CarPose {
                x: 30.0 * next(),
                z: 30.0 * next(),
                yaw: std::f64::consts::PI * next(),
            };
            // Round its corners, mostly: just in and just out.
            let (x, z) = (
                pose.x + next() * (body.len / 2.0 + 0.3),
                pose.z + next() * (body.len / 2.0 + 0.3),
            );
            let (dx, dz, s, c) = (
                x - pose.x,
                z - pose.z,
                pmath::sin(pose.yaw),
                pmath::cos(pose.yaw),
            );
            let in_box = (dx * s + dz * c).abs() < body.len / 2.0
                && (dx * c - dz * s).abs() < body.wid / 2.0;
            assert_eq!(in_car(body, &pose, x, z), in_box);
            if in_box {
                ins += 1;
            }
        }
    }
    assert!(ins > 1000);
}

// ---- carDoors ----

/// sim-core's private `const NAME: f32 = X;` of `cars/mod.rs`.
fn sim_const(name: &str) -> f64 {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim-core/src/cars/mod.rs"),
    )
    .unwrap();
    let line = src
        .lines()
        .find(|l| l.starts_with(&format!("const {name}: f32 = ")))
        .unwrap_or_else(|| panic!("no const {name}"));
    line.split('=')
        .nth(1)
        .unwrap()
        .trim()
        .trim_end_matches(';')
        .parse()
        .unwrap()
}

/// A row of `n` cars of `body` nose in, 3 m apart along x (as a car park's bays), facing +z or turned `yaw`.
fn row(body: usize, n: usize, yaw: f64) -> Vec<CarAt> {
    let (len, wid) = (CARS[body].len, CARS[body].wid);
    (0..n)
        .map(|i| CarAt {
            x: pmath::cos(yaw) * 3.0 * i as f64,
            z: -pmath::sin(yaw) * 3.0 * i as f64,
            yaw,
            len,
            wid,
        })
        .collect()
}

/// How far out from its side (m) door `d`'s rear edge reaches, opened `deg`.
fn reach(body: usize, d: usize, deg: f64) -> f64 {
    let Door {
        hinge,
        rear_belt,
        rear_low,
        ..
    } = car_door(&CARS[body], d);
    (hinge - rear_belt.min(rear_low)) * pmath::sin((deg * std::f64::consts::PI) / 180.0)
}

#[test]
fn the_doors_keep_to_the_simulations_room_and_part_way() {
    assert_eq!(DOOR_OUT, sim_const("DOOR_OUT"));
    assert_eq!(DOOR_SWING_ROOM, sim_const("SWING"));
}

#[test]
fn the_doors_open_wide_with_no_car_beside_them() {
    let cars = row(0, 1, 0.0);
    for d in 0..4 {
        assert_eq!(door_swing(&CARS[0], d, &cars[0], &cars), DOOR_OPEN);
    }
}

#[test]
fn in_a_full_row_of_bays_the_doors_open_part_way_never_into_the_next_car() {
    for body in 0..CARS.len() {
        for yaw in [0.0, 0.12, std::f64::consts::PI / 2.0 + 0.3] {
            let cars = row(body, 3, yaw);
            for d in 0..4 {
                let deg = door_swing(&CARS[body], d, &cars[1], &cars);
                assert!(deg < DOOR_OPEN);
                assert!(deg > 0.0);
                assert!(reach(body, d, deg) <= DOOR_OUT + 1e-6);
                // (The gap to the next car, 3 m apart, less the two halves.)
                assert!(reach(body, d, deg) < 3.0 - CARS[body].wid);
            }
            // At the row's end (the next car on its +x side, its right: the left doors, 0 and 2, on -x), the doors on its
            // other side open wide.
            let open: Vec<bool> = (0..4)
                .map(|d| door_swing(&CARS[body], d, &cars[0], &cars) == DOOR_OPEN)
                .collect();
            assert_eq!(open, [true, false, true, false]);
        }
    }
}

#[test]
fn a_car_ahead_or_behind_leaves_the_doors_wide() {
    let (len, wid) = (CARS[0].len, CARS[0].wid);
    let car = CarAt {
        x: 0.0,
        z: 0.0,
        yaw: 0.0,
        len,
        wid,
    };
    let ahead = [CarAt {
        x: 0.0,
        z: len + 0.5,
        yaw: 0.0,
        len,
        wid,
    }];
    for d in 0..4 {
        assert_eq!(door_swing(&CARS[0], d, &car, &ahead), DOOR_OPEN);
    }
}

// ---- carPaint ----

#[test]
fn an_old_cars_paint_is_faded_the_others_as_they_are_the_tint_paint_never() {
    assert_eq!(car_paint_colour("#1E2328", 1), "#1E2328");
    assert_eq!(car_paint_colour("#1E2328", 2), "#1E2328");
    assert_ne!(car_paint_colour("#1E2328", 0), "#1E2328");
    for age in 0..3 {
        assert_eq!(car_paint_colour(TINT_PAINT, age), TINT_PAINT);
    }
}

#[test]
fn tinted_where_white_every_body_at_every_age_in_every_paint_is_the_body_painted_so() {
    for k in 0..CARS.len() {
        for age in 0..3u8 {
            let body = |paint: &str| mesh(|p| paint_car(p, &CARS[k], paint, false, false, age));
            let white = body(TINT_PAINT);
            let colors = white.colors.clone().unwrap();
            let mut tinted = 0;
            for paint in CAR_PAINT {
                let want = body(paint);
                assert_eq!(white.positions, want.positions);
                let v = u32::from_str_radix(&car_paint_colour(paint, age)[1..], 16).unwrap();
                let tint = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
                let mut got = colors.clone();
                tinted = 0;
                for px in got.chunks_mut(4) {
                    if px[0] != 255 || px[1] != 255 || px[2] != 255 {
                        continue;
                    }
                    px[..3].copy_from_slice(&tint);
                    tinted += 1;
                }
                assert_eq!(got, want.colors.unwrap());
            }
            // (Its paint is there to be tinted.)
            assert!(tinted > 0);
        }
    }
}

// ---- houseCar ----

/// The town turned a quarter: (x, z) at (-z, x).
fn turned(r: &Rect) -> Rect {
    rect(-(r.z + r.d), r.x, r.d, r.w)
}

fn lots() -> [(Rect, Rect, i32); 4] {
    [
        (rect(0.0, 0.0, 20.0, 20.0), rect(14.6, 9.6, 3.0, 10.4), 2),
        (rect(20.0, 0.0, 18.0, 20.0), rect(33.6, 10.6, 3.0, 9.4), 2),
        (rect(0.0, 26.0, 20.0, 20.0), rect(15.6, 26.0, 3.0, 10.4), 0),
        (rect(20.0, 26.0, 18.0, 20.0), rect(32.6, 26.0, 3.0, 9.4), 0),
    ]
}

#[test]
fn the_town_cars_stand_on_the_inner_end_of_the_driveway_along_it() {
    for (plot, drive, facing) in lots() {
        let car = house_car(&plot, facing, &drive, true).unwrap();
        let CarBody { len, wid, .. } = CARS[car.body];
        assert_eq!([car.len, car.wid], [len, wid]);
        assert!((car.x - (drive.x + drive.w / 2.0)).abs() < 5e-7);
        // 0.45 m from the end away from the street (`PARK_GAP`), its length along the driveway.
        let inner = if facing == 2 {
            drive.z
        } else {
            drive.z + drive.d
        };
        assert!(((car.z - inner).abs() - (0.45 + len / 2.0)).abs() < 5e-7);
        assert!(car.z - len / 2.0 >= drive.z - 1e-6);
        assert!(car.z + len / 2.0 <= drive.z + drive.d + 1e-6);
        assert!(pmath::sin(car.yaw).abs() < 0.05);
    }
}

#[test]
fn the_town_cars_turn_a_quarter_with_their_lot() {
    for (plot, drive, facing) in lots() {
        // Its street south of it turned is west of it (1), north of it east (3).
        let f = if facing == 2 { 1 } else { 3 };
        let (a, b) = (
            house_car(&plot, facing, &drive, true).unwrap(),
            house_car(&turned(&plot), f, &turned(&drive), true).unwrap(),
        );
        assert!((b.x + a.z).abs() < 5e-7);
        assert!((b.z - a.x).abs() < 5e-7);
        assert!((b.yaw - (a.yaw - std::f64::consts::PI / 2.0)).abs() < 5e-7);
        assert_eq!([b.body, b.paint], [a.body, a.paint]);
        // On a house without one, none either way.
        assert_eq!(
            house_car(&turned(&plot), f, &turned(&drive), false).is_none(),
            house_car(&plot, facing, &drive, false).is_none()
        );
    }
}

#[test]
fn a_car_on_about_four_houses_in_five_on_the_players_always() {
    let (mut some, tries) = (0, 400);
    for i in 0..tries {
        let plot = rect(
            f64::from(i % 20) * 23.0,
            f64::from(i / 20) * 31.0,
            20.0,
            20.0,
        );
        let drive = rect(plot.x + 14.6, plot.z + 9.6, 3.0, 10.4);
        if house_car(&plot, 2, &drive, false).is_some() {
            some += 1;
        }
        assert!(house_car(&plot, 2, &drive, true).is_some());
    }
    let share = f64::from(some) / f64::from(tries);
    assert!(share > 0.7 && share < 0.9);
}

// ---- carRows ----

/// The snapshot layout as sim-core writes it, from its own constants (`snapshot.rs` `layout_json`): a layout that moves
/// fails here rather than reading the wrong floats.
fn layout() -> SnapshotLayout {
    use sim_core::snapshot as s;
    let json = serde_json::json!({
        "capacity": s::CAPACITY, "headerLen": s::HEADER_LEN, "simStride": s::SIM_STRIDE, "maxSims": sim_core::world::MAX_SIMS,
        "maxStaff": sim_core::staff::MAX_STAFF,
        "header": { "tick": 0, "day": 1, "minute": 2, "speed": 3, "simCount": 4, "structureVersion": 5, "carCount": s::header::CAR_COUNT, "lightCount": s::header::LIGHT_COUNT },
        "carBase": s::CAR_BASE, "carStride": s::CAR_STRIDE,
        "car": { "shown": s::car::SHOWN, "x": s::car::X, "z": s::car::Z, "yaw": s::car::YAW, "doors": s::car::DOORS, "kind": s::car::KIND, "kinds": { "household": s::car::HOUSEHOLD, "taxi": s::car::TAXI }, "trail": s::car::TRAIL, "trailLen": s::car::TRAIL_LEN },
        "trailBase": s::TRAIL_BASE, "trailStride": s::TRAIL_STRIDE,
        "trail": { "t": s::trail::T, "x": s::trail::X, "z": s::trail::Z, "yaw": s::trail::YAW },
    });
    serde_json::from_value(json).unwrap()
}

struct Row {
    shown: f32,
    x: f32,
    z: f32,
    yaw: f32,
    kind: f64,
}

fn snapshot(layout: &SnapshotLayout, rows: &[Row]) -> Vec<f32> {
    let mut snap = vec![0f32; layout.capacity as usize];
    let f = layout.car.as_ref().unwrap();
    snap[layout.header.car_count.unwrap() as usize] = rows.len() as f32;
    for (k, r) in rows.iter().enumerate() {
        let o = car_row_at(layout, k).unwrap();
        snap[o + f.shown as usize] = r.shown;
        snap[o + f.x as usize] = r.x;
        snap[o + f.z as usize] = r.z;
        snap[o + f.yaw as usize] = r.yaw;
        snap[o + f.kind.unwrap() as usize] = r.kind as f32;
    }
    snap
}

fn rows(layout: &SnapshotLayout) -> Vec<Row> {
    let kinds = layout.car.as_ref().unwrap().kinds.clone().unwrap();
    // Two households' cars (one parked, one driving), then two taxis (one out, one unused: not shown).
    vec![
        Row {
            shown: 1.0,
            x: 12.5,
            z: 40.2,
            yaw: 0.0,
            kind: kinds.household,
        },
        Row {
            shown: 2.0,
            x: 30.1,
            z: 55.7,
            yaw: 1.2,
            kind: kinds.household,
        },
        Row {
            shown: 2.0,
            x: 81.4,
            z: 20.9,
            yaw: -0.4,
            kind: kinds.taxi,
        },
        Row {
            shown: 0.0,
            x: 0.0,
            z: 0.0,
            yaw: 0.0,
            kind: kinds.taxi,
        },
    ]
}

#[test]
fn car_rows_fit_their_stride_after_the_residents_and_servers() {
    let l = layout();
    let f = l.car.as_ref().unwrap();
    let kinds = f.kinds.as_ref().unwrap();
    for field in [
        f.shown,
        f.x,
        f.z,
        f.yaw,
        f.doors.unwrap(),
        f.kind.unwrap(),
        f.trail.unwrap(),
        f.trail_len.unwrap(),
    ] {
        assert!(field < l.car_stride.unwrap());
    }
    assert_ne!(kinds.household, kinds.taxi);
    assert_eq!(
        l.car_base.unwrap(),
        l.header_len + crate::characters::rig::MAX_CHARACTERS as f64 * l.sim_stride
    );
    assert_eq!(
        l.max_sims + l.max_staff.unwrap_or(0.0),
        crate::characters::rig::MAX_CHARACTERS as f64
    );
}

#[test]
fn car_rows_start_a_stride_apart_from_the_cars_base() {
    let l = layout();
    for row in [0usize, 1, 7, 127] {
        assert_eq!(
            car_row_at(&l, row),
            Some((l.car_base.unwrap() + row as f64 * 8.0) as usize)
        );
    }
    assert_eq!(
        car_row_at(
            &SnapshotLayout {
                car_stride: None,
                ..l
            },
            3
        ),
        None
    );
}

#[test]
fn car_rows_read_where_each_car_is_through_the_stride() {
    let l = layout();
    let (list, f) = (rows(&l), layout().car.unwrap());
    let snap = snapshot(&l, &list);
    for (k, r) in list.iter().enumerate() {
        let o = car_row_at(&l, k).unwrap();
        assert_eq!(snap[o + f.shown as usize], r.shown);
        assert_eq!(snap[o + f.x as usize], r.x);
        assert_eq!(snap[o + f.z as usize], r.z);
        assert_eq!(snap[o + f.yaw as usize], r.yaw);
    }
}

#[test]
fn the_taxis_are_the_households_first_then_the_taxis_an_unused_one_too() {
    let l = layout();
    let mut snap = snapshot(&l, &rows(&l));
    assert_eq!(
        (0..4)
            .map(|k| car_row_is_taxi(&snap, &l, k))
            .collect::<Vec<_>>(),
        [false, false, true, true]
    );
    // Past the rows there are, none.
    assert!(!car_row_is_taxi(&snap, &l, 4));
    assert!(!car_row_is_taxi(&snap, &l, -1));
    snap[l.header.car_count.unwrap() as usize] = 2.0;
    assert!(!car_row_is_taxi(&snap, &l, 2));
    // A layout without kinds: all households'.
    let mut old = l.clone();
    old.car.as_mut().unwrap().kind = None;
    old.car.as_mut().unwrap().kinds = None;
    let snap = snapshot(&l, &rows(&l));
    assert!(!(0..4).any(|k| car_row_is_taxi(&snap, &old, k)));
}

/// A geometry's highest point and its vertex count.
fn painted(paint: impl FnOnce(&mut Painter)) -> (f32, usize) {
    let m = mesh(paint);
    (
        m.positions
            .chunks(3)
            .map(|v| v[1])
            .fold(f32::NEG_INFINITY, f32::max),
        m.positions.len() / 3,
    )
}

#[test]
fn the_taxi_wears_a_sign_on_its_roof_above_any_household_car_of_its_body() {
    let roof = CARS[TAXI_BODY].cabin[5];
    let (top, _) = painted(|p| paint_taxi(p, false, true));
    assert!(f64::from(top) > roof + 0.15);
    assert!(f64::from(top) < roof + 0.3);
}

#[test]
fn the_taxi_has_its_band_on_its_doors_when_they_are_apart_and_the_body_without_them() {
    for d in 0..4 {
        assert!(painted(|p| paint_taxi_door(p, d)).1 > 0);
    }
    assert!(painted(|p| paint_taxi(p, false, false)).1 > 0);
    assert!(painted(|p| paint_taxi(p, true, false)).1 > 0);
}

// ---- builtDump (the cars' part) ----

#[test]
fn a_car_dumped_winds_as_its_normals_say() {
    // (The gate's sample of each car: the body painted shut, with its wheels; a triangle's
    // winding follows its vertices' normal once the game's z is mirrored, so a sliver has none to speak of.)
    for body in &CARS {
        let m = mesh(|p| paint_car(p, body, "#808080", false, true, 1));
        let idx: Vec<u32> = match &m.indices {
            Indices::U16(v) => v.iter().map(|&i| u32::from(i)).collect(),
            Indices::U32(v) => v.clone(),
        };
        let at = |i: u32| {
            let i = i as usize * 3;
            [
                f64::from(m.positions[i]),
                f64::from(m.positions[i + 1]),
                -f64::from(m.positions[i + 2]),
            ]
        };
        let (mut turned, mut faces) = (0, 0);
        for t in idx.chunks(3) {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            let (u, v) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            if pmath::hypot3(n[0], n[1], n[2]) < 1e-9 {
                continue;
            }
            let i = t[0] as usize * 3;
            let facing = n[0] * f64::from(m.normals[i]) + n[1] * f64::from(m.normals[i + 1])
                - n[2] * f64::from(m.normals[i + 2]);
            faces += 1;
            if facing < 0.0 {
                turned += 1;
            }
        }
        assert_eq!((body.id, turned), (body.id, 0));
        assert!(faces > 0);
    }
}

// ---- carWay ----

fn way_from<'a>(snap: &'a [f32], n: usize) -> Way<'a> {
    Way {
        snap,
        at: 0,
        n,
        stride: 4,
        fields: client_base::snapshot_layout::TrailLayout {
            t: 0.0,
            x: 1.0,
            z: 2.0,
            yaw: 3.0,
        },
    }
}

fn flat(points: &[[f64; 4]]) -> Vec<f32> {
    points.iter().flatten().map(|&v| v as f32).collect()
}

const AHEAD: f64 = 15.0 / (1000.0 / 60.0);

fn pose(x: f64, z: f64, yaw: f64) -> WayPose {
    WayPose { x, z, yaw }
}

#[test]
fn at_normal_speed_a_car_goes_on_the_straight_line_and_on_past_the_newest() {
    let (prev, curr) = (pose(0.0, 10.0, 0.1), pose(0.5, 10.9, 0.2));
    let snap = flat(&[
        [-3.0, 0.0, 8.2, 0.0],
        [-2.0, 0.0, 9.1, 0.05],
        [-1.0, 0.0, 10.0, 0.1],
    ]);
    let way = way_from(&snap, 3);
    for alpha in [0.0, 0.25, 0.5, 0.99, 1.0, 1.4, 1.0 + AHEAD] {
        let p = pose_on_way(prev, curr, &way, 1.0, alpha - 1.0, AHEAD);
        assert!((p.x - (prev.x + (curr.x - prev.x) * alpha)).abs() < 1e-5);
        assert!((p.z - (prev.z + (curr.z - prev.z) * alpha)).abs() < 1e-5);
        assert!(
            (p.yaw - crate::characters::rig::lerp_angle(prev.yaw, curr.yaw, alpha)).abs() < 1e-5
        );
    }
    // (No way at all: the same.)
    let p = pose_on_way(prev, curr, &Way::none(), 1.0, -0.5, AHEAD);
    assert_eq!([p.x, p.z], [0.25, 10.45]);
}

#[test]
fn a_car_goes_no_further_past_the_newest_than_ahead_and_not_at_all_when_parking() {
    let (prev, curr) = (pose(0.0, 0.0, 0.0), pose(0.0, 10.0, 0.0));
    assert!((pose_on_way(prev, curr, &Way::none(), 1.0, 0.9, 0.5).z - 15.0).abs() < 1e-5);
    assert_eq!(pose_on_way(prev, curr, &Way::none(), 1.0, 0.9, 0.0).z, 10.0);
    // (And no further back than the snapshot before.)
    assert_eq!(pose_on_way(prev, curr, &Way::none(), 1.0, -3.0, 0.5).z, 0.0);
}

#[test]
fn on_past_the_newest_it_goes_on_along_the_last_stretch_at_its_speed_there() {
    // Slowing to a stop: 10 m in the step's first nine tenths, 0.1 m in its last tenth.
    let snap = flat(&[[-0.1, 0.0, 9.9, 0.0]]);
    let p = pose_on_way(
        pose(0.0, 0.0, 0.0),
        pose(0.0, 10.0, 0.0),
        &way_from(&snap, 1),
        1.0,
        0.05,
        0.05,
    );
    assert!((p.z - 10.05).abs() < 1e-4);
}

#[test]
fn a_car_follows_the_points_of_its_way_after_the_snapshot_before_and_leaves_out_those_before_it() {
    // A corner: from (0, 0) up to (0, 10) by half the step, then over to (10, 10).
    let snap = flat(&[[-3.0, 50.0, 50.0, 0.0], [-0.5, 0.0, 10.0, 0.0]]);
    let way = way_from(&snap, 2);
    let (prev, curr) = (
        pose(0.0, 0.0, 0.0),
        pose(10.0, 10.0, std::f64::consts::PI / 2.0),
    );
    let p = pose_on_way(prev, curr, &way, 1.0, -0.75, 0.0);
    assert_eq!([p.x, p.z], [0.0, 5.0]);
    let p = pose_on_way(prev, curr, &way, 1.0, -0.5, 0.0);
    assert_eq!([p.x, p.z], [0.0, 10.0]);
    let p = pose_on_way(prev, curr, &way, 1.0, -0.25, 0.0);
    assert_eq!([p.x, p.z], [5.0, 10.0]);
    assert!((p.yaw - std::f64::consts::PI / 4.0).abs() < 1e-5);
    // (Frames that missed steps: from a snapshot three steps back, which stands for the point there, to the next.)
    assert!(
        (pose_on_way(pose(0.0, -20.0, 0.0), curr, &way, 3.0, -2.75, 0.0).z - -17.0).abs() < 1e-4
    );
}

#[test]
fn a_way_is_read_from_the_snapshot_as_the_sim_lays_it_out_and_none_from_an_older_layout() {
    let l = layout();
    let (o, f) = (l.car_base.unwrap() as usize, l.car.clone().unwrap());
    let mut snap = vec![0f32; l.capacity as usize];
    snap[o + f.trail.unwrap() as usize] = 5.0;
    snap[o + f.trail_len.unwrap() as usize] = 2.0;
    let way = way_of(&snap, &l, o);
    assert_eq!(way.n, 2);
    assert_eq!(
        way.at,
        (l.trail_base.unwrap() + 5.0 * l.trail_stride.unwrap()) as usize
    );
    assert!(way_of(&snap, &SnapshotLayout { trail: None, ..l }, o).is_none());
}

/// A car's poses tick by tick through a right-angled turn (right-hand traffic, turning left: up +z, then along -x round a
/// quarter circle of radius `R`), from `s` m along its way.
const R: f64 = 9.0;
const STRAIGHT: f64 = 40.0;
fn along(s: f64) -> [f64; 3] {
    if s < STRAIGHT {
        return [0.0, s, 0.0];
    }
    let arc = (std::f64::consts::PI / 2.0) * R;
    if s < STRAIGHT + arc {
        let a = (s - STRAIGHT) / R;
        return [-R + R * pmath::cos(a), STRAIGHT + R * pmath::sin(a), -a];
    }
    [
        -R - (s - STRAIGHT - arc),
        STRAIGHT + R,
        -std::f64::consts::PI / 2.0,
    ]
}

/// The way as the sim writes it into the snapshot taken after tick `tick` (`ticks` a step): every tick of the last `back` steps.
fn way_at(s0: f64, speed: f64, tick: usize, ticks: usize) -> (WayPose, WayPose, Vec<f32>) {
    let at = |k: f64| along(s0 + k * speed);
    let back = 6;
    let mut points = Vec::new();
    for k in tick.saturating_sub(back * ticks)..tick {
        let [x, z, yaw] = at(k as f64);
        points.push([(k as f64 - tick as f64) / ticks as f64, x, z, yaw]);
    }
    let [px, pz, pyaw] = at(tick as f64 - ticks as f64);
    let [cx, cz, cyaw] = at(tick as f64);
    (pose(px, pz, pyaw), pose(cx, cz, cyaw), flat(&points))
}

fn corners(p: WayPose) -> [[f64; 2]; 4] {
    let (len, wid) = (4.4, 1.8);
    let (hx, hz) = (pmath::sin(p.yaw), pmath::cos(p.yaw));
    let (l, w) = (len / 2.0, wid / 2.0);
    [
        [p.x + hx * l + hz * w, p.z + hz * l - hx * w],
        [p.x + hx * l - hz * w, p.z + hz * l + hx * w],
        [p.x - hx * l - hz * w, p.z - hz * l + hx * w],
        [p.x - hx * l + hz * w, p.z - hz * l - hx * w],
    ]
}

/// Whether two cars' boxes overlap (separating axes).
fn overlap(a: WayPose, b: WayPose) -> bool {
    let (ca, cb) = (corners(a), corners(b));
    for pts in [&ca, &cb] {
        for k in 0..4 {
            let (p, q) = (pts[k], pts[(k + 1) % 4]);
            let (nx, nz) = (q[1] - p[1], p[0] - q[0]);
            let side = |c: &[[f64; 2]; 4]| {
                c.iter()
                    .map(|c| c[0] * nx + c[1] * nz)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                        (lo.min(v), hi.max(v))
                    })
            };
            let (pa, pb) = (side(&ca), side(&cb));
            if pa.1 < pb.0 || pb.1 < pa.0 {
                return false;
            }
        }
    }
    true
}

/// How far `p` is off the way the car drives: from the nearest point of it, to a centimetre.
fn off_way(p: WayPose) -> f64 {
    let mut best = f64::INFINITY;
    for i in 0..20000 {
        let [x, z, _] = along(f64::from(i) * 0.01);
        best = best.min(pmath::hypot(p.x - x, p.z - z));
    }
    best
}

#[test]
fn at_normal_speed_a_car_goes_round_a_bend_facing_the_way_it_goes() {
    // A step a tick, no points between (a town car at 20 ticks a second: 1.8 m a tick, round the 9 m bend a tenth of a
    // turn a tick): on the straight line between two snapshots its nose was half a tick's turn off the way it went.
    const SPEED: f64 = 1.8;
    let (mut worst, mut off) = (0.0f64, 0.0f64);
    for tick in 20..40 {
        let (prev, curr, _) = way_at(0.0, SPEED, tick, 1);
        let at = |r: f64| pose_on_way(prev, curr, &Way::none(), 1.0, r, 0.0);
        for i in 0..32 {
            let (p, q) = (
                at(-1.0 + f64::from(i) / 32.0),
                at(-1.0 + f64::from(i + 1) / 32.0),
            );
            let went = pmath::atan2(q.x - p.x, q.z - p.z);
            let yaw = crate::characters::rig::lerp_angle(p.yaw, q.yaw, 0.5);
            worst = worst.max(crate::characters::rig::wrap_angle(went - yaw).abs());
            off = off.max(off_way(p));
        }
    }
    assert!(
        worst.to_degrees() < 1.0,
        "its nose {}° off the way it goes",
        worst.to_degrees()
    );
    assert!(off < 0.02, "{off} m off its way");
}

mod super_speed {
    use super::*;
    // A car's length and 2 m apart, 0.9 m a tick (as cars go at super speed: 54 m a step).
    const TICKS: usize = 60;
    const SPEED: f64 = 0.9;
    const GAP: f64 = 4.4 + 2.0;

    fn standing() -> WayPose {
        // One standing on the road they come up, 5.7 m to the left of their way (in the other lane, and its kerb).
        pose(-5.7, 21.2, 0.0)
    }

    /// Every frame's pose of the two (64 frames a step, a step a frame), drawn the way `draw` says.
    fn frames(draw: impl Fn(bool, usize, f64) -> WayPose) -> Vec<[WayPose; 2]> {
        let mut all = Vec::new();
        for tick in [TICKS, 2 * TICKS] {
            for i in 0..=64 {
                let r = -1.0 + f64::from(i) / 64.0;
                all.push([draw(true, tick, r), draw(false, tick, r)]);
            }
        }
        all
    }

    fn along_way(front: bool, tick: usize, r: f64) -> WayPose {
        let (prev, curr, snap) = way_at(if front { 10.0 + GAP } else { 10.0 }, SPEED, tick, TICKS);
        pose_on_way(prev, curr, &way_from(&snap, snap.len() / 4), 1.0, r, 0.0)
    }

    fn straight(front: bool, tick: usize, r: f64) -> WayPose {
        let (prev, curr, _) = way_at(if front { 10.0 + GAP } else { 10.0 }, SPEED, tick, TICKS);
        pose_on_way(prev, curr, &Way::none(), 1.0, r, 0.0)
    }

    #[test]
    fn on_the_straight_line_they_cut_across_the_turn_into_the_car_standing_there() {
        // (The sim never has them into each other, nor into the one standing.)
        for k in 0..=2 * TICKS {
            let [a, b] = [10.0 + GAP + k as f64 * SPEED, 10.0 + k as f64 * SPEED].map(|s| {
                let [x, z, yaw] = along(s);
                pose(x, z, yaw)
            });
            assert!(
                !(overlap(a, b) || overlap(a, standing()) || overlap(b, standing())),
                "the sim's cars overlap at tick {k}"
            );
        }
        let drawn = frames(straight);
        assert!(
            drawn
                .iter()
                .flatten()
                .map(|&p| off_way(p))
                .fold(0.0, f64::max)
                > 5.0
        );
        assert!(
            drawn
                .iter()
                .any(|two| two.iter().any(|&c| overlap(c, standing())))
        );
    }

    #[test]
    fn along_their_ways_they_keep_to_their_lane_and_apart() {
        let drawn = frames(along_way);
        // (Between ticks on the chord of a tick's 0.9 m of arc: a centimetre off at most.)
        assert!(
            drawn
                .iter()
                .flatten()
                .map(|&p| off_way(p))
                .fold(0.0, f64::max)
                < 0.02
        );
        assert!(
            !drawn
                .iter()
                .any(|&[a, b]| overlap(a, b) || overlap(a, standing()) || overlap(b, standing()))
        );
    }

    #[test]
    fn along_their_ways_a_frame_that_missed_steps_still_follows_the_turn() {
        // (A frame every three steps, at 20 frames a second: the snapshot before is three steps back.)
        let (_, curr, snap) = way_at(10.0, SPEED, 3 * TICKS, TICKS);
        let [px, pz, pyaw] = along(10.0);
        let mut r = -3.0;
        while r <= 0.0 {
            let p = pose_on_way(
                pose(px, pz, pyaw),
                curr,
                &way_from(&snap, snap.len() / 4),
                3.0,
                r,
                0.0,
            );
            assert!(off_way(p) < 0.02);
            r += 1.0 / 16.0;
        }
    }

    #[test]
    fn a_late_snapshot_takes_them_a_ticks_way_on_at_most() {
        let ahead = AHEAD / TICKS as f64;
        let (prev, curr, snap) = way_at(10.0, SPEED, TICKS, TICKS);
        let p = pose_on_way(
            prev,
            curr,
            &way_from(&snap, snap.len() / 4),
            1.0,
            0.9,
            ahead,
        );
        assert!(pmath::hypot(p.x - curr.x, p.z - curr.z) < SPEED);
    }
}

// ---- carRide ----

#[test]
fn someone_sat_in_a_car_goes_with_it_rigidly_turned_and_all() {
    // (`residents` `tests::rides` holds the whole ride; here the carrying itself.)
    let body = &CARS[0];
    let (from, to) = (
        CarPose {
            x: 3.0,
            z: 4.0,
            yaw: 0.3,
        },
        CarPose {
            x: 9.0,
            z: -2.0,
            yaw: 1.1,
        },
    );
    let seat = (body.len * 0.05, body.wid / 2.0 - 0.5);
    let at = |car: &CarPose| {
        (
            car.x + seat.1 * pmath::cos(car.yaw) + seat.0 * pmath::sin(car.yaw),
            car.z - seat.1 * pmath::sin(car.yaw) + seat.0 * pmath::cos(car.yaw),
        )
    };
    let (x, z) = at(&from);
    let out = carried_along(body, &from, &to, x, z, 0.9).unwrap();
    let want = at(&to);
    assert!(pmath::hypot(out.x - want.0, out.z - want.1) < 1e-9);
    assert!((out.yaw - (0.9 + 0.8)).abs() < 1e-9);
    // Outside it: none.
    assert!(carried_along(body, &from, &to, from.x + 10.0, from.z, 0.0).is_none());
}

// ---- held to the golden ----

fn fnv_f32(a: &[f32]) -> u32 {
    a.iter().fold(2166136261u32, |h, v| {
        (h ^ v.to_bits()).wrapping_mul(16777619)
    })
}

fn fnv_u32(a: impl Iterator<Item = u32>) -> u32 {
    a.fold(2166136261u32, |h, v| (h ^ v).wrapping_mul(16777619))
}

#[test]
fn every_part_of_every_car_matches_the_golden_mesh() {
    let mut parts: Vec<(String, Value)> = Vec::new();
    let mut seen = 0;
    let mut check = |key: String, m: crate::geometry::MeshData| {
        let idx: Vec<u32> = match &m.indices {
            Indices::U16(v) => v.iter().map(|&i| u32::from(i)).collect(),
            Indices::U32(v) => v.clone(),
        };
        let colors = m.colors.as_ref().unwrap().iter().map(|&b| u32::from(b));
        parts.push((
            format!("/meshes/{key}"),
            serde_json::json!({
                "v": m.positions.len() / 3,
                "i": idx.len(),
                "pos": fnv_f32(&m.positions),
                "nor": fnv_f32(&m.normals),
                "uv": fnv_f32(&m.uvs),
                "idx": fnv_u32(idx.iter().copied()),
                "col": fnv_u32(colors),
                "alpha": m.vertex_alpha,
            }),
        ));
    };
    for (k, body) in CARS.iter().enumerate() {
        for age in 0..3u8 {
            for (name, apart, wheels) in [
                ("wheels", false, true),
                ("shut", false, false),
                ("apart", true, false),
            ] {
                let paint = CAR_PAINT[(k * 3 + age as usize) % CAR_PAINT.len()];
                check(
                    format!("car.{k}.{age}.{name}"),
                    mesh(|p| paint_car(p, body, paint, apart, wheels, age)),
                );
                seen += 1;
            }
            for d in 0..4 {
                let paint = CAR_PAINT[(k + d) % CAR_PAINT.len()];
                check(
                    format!("door.{k}.{age}.{d}"),
                    mesh(|p| paint_door(p, body, paint, d, age)),
                );
                seen += 1;
            }
        }
        check(
            format!("tint.{k}"),
            mesh(|p| paint_car(p, body, TINT_PAINT, false, false, 0)),
        );
    }
    check("wheel".into(), mesh(paint_wheel));
    for (apart, wheels) in [(false, true), (true, false), (false, false)] {
        check(
            format!("taxi.{apart}.{wheels}"),
            mesh(|p| paint_taxi(p, apart, wheels)),
        );
    }
    for d in 0..4 {
        check(format!("taxiDoor.{d}"), mesh(|p| paint_taxi_door(p, d)));
    }
    assert_eq!(seen, 8 * 3 * 7);
    assert_eq!(
        golden()["meshes"].as_object().unwrap().len(),
        seen + 8 + 1 + 3 + 4
    );
    check_golden("crates/client/scene/tests/golden/cars.json", parts);
}

#[test]
fn doors_wheels_and_paints_match_the_golden() {
    let g = golden();
    for (k, body) in CARS.iter().enumerate() {
        for d in 0..4 {
            let w = &g["doors"][k][d];
            let door = car_door(body, d);
            assert!(all_near(
                &[
                    door.side,
                    door.hinge,
                    door.rear_belt,
                    door.rear_low,
                    door.sill,
                    door.u0,
                    door.u1
                ],
                &["side", "hinge", "rearBelt", "rearLow", "sill", "u0", "u1"].map(|f| num(&w[f]))
            ));
            let w = &g["wheels"][k][d];
            let wheel = wheel_at(body, d);
            assert!(all_near(
                &[wheel.side, wheel.x, wheel.z],
                &["side", "x", "z"].map(|f| num(&w[f]))
            ));
            assert_eq!(wheel.front, w["front"].as_bool().unwrap());
        }
    }
    let want: Vec<&str> = g["paints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let got: Vec<String> = CAR_PAINT
        .iter()
        .flat_map(|c| (0..3).map(move |a| car_paint_colour(c, a)))
        .collect();
    assert_eq!(got, want);
    let c = &g["consts"];
    assert!(all_near(
        &[
            GARAGE_DEPTH,
            GARAGE_WIDTH,
            DOOR_OPEN,
            DOOR_OUT,
            DOOR_SWING_ROOM
        ],
        &[
            "GARAGE_DEPTH",
            "GARAGE_WIDTH",
            "DOOR_OPEN",
            "DOOR_OUT",
            "DOOR_SWING_ROOM"
        ]
        .map(|f| num(&c[f]))
    ));
}

#[test]
fn doors_swing_as_the_golden_has_them() {
    for s in golden()["swings"].as_array().unwrap() {
        let at = |v: &Value| CarAt {
            x: num(&v["x"]),
            z: num(&v["z"]),
            yaw: num(&v["yaw"]),
            len: num(&v["len"]),
            wid: num(&v["wid"]),
        };
        let mut all = vec![at(&s["car"])];
        all.extend(s["others"].as_array().unwrap().iter().map(at));
        let body = &CARS[s["body"].as_u64().unwrap() as usize];
        for d in 0..4 {
            assert!(near(door_swing(body, d, &all[0], &all), num(&s["deg"][d])));
        }
    }
}

fn same_car(a: Option<ParkedCar>, b: Option<ParkedCar>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            all_near(
                &[a.x, a.z, a.yaw, a.street, a.len, a.wid],
                &[b.x, b.z, b.yaw, b.street, b.len, b.wid],
            ) && [a.body, a.paint] == [b.body, b.paint]
        }
        (None, None) => true,
        _ => false,
    }
}

#[test]
fn parked_cars_stand_as_the_golden_has_them() {
    let car_of = |v: &Value| -> Option<ParkedCar> {
        (!v.is_null()).then(|| ParkedCar {
            x: num(&v["x"]),
            z: num(&v["z"]),
            yaw: num(&v["yaw"]),
            street: num(&v["street"]),
            body: v["body"].as_u64().unwrap() as usize,
            paint: v["paint"].as_u64().unwrap() as usize,
            len: num(&v["len"]),
            wid: num(&v["wid"]),
        })
    };
    let (mut some, mut none) = (0, 0);
    for c in golden()["parked"].as_array().unwrap() {
        let (plot, drive, facing) = (
            rect_of(&c["plot"]),
            rect_of(&c["drive"]),
            c["facing"].as_i64().unwrap() as i32,
        );
        let got = house_car(&plot, facing, &drive, false);
        assert!(same_car(got, car_of(&c["car"])));
        assert!(same_car(
            house_car(&plot, facing, &drive, true),
            car_of(&c["always"])
        ));
        if got.is_some() { some += 1 } else { none += 1 }
    }
    assert!(some > 0 && none > 0);
    for c in golden()["driveEnds"].as_array().unwrap() {
        let streets: Vec<Rect> = c["streets"]
            .as_array()
            .unwrap()
            .iter()
            .map(rect_of)
            .collect();
        let end = &c["end"];
        let want = (!end.is_null()).then(|| DriveEnd {
            x: num(&end["x"]),
            z: num(&end["z"]),
            front: num(&end["front"]),
            street: num(&end["street"]),
        });
        let got = drive_end(&rect_of(&c["plot"]), &rect_of(&c["drive"]), &streets);
        assert_eq!(got.is_some(), want.is_some());
        if let (Some(g), Some(w)) = (got, want) {
            assert!(all_near(
                &[g.x, g.z, g.front, g.street],
                &[w.x, w.z, w.front, w.street]
            ));
        }
    }
}

#[test]
fn garages_match_the_golden() {
    let garage_of = |v: &Value| -> Option<Garage> {
        (!v.is_null()).then(|| Garage {
            x0: num(&v["x0"]),
            z0: num(&v["z0"]),
            x1: num(&v["x1"]),
            z1: num(&v["z1"]),
        })
    };
    let (mut some, mut none) = (0, 0);
    for c in golden()["garages"].as_array().unwrap() {
        let h = &c["h"];
        let h = Garage {
            x0: num(&h["x0"]),
            z0: num(&h["z0"]),
            x1: num(&h["x1"]),
            z1: num(&h["z1"]),
        };
        let blocked: Vec<Rect> = c["blocked"]
            .as_array()
            .unwrap()
            .iter()
            .map(rect_of)
            .collect();
        let (plot, d, front) = (rect_of(&c["plot"]), rect_of(&c["d"]), num(&c["front"]));
        let same = |a: Option<Garage>, b: Option<Garage>| match (a, b) {
            (Some(a), Some(b)) => all_near(&[a.x0, a.z0, a.x1, a.z1], &[b.x0, b.z0, b.x1, b.z1]),
            (a, b) => a.is_none() && b.is_none(),
        };
        assert!(same(
            garage_for(&plot, &h, &d, front, &blocked),
            garage_of(&c["for"])
        ));
        let at = garage_at(&plot, &h, &d, front, &blocked);
        assert!(same(at, garage_of(&c["at"])));
        if at.is_some() { some += 1 } else { none += 1 }
    }
    assert!(some > 10 && none > 10, "{some} {none}");
}

#[test]
fn a_way_is_walked_as_the_golden_has_it() {
    let mut parts = Vec::new();
    for (i, c) in golden()["poses"].as_array().unwrap().iter().enumerate() {
        let snap: Vec<f32> = c["pts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| num(v) as f32)
            .collect();
        let way = way_from(&snap, snap.len() / 4);
        let p = |v: &Value| pose(num(&v["x"]), num(&v["z"]), num(&v["yaw"]));
        let out: Vec<Value> = c["rs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let got = pose_on_way(
                    p(&c["prev"]),
                    p(&c["curr"]),
                    &way,
                    num(&c["steps"]),
                    num(r),
                    num(&c["ahead"]),
                );
                // (To a millionth: the file's numbers as JSON writes them.)
                let r = |v: f64| (v * 1e6).round() / 1e6;
                serde_json::json!([r(got.x), r(got.z), r(got.yaw)])
            })
            .collect();
        parts.push((format!("/poses/{i}/out"), Value::Array(out)));
    }
    check_golden("crates/client/scene/tests/golden/cars.json", parts);
}

#[test]
fn those_riding_are_carried_as_the_golden_has_them() {
    let (mut hits, mut misses) = (0, 0);
    for c in golden()["carried"].as_array().unwrap() {
        let pose = |v: &Value| CarPose {
            x: num(&v["x"]),
            z: num(&v["z"]),
            yaw: num(&v["yaw"]),
        };
        let got = carried_along(
            &CARS[c["k"].as_u64().unwrap() as usize],
            &pose(&c["from"]),
            &pose(&c["to"]),
            num(&c["x"]),
            num(&c["z"]),
            num(&c["yaw"]),
        );
        match (got, c["hit"].as_bool().unwrap()) {
            (Some(o), true) => {
                hits += 1;
                assert!(all_near(
                    &[o.x, o.z, o.yaw],
                    &[0, 1, 2].map(|i| num(&c["out"][i]))
                ));
            }
            (None, false) => misses += 1,
            other => panic!("{other:?}"),
        }
    }
    assert!(hits > 0 && misses > 0);
}

/// The town's generator parks a household's car and puts up its garage as the street draws them (client-worldgen
/// `town.rs` keeps the family cars' sizes and the garage rules beside the generator): the same.
#[test]
fn the_towns_cars_and_garages_are_the_streets() {
    use client_worldgen::town::{self as town, Facing};
    let wr = |r: &Rect| client_worldgen::town_types::Rect {
        x: r.x,
        z: r.z,
        w: r.w,
        d: r.d,
        look: None,
    };
    for (k, (len, wid)) in town::FAMILY_CAR_SIZES.iter().enumerate() {
        assert_eq!((CARS[k].len, CARS[k].wid), (*len, *wid));
    }
    assert_eq!(town::FAMILY_CAR_SIZES.len(), FAMILY_CARS);
    assert_eq!(town::CAR_PAINTS, CAR_PAINT.len());
    for i in 0..400 {
        let (x, z) = ((i % 20) as f64 * 17.3, (i / 20) as f64 * 23.9);
        let plot = rect(x, z, 18.0, 30.0);
        let drive = rect(x + 12.0, z, 3.0, 9.4);
        for (f, facing) in [Facing::North, Facing::West, Facing::South, Facing::East]
            .into_iter()
            .enumerate()
        {
            let ours = house_car(&plot, f as i32, &drive, i % 7 == 0);
            let theirs = town::house_car(&wr(&plot), facing, &wr(&drive), i % 7 == 0);
            assert_eq!(
                ours.map(|c| (c.x, c.z, c.yaw, c.body, c.paint, c.len, c.wid)),
                theirs.map(|c| (c.x, c.z, c.yaw, c.body, c.paint, c.len, c.wid))
            );
        }
        let h = Garage {
            x0: x + 3.0,
            z0: z + 4.0,
            x1: x + 11.0,
            z1: z + 14.0,
        };
        let th = town::Box4 {
            x0: h.x0,
            z0: h.z0,
            x1: h.x1,
            z1: h.z1,
        };
        let blocked = [rect(x + 13.0, z + 20.0, 1.0, 1.0)];
        let ours = garage_for(&plot, &h, &drive, -1.0, &blocked);
        let theirs = town::garage_for(&wr(&plot), &th, &wr(&drive), -1.0, &[wr(&blocked[0])]);
        assert_eq!(
            ours.map(|g| (g.x0, g.z0, g.x1, g.z1)),
            theirs.map(|g| (g.x0, g.z0, g.x1, g.z1))
        );
    }
}

#[test]
fn left_and_right_sides_are_mirrored_across_all_cars() {
    for body in &CARS {
        let m = mesh(|p| paint_car(p, body, "#808080", false, true, 1));
        let pts: Vec<[f64; 3]> = m
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
            .collect();
        let min_y = if body.bed.is_some() {
            body.cabin[4] + 0.02
        } else {
            f64::NEG_INFINITY
        };
        for &[x, y, z] in &pts {
            if y < min_y {
                continue;
            }
            assert!(
                pts.iter().any(|&[ox, oy, oz]| (ox + x).abs() < 1e-3
                    && (oy - y).abs() < 1e-3
                    && (oz - z).abs() < 1e-3),
                "{}: unmatched asymmetric vertex near ({x:.3}, {y:.3}, {z:.3})",
                body.id,
            );
        }
    }
}
