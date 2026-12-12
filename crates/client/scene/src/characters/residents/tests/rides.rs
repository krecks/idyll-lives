//! Residents riding their bikes, in cars, caught up by the sim, and leaving their bikes out by a place.

use super::*;
use crate::char_vehicles::{MOUNT_SECONDS, mount};
use crate::characters::rig::{lerp_angle, wrap_angle};

/// The props as built: each node's pivot where the model has it (its axle; the frame at the origin).
fn bike_pivot(key: &str) -> Option<Vec<f32>> {
    let bike = mount("bicycle").unwrap();
    let node = &key[key.find("#node:").map_or(key.len(), |a| a + 6)..];
    let node = node.split('@').next().unwrap();
    let mut m = vec![0f32; 16];
    (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
    let at = bike
        .wheels
        .iter()
        .find(|w| w.node == node)
        .map(|w| (w.x, w.h))
        .or(bike.cranks.filter(|c| c.node == node).map(|c| (c.x, c.h)));
    if let Some((x, h)) = at {
        (m[12], m[13]) = (x as f32, h as f32);
    }
    Some(m)
}
/// The first 16 numbers of row 0 of prop `key`'s matrices, once built.
fn row0(c: &Chars, key: &str) -> Option<[f32; 16]> {
    c.props
        .built(key)
        .map(|p| std::array::from_fn(|k| p.prop.borrow().matrices[k]))
}
const ID: usize = 42;
fn rider() -> Vec<SimInfo> {
    vec![sim(0, "male", serde_json::json!({}))]
}
fn bike_at_home() -> ObjectPlacement {
    object(ID, "bicycle", 10.0, 10.0, 1.0, 1.0, 2.0)
}
fn ride_fields(park: bool) -> Vec<SimField> {
    let mut f = FIELDS.to_vec();
    f.push(SimField::Ride);
    if park {
        f.extend([SimField::ParkX, SimField::ParkZ, SimField::ParkYaw]);
    }
    f
}
fn bike_view() -> RecView {
    RecView {
        pivots: Some(bike_pivot),
        ..RecView::default()
    }
}
/// The resident's row: these fields over the usual standing, alone, content ones.
fn write_row(layout: &SnapshotLayout, snap: &mut [f32], fields: &[(f64, f64)]) {
    let k = &layout.sim;
    let o = layout.header_len;
    snap[layout.header.sim_count as usize] = 1.0;
    for (f, v) in [
        (k.id, 0.0),
        (k.pose, 0.0),
        (k.moving, 0.0),
        (k.partner, -1.0),
        (k.emotion, 1.0),
        (k.object, -1.0),
        (k.action, -1.0),
        (k.mood.unwrap(), 0.5),
        (k.away, 0.0),
    ] {
        snap[(o + f) as usize] = v as f32;
    }
    for &(f, v) in fields {
        snap[(o + f) as usize] = v as f32;
    }
}

#[test]
fn a_bike_is_drawn_under_the_rider_the_wheels_turning_slid_on_and_off_hidden_where_it_stands_meanwhile()
 {
    let bike = mount("bicycle").unwrap();
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&ride_fields(false), tps, tpm, ds);
    let mut c = characters(bike_view(), false);
    build(&mut c, &rider(), &[bike_at_home()], Keep::None);
    // The script (s): stood by the bike, on it, riding off along +z, away at work, back on it, off again.
    const SPEED: f64 = 4.0;
    const ON: f64 = 1.0;
    const AWAY: f64 = 4.0;
    const BACK: f64 = 6.0;
    const OFF: f64 = 8.0;
    const END: f64 = 10.0;
    let spot = (11.5, 11.5);
    let k = layout.sim.clone();
    let write = |snap: &mut [f32], n: usize| {
        let t = n as f64 / tps;
        let riding = (ON..OFF).contains(&t);
        let away = (AWAY..BACK).contains(&t);
        let way = if t < ON {
            0.0
        } else if t < AWAY {
            (t - ON) * SPEED
        } else if t < BACK {
            0.0
        } else if t < OFF {
            (OFF - t) * SPEED
        } else {
            0.0
        };
        snap[layout.header.speed as usize] = 1.0;
        write_row(
            &layout,
            snap,
            &[
                (k.x, spot.0),
                (k.z, spot.1 + way),
                (k.yaw, if t >= BACK { std::f64::consts::PI } else { 0.0 }),
                (
                    k.moving,
                    if riding && !away && (t < AWAY || t >= BACK) && way > 0.0 {
                        1.0
                    } else {
                        0.0
                    },
                ),
                (k.away, if away { 1.0 } else { 0.0 }),
                (k.ride.unwrap(), if riding { ID as f64 } else { -1.0 }),
            ],
        );
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    write(&mut prev, 0);
    write(&mut curr, 0);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let (frame_key, wheel_key) = ("model.bicycle#node:frame", "model.bicycle#node:wheel_front");
    let mut tick = 0;
    let (mut worst_saddle, mut worst_yaw, mut jump, mut turned, mut rolled) =
        (0f64, 0f64, 0f64, 0f64, 0i32);
    let mut last_turn: Option<f64> = None;
    let mut last: Option<(f64, f64)> = None;
    let (mut hidden_away, mut hidden_before, mut hidden_after) = (true, false, false);
    for n in 0..(END * 60.0) as usize {
        let t = n as f64 / 60.0;
        let due = (t * tps).floor() as usize;
        while tick < due {
            tick += 1;
            prev.copy_from_slice(&curr);
            write(&mut curr, tick);
        }
        let alpha = (t * tps - tick as f64).min(1.0);
        // (The props are built as they're first asked for: at once here.)
        block_on(c.build_props());
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            t * 1000.0,
            &mut shadows,
            &all,
        );
        let ridden = c.ridden.contains(&(ID as i64));
        if t < ON - 0.05 {
            hidden_before |= ridden;
        }
        if t >= AWAY + 0.1 && t < BACK - 0.1 {
            hidden_away &= ridden;
        }
        if t > OFF + MOUNT_SECONDS + 0.2 {
            hidden_after |= ridden;
        }
        let Some(m) = row0(&c, frame_key).filter(|m| m[15] != 0.0) else {
            last = None;
            continue;
        };
        let m = m.map(f64::from);
        // The saddle's top and which way its front faces.
        let sx = m[0] * bike.seat.0 + m[4] * bike.seat.1 + m[12];
        let sz = m[2] * bike.seat.0 + m[6] * bike.seat.1 + m[14];
        let front = m[0].atan2(m[2]);
        let rig = c.rig(0).unwrap();
        if (t > ON + MOUNT_SECONDS + 0.1 && t < AWAY) || (t > BACK + MOUNT_SECONDS + 0.1 && t < OFF)
        {
            worst_saddle = worst_saddle.max((sx - rig.x).hypot(sz - rig.z));
            worst_yaw = worst_yaw.max((front - rig.yaw).sin().atan2((front - rig.yaw).cos()).abs());
            if let Some(w) = row0(&c, wheel_key)
                && t > 2.0
                && t < 2.5
            {
                let w = w.map(f64::from);
                turned = turned.max((w[4] * m[4] + w[5] * m[5] + w[6] * m[6]).min(1.0).acos());
                let a = (w[4] * m[0] + w[5] * m[1] + w[6] * m[2])
                    .atan2(w[4] * m[4] + w[5] * m[5] + w[6] * m[6]);
                if let Some(l) = last_turn {
                    rolled += if (a - l).sin().atan2((a - l).cos()) > 0.0 {
                        1
                    } else {
                        -1
                    };
                }
                last_turn = Some(a);
            }
        }
        if let Some((lx, lz)) = last {
            jump = jump.max((sx - lx).hypot(sz - lz));
        }
        last = Some((sx, sz));
    }
    assert!(!hidden_before);
    assert!(hidden_away);
    assert!(!hidden_after);
    assert!(worst_saddle < 0.02, "{worst_saddle}");
    assert!(worst_yaw < 0.05, "{worst_yaw}");
    assert!(turned > 0.1, "{turned}");
    assert!(rolled > 20, "{rolled}");
    assert!(jump < 0.15, "{jump}");
}

