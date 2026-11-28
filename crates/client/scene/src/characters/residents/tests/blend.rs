//! web/tests/blend.test.ts: crossfade continuity, every bone read out of the pose texture frame by frame (S-03's notes:
//! it needs `Characters`, so it is ported here).

use super::*;
use crate::characters::pose::bone_matrix;
use crate::characters::rig::rotation_of;

#[derive(Clone, Copy, Default)]
struct Step {
    seconds: f64,
    pose: Option<f64>,
    tag: Option<&'static str>,
    moving: Option<f64>,
    held: Option<&'static str>,
    yaw: Option<f64>,
    emotion: Option<&'static str>,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cycle,
    Carry,
    Swap,
    Bed,
    Turn,
}
struct Actor {
    script: Vec<Step>,
    kind: Kind,
    stage: Option<&'static str>,
    object: f64,
    x: f64,
    z: f64,
}
fn st(seconds: f64) -> Step {
    Step {
        seconds,
        ..Step::default()
    }
}
fn step_at(a: &Actor, t: f64) -> Step {
    let total: f64 = a.script.iter().map(|s| s.seconds).sum();
    let mut r = t % total;
    for s in &a.script {
        r -= s.seconds;
        if r < 0.0 {
            return *s;
        }
    }
    *a.script.last().unwrap()
}
/// The angle (deg) between two rotations.
fn quat_angle(a: &[f64], b: &[f64]) -> f64 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]).abs();
    (2.0 * d.min(1.0).acos() * 180.0) / std::f64::consts::PI
}