/// A saloon (`cars::CARS[0]`: 4.4 m by 1.78 m).
const LEN: f64 = 4.4;
const WID: f64 = 1.78;
#[derive(Clone, Copy, Default)]
struct CarPose {
    x: f64,
    z: f64,
    yaw: f64,
    driving: bool,
}
/// `cars::carried_along`'s rule (the test's own copy): (x, z) sat in `from` as it is drawn at `to`.
fn carried_along(from: CarPose, to: CarPose, x: f64, z: f64, yaw: f64) -> Option<(f64, f64, f64)> {
    let (dx, dz) = (x - from.x, z - from.z);
    let r = (LEN + WID) / 2.0;
    if dx.abs() > r || dz.abs() > r {
        return None;
    }
    let (s, c) = (from.yaw.sin(), from.yaw.cos());
    let (along, across) = (dx * s + dz * c, dx * c - dz * s);
    if along.abs() >= LEN / 2.0 || across.abs() >= WID / 2.0 {
        return None;
    }
    let (s1, c1) = (to.yaw.sin(), to.yaw.cos());
    Some((
        to.x + across * c1 + along * s1,
        to.z - across * s1 + along * c1,
        wrap_angle(to.yaw + wrap_angle(yaw - from.yaw)),
    ))
}

fn car_ride(late: bool) {
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&FIELDS, tps, tpm, ds);
    let mut c = characters(RecView::default(), false);
    build(
        &mut c,
        &[sim(0, "female", serde_json::json!({}))],
        &[],
        Keep::None,
    );
    let seat_at = (LEN * 0.05, WID / 2.0 - 0.5);
    let door = (0.6, WID / 2.0 + 0.6);
    const SPEED: f64 = 6.0;
    const BEND: f64 = 0.5;
    const SAT: f64 = 1.0;
    const DRIVES: f64 = 2.0;
    const PARKS: f64 = 6.0;
    const OUT: f64 = 7.0;
    const END: f64 = 8.5;
    const STEP: f64 = 0.5;
    let car_at = |t: f64| {
        let d = (t.min(PARKS) - DRIVES).max(0.0);
        let yaw = BEND * d;
        let r = SPEED / BEND;
        CarPose {
            x: r * (1.0 - yaw.cos()),
            z: r * yaw.sin(),
            yaw,
            driving: (DRIVES..PARKS).contains(&t),
        }
    };
    let in_car = |car: CarPose, (along, across): (f64, f64)| {
        (
            car.x + across * car.yaw.cos() + along * car.yaw.sin(),
            car.z - across * car.yaw.sin() + along * car.yaw.cos(),
        )
    };
    let k = layout.sim.clone();
    let write = |snap: &mut [f32], n: usize| -> CarPose {
        let t = n as f64 / tps;
        let car = car_at(t);
        let sat = (SAT..OUT).contains(&t);
        let u = (if t < OUT {
            (t - (SAT - STEP)) / STEP
        } else {
            1.0 - (t - OUT) / STEP
        })
        .clamp(0.0, 1.0);
        let (d, s) = (in_car(car, door), in_car(car, seat_at));
        snap[layout.header.speed as usize] = 1.0;
        write_row(
            &layout,
            snap,
            &[
                (k.x, d.0 + (s.0 - d.0) * u),
                (k.z, d.1 + (s.1 - d.1) * u),
                (k.yaw, car.yaw),
                (k.pose, if sat { 1.0 } else { 0.0 }),
            ],
        );
        car
    };
    let cars = Rc::new(Cell::new((car_at(0.0), car_at(0.0), CarPose::default())));
    let rides = Rc::new(Cell::new(0));
    c.set_car_seat(Some(Box::new(|_, _| {
        Some(crate::characters::seats::Seat {
            h: 0.3,
            ..Default::default()
        })
    })));
    let (cr, rr) = (cars.clone(), rides.clone());
    c.set_car_ride(Some(Box::new(move |_frame, x, z, yaw, aboard| {
        let (prev, curr, drawn) = cr.get();
        if !(curr.driving || prev.driving || aboard) {
            return None;
        }
        rr.set(rr.get() + 1);
        carried_along(curr, drawn, x, z, yaw)
    })));
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut car_prev = write(&mut prev, 0);
    let mut car_curr = write(&mut curr, 0);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let (mut worst, mut worst_yaw, mut jump) = (0f64, 0f64, 0f64);
    let (mut last, mut last_seat) = ((f64::NAN, f64::NAN), (f64::NAN, f64::NAN));
    let mut tick = 0;
    let quarter = (tps / 4.0) as usize;
    for n in 0..(END * 60.0) as usize {
        let t = n as f64 / 60.0;
        // A snapshot every tick; with `late`, one every quarter of a second comes 15 ms late.
        let due = (t * tps).floor() as usize;
        let held = late && due.is_multiple_of(quarter) && t - due as f64 / tps < 0.015;
        while tick < due && !held {
            tick += 1;
            prev.copy_from_slice(&curr);
            car_prev = car_curr;
            car_curr = write(&mut curr, tick);
        }
        let alpha = max_alpha(1000.0 / tps).min(t * tps - tick as f64);
        // As the car is posed: on past the newest snapshot only while it drives in both.
        let a = if car_prev.driving && car_curr.driving {
            alpha
        } else {
            alpha.min(1.0)
        };
        let drawn = CarPose {
            x: car_prev.x + (car_curr.x - car_prev.x) * a,
            z: car_prev.z + (car_curr.z - car_prev.z) * a,
            yaw: lerp_angle(car_prev.yaw, car_curr.yaw, a),
            driving: false,
        };
        cars.set((car_prev, car_curr, drawn));
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            t * 1000.0,
            &mut shadows,
            &all,
        );
        let seat = in_car(drawn, seat_at);
        let rig = c.rig(0).unwrap();
        if t > DRIVES + 0.1 && t < PARKS {
            worst = worst.max((rig.x - seat.0).hypot(rig.z - seat.1));
            worst_yaw = worst_yaw.max(wrap_angle(rig.yaw - drawn.yaw).abs());
        }
        if (t - DRIVES).abs() < 0.3 || (t - PARKS).abs() < 0.3 {
            let mv = (rig.x - last.0).hypot(rig.z - last.1)
                - (seat.0 - last_seat.0).hypot(seat.1 - last_seat.1);
            if mv.is_finite() {
                jump = jump.max(mv.abs());
            }
        }
        last = (rig.x, rig.z);
        last_seat = seat;
    }
    assert!(rides.get() > 0);
    assert!(worst < 1e-3, "{worst}");
    assert!(worst_yaw < 1e-3, "{worst_yaw}");
    assert!(jump < 0.01, "{jump}");
}

#[test]
fn sits_in_the_car_where_it_is_drawn_every_frame_setting_off_and_parking_smoothly() {
    car_ride(false);
}
#[test]
fn goes_with_the_car_on_past_a_late_snapshot() {
    car_ride(true);
}

// Riders caught up by the sim.

const R_SPEED: f64 = 18.0;
const STALE: f64 = 40.0;
const CATCH: f64 = 1.08;
const R_END: f64 = 2.5;
fn truth(g: f64) -> f64 {
    STALE + 90.0 + R_SPEED * (g - CATCH)
}
/// Every frame at 60 a second: (t, x drawn (NaN: not drawn), g). `area(t)`: whether the full-detail area reaches them
/// (None: no area); `resume`: paused till then; `seen(t)`: in view.
fn reveal(
    area: Option<&dyn Fn(f64) -> bool>,
    resume: f64,
    end: f64,
    seen: &dyn Fn(f64) -> bool,
) -> Vec<(f64, f64, f64)> {
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&ride_fields(false), tps, tpm, ds);
    let mut c = characters(bike_view(), false);
    build(&mut c, &rider(), &[bike_at_home()], Keep::None);
    let k = layout.sim.clone();
    let write = |snap: &mut [f32], g: f64, paused: bool| {
        snap[layout.header.speed as usize] = if paused { 0.0 } else { 1.0 };
        write_row(
            &layout,
            snap,
            &[
                (k.x, if g < CATCH { STALE } else { truth(g) }),
                (k.z, 20.5),
                (k.yaw, std::f64::consts::FRAC_PI_2),
                (k.moving, 1.0),
                (k.ride.unwrap(), ID as f64),
            ],
        );
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    write(&mut prev, 0.0, resume > 0.0);
    write(&mut curr, 0.0, resume > 0.0);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let mut out = Vec::new();
    let mut inside: Option<bool> = None;
    let mut tick = 0;
    for n in 0..(end * 60.0).ceil() as usize {
        let t = n as f64 / 60.0;
        if t >= end {
            break;
        }
        let paused = t < resume;
        let g = (t - resume).max(0.0);
        let due = (g * tps).floor() as usize;
        while tick < due {
            tick += 1;
            prev.copy_from_slice(&curr);
            write(&mut curr, tick as f64 / tps, false);
        }
        if paused {
            write(&mut curr, g, true);
        }
        // (The camera's stream: its area as it is now, set again as it changes.)
        if let Some(a) = area
            && Some(a(t)) != inside
        {
            inside = Some(a(t));
            let now = a(t);
            c.set_detail_area(Some(Box::new(move |_, _| now)));
        }
        let alpha = if paused {
            1.0
        } else {
            (g * tps - tick as f64).min(1.0)
        };
        block_on(c.build_props());
        let s = seen(t);
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            t * 1000.0,
            &mut shadows,
            &|_, _, _| s,
        );
        out.push((
            t,
            if c.visible[0] != 0 {
                c.rig(0).unwrap().x
            } else {
                f64::NAN
            },
            g,
        ));
    }
    out
}
fn worst_step(frames: &[(f64, f64, f64)]) -> f64 {
    frames
        .windows(2)
        .filter(|w| !w[0].1.is_nan() && !w[1].1.is_nan())
        .map(|w| (w[1].1 - w[0].1).abs())
        .fold(0.0, f64::max)
}
const RV: f64 = REVEAL_MS / 1000.0;
fn in_place(f: &(f64, f64, f64), tps: f64) -> bool {
    (f.1 - if f.2 < CATCH { STALE } else { truth(f.2) }).abs() < R_SPEED / tps + 0.05
        || (f.1 - STALE).abs() < 0.05
}