#[test]
fn every_bone_turns_smoothly_through_the_fades_the_activities_script() {
    let c_ = content();
    let mut objects = Vec::new();
    for def in ["diningChair", "counter", "bed"] {
        let (w, d) = c_
            .object(def)
            .and_then(|d| d.footprint)
            .unwrap_or((1.0, 1.0));
        objects.push(object(
            objects.len(),
            def,
            objects.len() as f64 * 4.0,
            0.0,
            0.0,
            w,
            d,
        ));
    }
    let place = |o: &ObjectPlacement| crate::object_motion::slot_place(o, c_.object(&o.def), 0);
    let (seat, at_counter, on_bed) = (place(&objects[0]), place(&objects[1]), place(&objects[2]));
    let front = |o: &ObjectPlacement| (o.x + ((o.w - 1.0) / 2.0).floor() + 0.5, o.z + o.d + 0.5);
    let a = |kind, script, object: f64, (x, z): (f64, f64)| Actor {
        kind,
        script,
        stage: None,
        object,
        x,
        z,
    };
    let mut actors = vec![
        a(
            Kind::Cycle,
            vec![
                Step {
                    pose: Some(1.0),
                    tag: Some("eat"),
                    ..st(0.4)
                },
                st(0.4),
                Step {
                    moving: Some(1.0),
                    ..st(0.4)
                },
                st(0.4),
            ],
            0.0,
            (seat.0, seat.1),
        ),
        a(
            Kind::Cycle,
            vec![
                st(0.12),
                Step {
                    moving: Some(1.0),
                    ..st(0.12)
                },
                Step {
                    tag: Some("dance"),
                    ..st(0.12)
                },
                Step {
                    tag: Some("phoneScreen"),
                    ..st(0.12)
                },
            ],
            -1.0,
            (8.5, 0.0),
        ),
        a(
            Kind::Carry,
            vec![st(2.4)],
            1.0,
            (at_counter.0, at_counter.1),
        ),
        a(Kind::Swap, vec![st(0.9)], -1.0, (12.5, 0.0)),
        a(Kind::Swap, vec![st(0.1)], -1.0, (14.5, 0.0)),
        a(
            Kind::Cycle,
            vec![
                Step {
                    pose: Some(2.0),
                    tag: Some("sleep"),
                    ..st(0.45)
                },
                st(0.45),
            ],
            2.0,
            (on_bed.0, on_bed.1),
        ),
        a(
            Kind::Bed,
            vec![
                Step {
                    pose: Some(2.0),
                    tag: Some("sleep"),
                    ..st(1.4)
                },
                st(1.6),
            ],
            2.0,
            (on_bed.0, on_bed.1),
        ),
    ];
    let riser = actors.len() - 1;
    let turns = vec![
        Step {
            yaw: Some(0.0),
            ..st(1.5)
        },
        Step {
            yaw: Some(1.75),
            ..st(1.8)
        },
        Step {
            yaw: Some(-1.2),
            ..st(2.2)
        },
        Step {
            yaw: Some(-0.95),
            ..st(1.0)
        },
    ];
    actors.push(a(Kind::Turn, turns.clone(), -1.0, (20.5, 0.0)));
    actors.push(Actor {
        stage: Some("child"),
        ..a(Kind::Turn, turns, -1.0, (22.5, 0.0))
    });
    actors.push(a(
        Kind::Turn,
        vec![
            Step {
                yaw: Some(0.0),
                ..st(1.5)
            },
            Step {
                yaw: Some(2.0),
                ..st(0.3)
            },
            Step {
                yaw: Some(2.0),
                moving: Some(1.0),
                ..st(0.6)
            },
            Step {
                yaw: Some(2.0),
                ..st(1.5)
            },
        ],
        -1.0,
        (24.5, 0.0),
    ));
    let turners = [riser + 1, riser + 2, riser + 3];
    let moods: Vec<Step> = ["sad", "happy", "angry", "embarrassed", "energized", "sad"]
        .iter()
        .map(|e| Step {
            emotion: Some(e),
            ..st(0.6)
        })
        .collect();
    actors.push(a(Kind::Turn, moods.clone(), -1.0, (26.5, 0.0)));
    actors.push(a(
        Kind::Turn,
        moods
            .iter()
            .map(|m| Step {
                moving: Some(1.0),
                ..*m
            })
            .collect(),
        -1.0,
        (28.5, 0.0),
    ));
    let moody = riser + 4;
    // One Sim per actor, alike in everything but their name (a stage on the Sim itself, as the TS test gives it).
    let sims: Vec<SimInfo> = (0..actors.len())
        .map(|i| {
            let mut s = sim(i, "male", serde_json::json!({}));
            s.stage = actors[i].stage.map(str::to_string);
            s
        })
        .collect();
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&FIELDS, tps, tpm, ds);
    let items = layout.items.clone().unwrap();
    let actions = layout.actions.clone();
    let emotions: Vec<String> = c_.emotions.iter().map(|e| e.id.clone()).collect();
    let index = |list: &[String], id: &str| {
        list.iter()
            .position(|x| x == id)
            .unwrap_or_else(|| panic!("'{id}' is not in the snapshot's list")) as f64
    };
    let write = |snap: &mut [f32], t: f64| {
        let k = &layout.sim;
        snap[layout.header.speed as usize] = 1.0;
        snap[layout.header.sim_count as usize] = actors.len() as f32;
        for (i, a) in actors.iter().enumerate() {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let (mut x, mut z) = (a.x, a.z);
            let (mut pose, mut moving, mut held, mut tag) = (0.0, 0.0, "", "");
            match a.kind {
                Kind::Cycle => {
                    let s = step_at(a, t);
                    (pose, moving, held, tag) = (
                        s.pose.unwrap_or(0.0),
                        s.moving.unwrap_or(0.0),
                        s.held.unwrap_or(""),
                        s.tag.unwrap_or(""),
                    );
                    let base = if a.object >= 0.0 {
                        front(&objects[a.object as usize])
                    } else {
                        (a.x, a.z)
                    };
                    (x, z) = (base.0, base.1 + 0.5 * (t * 1.3).sin());
                }
                Kind::Turn => moving = step_at(a, t).moving.unwrap_or(0.0),
                Kind::Bed => {
                    let s = step_at(a, t);
                    (pose, tag) = (s.pose.unwrap_or(0.0), s.tag.unwrap_or(""));
                    (x, z) = if pose == 2.0 {
                        (a.x, a.z)
                    } else {
                        front(&objects[a.object as usize])
                    };
                }
                Kind::Carry => {
                    let sat = t > a.script[0].seconds;
                    (pose, tag, held) = if sat {
                        (1.0, "eat", "ingredients")
                    } else {
                        (0.0, "", "ingredients")
                    };
                    (x, z) = front(&objects[a.object as usize]);
                }
                Kind::Swap => {
                    held = if (t / a.script[0].seconds).floor() % 2.0 == 0.0 {
                        "ingredients"
                    } else {
                        "mealPlate"
                    }
                }
            }
            let yaw = if a.kind == Kind::Bed && pose == 0.0 {
                1.2
            } else if a.kind == Kind::Turn {
                step_at(a, t).yaw.unwrap_or(0.0)
            } else {
                0.0
            };
            for (f, v) in [
                (k.id, i as f64),
                (k.x, x),
                (k.z, z),
                (k.yaw, yaw),
                (k.pose, pose),
                (k.moving, moving),
                (k.social, 0.0),
                (k.anim, 0.0),
                (k.outcome, 0.0),
                (k.partner, -1.0),
                (k.role, 0.0),
                (
                    k.emotion,
                    index(&emotions, step_at(a, t).emotion.unwrap_or("happy")) + 1.0,
                ),
                (k.away, 0.0),
                (k.object, a.object),
                (
                    k.action,
                    if tag.is_empty() {
                        -1.0
                    } else {
                        index(&actions, tag)
                    },
                ),
                (k.mood.unwrap(), 0.5),
                (
                    k.held.unwrap(),
                    if held.is_empty() {
                        0.0
                    } else {
                        index(&items, held) + 1.0
                    },
                ),
            ] {
                snap[(o + f) as usize] = v as f32;
            }
        }
    };
    let mut c = characters(RecView::default(), true);
    assert!(c.width() > 0);
    assert_eq!(c.data().len(), c.width() * MAX_CHARACTERS * 4);
    c.set_emotions(&emotions);
    build(&mut c, &sims, &objects, Keep::None);
    c.set_tables(
        objects
            .iter()
            .map(|o| {
                (
                    o.id as i64,
                    TableRoom {
                        host: o.id,
                        top: 0.75,
                        boxes: vec![-0.5, 0.5, 0.7, 0.76, 0.35, 1.1],
                    },
                )
            })
            .collect(),
    );
    c.set_sun(Some(Box::new(|| Some((-0.45, -0.35)))));
    let rig_json: serde_json::Value = serde_json::from_str(&client_base::testing::public_file(
        "assets/characters/rig.json",
    ))
    .unwrap();
    let bones: Vec<String> = serde_json::from_value(rig_json["bones"].clone()).unwrap();
    let parents: Vec<i64> = serde_json::from_value(rig_json["parents"].clone()).unwrap();
    let source_pelvis: [f64; 3] = serde_json::from_value(rig_json["sourcePelvis"].clone()).unwrap();
    let male = &rig_json["bodies"]["male"];
    let rest_at = |stage: Option<&str>, joint: &str| -> [f64; 3] {
        let rest: Vec<f64> = match stage {
            Some(s) if s != male["stage"].as_str().unwrap() => {
                serde_json::from_value(male["stages"][s]["restT"].clone()).unwrap()
            }
            _ => serde_json::from_value(male["restT"].clone()).unwrap(),
        };
        let mut at = [0.0; 3];
        let mut b = bones
            .iter()
            .position(|n| n == joint)
            .map_or(-1, |p| p as i64);
        while b >= 0 {
            for k in 0..3 {
                at[k] += rest[b as usize * 3 + k];
            }
            b = parents[b as usize];
        }
        at
    };
    let nb = bones.len();
    let pelvis = bones.iter().position(|n| n == "pelvis").unwrap();
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let fps = 60.0;
    let step_s = 1.0 / tps;
    let mut tick = 0usize;
    write(&mut prev, 0.0);
    write(&mut curr, 0.0);
    let mut before: Vec<Vec<f64>> = actors.iter().map(|_| vec![0.0; nb * 4]).collect();
    let mut after = vec![0f64; nb * 4];
    let mut hips: Vec<[f64; 3]> = actors.iter().map(|_| [f64::NAN; 3]).collect();
    let mut farthest = (0f64, 0usize, 0f64);
    let hidden = [(2.4 - step_s + 0.02, 3.0), (3.75, 4.6)];
    let (mut was_hidden, mut reappeared, mut comebacks) = (false, 0f64, 0);
    let mut riser_key = String::new();
    let mut rises: Vec<(f64, bool)> = Vec::new();
    let mut mood_worst = (0f64, String::new(), 0f64);
    type Feet = ([Vec<[f64; 3]>; 2], Vec<bool>);
    let mut feet: Vec<Feet> = turners
        .iter()
        .map(|_| ([Vec::new(), Vec::new()], Vec::new()))
        .collect();
    let mut missed: Vec<f64> = Vec::new();
    let mut worst: Vec<(f64, usize, String, f64)> = Vec::new();
    let mut m = [0f32; 16];
    for f in 0..(fps * 8.0) as usize {
        let t = f as f64 / fps;
        while (tick + 1) as f64 * step_s <= t {
            tick += 1;
            prev.copy_from_slice(&curr);
            write(&mut curr, (tick + 1) as f64 * step_s);
        }
        let alpha = (t - tick as f64 * step_s) / step_s;
        let hiding = hidden.iter().any(|&(a, b)| t >= a && t < b);
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            1000.0 + t * 1000.0,
            &mut shadows,
            &|x, _, _| !(hiding && x < 2.0),
        );
        let width = c.width();
        for i in 0..actors.len() {
            if hiding && i == 0 {
                was_hidden = true;
                continue;
            }
            let row = i * width * 4;
            for b in 0..nb {
                bone_matrix(c.data(), row, b, &mut m);
                after[b * 4..b * 4 + 4].copy_from_slice(&rotation_of(&m));
            }
            bone_matrix(c.data(), row, pelvis, &mut m);
            let mf = m.map(f64::from);
            let [sx, sy, sz] = source_pelvis;
            let hip = [0, 1, 2].map(|k| mf[k] * sx + mf[4 + k] * sy + mf[8 + k] * sz + mf[12 + k]);
            if i == 0 && was_hidden {
                // Back in view: drawn where the snapshot puts them, not on the way off the seat they left before.
                was_hidden = false;
                let o = layout.header_len;
                let k = &layout.sim;
                let at = |fi: f64| {
                    f64::from(prev[(o + fi) as usize])
                        + (f64::from(curr[(o + fi) as usize]) - f64::from(prev[(o + fi) as usize]))
                            * alpha
                };
                comebacks += 1;
                reappeared = reappeared.max((hip[0] - at(k.x)).hypot(hip[2] - at(k.z)) * 100.0);
            } else if t >= 0.5 {
                for b in 0..nb {
                    let deg = quat_angle(&before[i][b * 4..b * 4 + 4], &after[b * 4..b * 4 + 4]);
                    if deg >= 16.0 {
                        worst.push((deg, i, bones[b].clone(), t));
                    }
                    if i == moody && deg > mood_worst.0 {
                        mood_worst = (deg, bones[b].clone(), t);
                    }
                }
                let cm = ((hip[0] - hips[i][0]).powi(2)
                    + (hip[1] - hips[i][1]).powi(2)
                    + (hip[2] - hips[i][2]).powi(2))
                .sqrt()
                    * 100.0;
                if cm > farthest.0 {
                    farthest = (cm, i, t);
                }
                let r = c.rig(riser).unwrap();
                if i == riser
                    && r.cur.key == "standUp"
                    && riser_key != "standUp"
                    && crate::characters::actions::is_lying(&r.prev.key)
                {
                    rises.push((cm, r.prev.frozen.is_some()));
                }
            }
            before[i].copy_from_slice(&after);
            hips[i] = hip;
            if i == riser {
                riser_key = c.rig(riser).unwrap().cur.key.clone();
            }
            if let Some(n) = turners.iter().position(|&x| x == i) {
                for (side, name) in ["l", "r"].iter().enumerate() {
                    let b = bones
                        .iter()
                        .position(|x| *x == format!("foot_{name}"))
                        .unwrap();
                    bone_matrix(c.data(), row, b, &mut m);
                    let fm = m.map(f64::from);
                    let [rx, ry, rz] = rest_at(actors[i].stage, &format!("foot_{name}"));
                    feet[n].0[side].push(
                        [0, 1, 2]
                            .map(|k| fm[k] * rx + fm[4 + k] * ry + fm[8 + k] * rz + fm[12 + k]),
                    );
                }
                let key = &c.rig(i).unwrap().cur.key;
                let turning = key.strip_prefix("turn").is_some_and(|r| {
                    r.starts_with(['L', 'R']) && r[1..].starts_with(|ch: char| ch.is_ascii_digit())
                });
                feet[n].1.push(turning);
                let a = &actors[i];
                let s = step_at(a, t);
                let same = |x: Step, y: Step| {
                    x.seconds == y.seconds && x.yaw == y.yaw && x.moving == y.moving
                };
                if n < 2
                    && t > 1.0
                    && !same(step_at(a, t + 0.1), s)
                    && same(step_at(a, t + 0.1 - 1.0 / fps), s)
                {
                    let yaw = c.rig(i).unwrap().yaw - s.yaw.unwrap_or(0.0);
                    missed.push(yaw.sin().atan2(yaw.cos()).abs());
                }
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let top: Vec<String> = worst
        .iter()
        .take(6)
        .map(|w| format!("sim{} {} {:.0}° at {:.2} s", w.1, w.2, w.0, w.3))
        .collect();
    assert!(
        worst.first().map_or(0.0, |w| w.0) < 26.0,
        "single-frame turns: {}",
        top.join("; ")
    );
    assert!(
        farthest.0 < 20.0,
        "single-frame pelvis move: sim{} {:.0} cm at {:.2} s",
        farthest.1,
        farthest.0,
        farthest.2
    );
    assert_eq!(comebacks, hidden.len(), "times back in view");
    assert!(
        reappeared < 15.0,
        "pelvis from its place on coming back into view: {reappeared} cm"
    );
    assert!(rises.iter().any(|r| r.1), "a rise from a held pose");
    let most = rises.iter().map(|r| r.0).fold(f64::NEG_INFINITY, f64::max);
    assert!(
        most < 0.2,
        "pelvis on the first frame out of bed: {most} cm"
    );
    let slides: Vec<(f64, usize)> = feet
        .iter()
        .map(|(sides, turning)| {
            let mut cm = 0.0;
            for side in sides {
                let low = side.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                for k in fps as usize..side.len() {
                    let (a, b) = (side[k - 1], side[k]);
                    if a[1] < low + 0.002 && b[1] < low + 0.002 {
                        cm += (b[0] - a[0]).hypot(b[2] - a[2]) * 100.0;
                    }
                }
            }
            (cm, turning.iter().filter(|t| **t).count())
        })
        .collect();
    for (n, &(_, frames)) in slides.iter().take(2).enumerate() {
        assert!(
            frames > 120,
            "sim{}: frames turning on the spot: {frames}",
            turners[n]
        );
    }
    assert!(!missed.is_empty(), "steps ended while turning");
    let most = missed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        most < 0.02,
        "off the way wanted at the end of a step: {most} rad"
    );
    for (n, &(cm, _)) in slides.iter().take(2).enumerate() {
        assert!(
            cm < 12.0,
            "sim{}: planted feet's slide: {cm} cm",
            turners[n]
        );
    }
    assert!(
        mood_worst.0 < 5.0,
        "single-frame turn through changes of mood: {} at {:.2} s ({}°)",
        mood_worst.1,
        mood_worst.2,
        mood_worst.0
    );
}