#[test]
fn drawn_where_they_were_out_of_the_area_hidden_as_it_reaches_them_then_drawn_where_they_are() {
    let tps = tick_rates().0;
    const ARRIVE: f64 = 1.0;
    let frames = reveal(Some(&|t| t >= ARRIVE), 0.0, R_END, &|_| true);
    assert!(
        frames
            .iter()
            .filter(|f| f.0 < RV - 1e-9)
            .all(|f| f.1.is_nan())
    );
    assert!(
        frames
            .iter()
            .filter(|f| f.0 >= RV + 1e-9 && f.0 < ARRIVE)
            .all(|f| (f.1 - STALE).abs() < 0.05)
    );
    assert!(
        frames
            .iter()
            .filter(|f| f.0 >= ARRIVE && f.0 < ARRIVE + RV - 1e-9)
            .all(|f| f.1.is_nan())
    );
    let after: Vec<_> = frames
        .iter()
        .filter(|f| f.0 >= ARRIVE + RV + 1e-9)
        .copied()
        .collect();
    assert!(after.iter().all(|f| !f.1.is_nan() && f.1 > STALE + 80.0));
    assert!(after.iter().all(|f| in_place(f, tps)));
    assert!(worst_step(&after) < (R_SPEED * 2.0) / 60.0);
}

#[test]
fn the_camera_jumping_to_them_never_draws_them_where_they_were() {
    let tps = tick_rates().0;
    const ARRIVE: f64 = 1.0;
    let frames = reveal(Some(&|t| t >= ARRIVE + 1.0 / 60.0), 0.0, R_END, &|t| {
        t >= ARRIVE
    });
    let drawn: Vec<_> = frames.iter().filter(|f| !f.1.is_nan()).copied().collect();
    assert!(!drawn.is_empty());
    assert!(drawn[0].0 >= ARRIVE + RV - 1e-9);
    assert!(drawn.iter().all(|f| f.1 > STALE + 80.0 && in_place(f, tps)));
    assert!(worst_step(&drawn) < (R_SPEED * 2.0) / 60.0);
}

#[test]
fn caught_up_out_of_the_area_hidden_a_moment_then_where_they_are() {
    let tps = tick_rates().0;
    let frames = reveal(Some(&|_| false), 0.0, R_END, &|_| true);
    // (The first frame whose newest snapshot has them caught up: a tick's, not the frame's, time.)
    let jump = frames
        .iter()
        .position(|f| (f.2 * tps).floor() / tps >= CATCH)
        .unwrap();
    assert!(
        frames[..jump]
            .iter()
            .filter(|f| f.0 >= RV + 1e-9)
            .all(|f| (f.1 - STALE).abs() < 0.05)
    );
    let tj = frames[jump].0;
    assert!(
        frames
            .iter()
            .filter(|f| f.0 >= tj && f.0 < tj + RV - 1e-9)
            .all(|f| f.1.is_nan())
    );
    let after: Vec<_> = frames
        .iter()
        .filter(|f| f.0 >= tj + RV + 1e-9)
        .copied()
        .collect();
    assert!(!after.is_empty());
    assert!(after.iter().all(|f| !f.1.is_nan() && in_place(f, tps)));
    assert!(worst_step(&frames) < (R_SPEED * 2.0) / 60.0);
}

#[test]
fn paused_as_the_area_reaches_them_drawn_where_the_sim_has_them_then_where_it_catches_them_up() {
    let tps = tick_rates().0;
    const ARRIVE: f64 = 0.5;
    const RESUME: f64 = 1.5;
    let frames = reveal(
        Some(&|t| t >= ARRIVE),
        RESUME,
        RESUME + CATCH + 1.0,
        &|_| true,
    );
    assert!(
        frames
            .iter()
            .filter(|f| f.0 >= ARRIVE && f.0 < ARRIVE + RV - 1e-9)
            .all(|f| f.1.is_nan())
    );
    assert!(
        frames
            .iter()
            .filter(|f| f.0 >= ARRIVE + RV + 1e-9 && f.0 < RESUME)
            .all(|f| (f.1 - STALE).abs() < 0.05)
    );
    assert!(frames.iter().all(|f| f.1.is_nan() || in_place(f, tps)));
    assert!(
        frames
            .iter()
            .filter(|f| f.2 >= CATCH + RV + 0.02)
            .all(|f| !f.1.is_nan())
    );
    assert!(worst_step(&frames) < (R_SPEED * 2.0) / 60.0);
}

#[test]
fn with_no_area_as_before_a_jump_when_the_sim_catches_them_up() {
    let frames = reveal(None, 0.0, R_END, &|_| true);
    assert!((frames[0].1 - STALE).abs() < 5e-4);
    assert!(worst_step(&frames) > 80.0);
}

// Bikes left out by a place.

#[test]
fn a_bike_left_out_slid_off_to_where_it_is_left_and_drawn_there_slid_back_on_from_there_home_at_its_place()
 {
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&ride_fields(true), tps, tpm, ds);
    let mut c = characters(bike_view(), false);
    build(&mut c, &rider(), &[bike_at_home()], Keep::None);
    const SPEED: f64 = 4.0;
    const OFF: f64 = 2.0;
    const ON: f64 = 5.0;
    const HOME: f64 = 7.0;
    const END: f64 = 9.0;
    let spot = (11.5, 11.5);
    let at = (spot.0, spot.1 + OFF * SPEED);
    let park = (at.0 + 1.0, at.1 + 0.5, std::f64::consts::FRAC_PI_2);
    let k = layout.sim.clone();
    let write = |snap: &mut [f32], n: usize| {
        let t = n as f64 / tps;
        let out = t < OFF;
        let back = (ON..HOME).contains(&t);
        let way = if out {
            t * SPEED
        } else if t < ON {
            OFF * SPEED
        } else if back {
            (HOME - t) * SPEED
        } else {
            0.0
        };
        let parked = (OFF..ON).contains(&t);
        snap[layout.header.speed as usize] = 1.0;
        write_row(
            &layout,
            snap,
            &[
                (k.x, spot.0),
                (k.z, spot.1 + way.min(OFF * SPEED)),
                (k.yaw, if back { std::f64::consts::PI } else { 0.0 }),
                (k.moving, if (out && t > 0.2) || back { 1.0 } else { 0.0 }),
                (
                    k.ride.unwrap(),
                    if out || back {
                        ID as f64
                    } else if parked {
                        -2.0 - ID as f64
                    } else {
                        -1.0
                    },
                ),
                (k.park_x.unwrap(), if parked { park.0 } else { 0.0 }),
                (k.park_z.unwrap(), if parked { park.1 } else { 0.0 }),
                (k.park_yaw.unwrap(), if parked { park.2 } else { 0.0 }),
            ],
        );
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    write(&mut prev, 0);
    write(&mut curr, 0);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let mut tick = 0;
    let mut jump = 0f64;
    let mut last: Option<(f64, f64)> = None;
    let mut left_at: Option<(f64, f64)> = None;
    let mut from_there: Option<(f64, f64)> = None;
    let (mut parked_there, mut parked_early, mut parked_after, mut hidden_inside, mut hidden_home) =
        (true, false, false, true, false);
    for n in 0..(END * 60.0) as usize {
        let t = n as f64 / 60.0;
        let due = (t * tps).floor() as usize;
        while tick < due {
            tick += 1;
            prev.copy_from_slice(&curr);
            write(&mut curr, tick);
        }
        let alpha = (t * tps - tick as f64).min(1.0);
        block_on(c.build_props());
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            t * 1000.0,
            &mut shadows,
            &all,
        );
        let p = c.parked.get(&(ID as i64)).copied();
        if t > OFF + MOUNT_SECONDS + 0.2 && t < ON - 0.1 {
            // (Float32 snapshots: where it's left to their precision.)
            parked_there &= p.is_some_and(|a| {
                (a.x - park.0).hypot(a.z - park.1) < 1e-4 && (a.yaw - park.2).abs() < 1e-4
            });
        }
        if t < OFF {
            parked_early |= p.is_some();
        }
        if t > ON + 0.2 {
            parked_after |= p.is_some();
        }
        if t > OFF + 0.1 && t < ON {
            hidden_inside &= c.ridden.contains(&(ID as i64));
        }
        if t > HOME + MOUNT_SECONDS + 0.3 {
            hidden_home |= c.ridden.contains(&(ID as i64));
        }
        let Some(m) = row0(&c, "model.bicycle#node:frame").filter(|m| m[15] != 0.0) else {
            last = None;
            continue;
        };
        let (x, z) = (f64::from(m[12]), f64::from(m[14]));
        if let Some((lx, lz)) = last {
            jump = jump.max((x - lx).hypot(z - lz));
        }
        last = Some((x, z));
        if t > OFF && t < ON {
            left_at = Some((x, z));
        }
        if t >= ON && from_there.is_none() {
            from_there = Some((x, z));
        }
    }
    assert!(!parked_early);
    assert!(parked_there);
    assert!(!parked_after);
    assert!(hidden_inside);
    assert!(!hidden_home);
    let l = left_at.unwrap();
    assert!((l.0 - park.0).hypot(l.1 - park.1) < 0.6);
    let f = from_there.unwrap();
    assert!((f.0 - park.0).hypot(f.1 - park.1) < 0.6);
    assert!(jump < 0.2, "{jump}");
}
