//! web/tests/residentsCost.test.ts: what the residents cost the GPU and the shadow map, and residentsGround.test.ts:
//! residents on the land.

use super::*;
use client_base::lens::{DEFAULT_ORBIT, LENS, RADIUS_LIMITS};

/// Six residents along x, a metre and a half apart.
const N: usize = 6;
fn six() -> Vec<SimInfo> {
    (0..N)
        .map(|i| {
            sim(
                i,
                if i % 2 == 1 { "female" } else { "male" },
                serde_json::json!({}),
            )
        })
        .collect()
}
fn write(layout: &SnapshotLayout, snap: &mut [f32], away: i64) {
    let k = &layout.sim;
    snap[layout.header.speed as usize] = 1.0;
    snap[layout.header.sim_count as usize] = N as f32;
    for i in 0..N {
        let o = layout.header_len + i as f64 * layout.sim_stride;
        let mut set = |f: f64, v: f64| snap[(o + f) as usize] = v as f32;
        set(k.id, i as f64);
        set(k.x, i as f64 * 1.5);
        set(k.z, 0.0);
        set(k.pose, 0.0);
        set(k.partner, -1.0);
        set(k.emotion, 1.0);
        set(k.object, -1.0);
        set(k.action, -1.0);
        set(k.mood.unwrap(), 0.5);
        set(k.away, if i as i64 == away { 1.0 } else { 0.0 });
    }
}
fn six_layout() -> SnapshotLayout {
    let (tps, tpm, ds) = tick_rates();
    layout(&FIELDS, tps, tpm, ds)
}
/// The rows every part draws now, by resident, shadow-only copies apart (of the parts from `first` on).
fn drawn_rows(c: &Chars, shadow: bool, first: usize) -> Vec<usize> {
    let mut ids: Vec<usize> = c.view().parts[first..]
        .iter()
        .filter(|p| p.shadow == shadow)
        .flat_map(PartRec::ids)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
/// Whether a part named `name` (not a shadow copy, of those from `first` on) draws anyone.
fn drawn(c: &Chars, name: &str, first: usize) -> bool {
    c.view().parts[first..]
        .iter()
        .any(|p| p.name.ends_with(&format!(":{name}")) && !p.shadow && p.count > 0)
}
fn cam(c: &mut Chars, x: f64, y: f64, z: f64, height: f64, fov: f64) {
    c.view_mut().cam = Some([x, y, z, height, fov]);
}
/// A shadow test as `SunShadows.reaches` gives it: a square round (x, z), with a long shadow's 8 m round it.
fn square(x: f64, z: f64, half: f64) -> Box<dyn Fn(f64, f64) -> bool> {
    Box::new(move |px, pz| (px - x).abs() <= half + 8.0 && (pz - z).abs() <= half + 8.0)
}

struct Six {
    c: Chars,
    layout: SnapshotLayout,
    prev: Vec<f32>,
    curr: Vec<f32>,
    shadows: Vec<f32>,
    now: f64,
}
impl Six {
    fn new() -> Six {
        let mut c = characters(
            RecView {
                cam: Some([0.0, 1.6, 6.0, 720.0, 0.8]),
                ..RecView::default()
            },
            true,
        );
        build(&mut c, &six(), &[], Keep::None);
        let layout = six_layout();
        let cap = layout.capacity as usize;
        let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
        write(&layout, &mut prev, -1);
        write(&layout, &mut curr, -1);
        Six {
            c,
            layout,
            prev,
            curr,
            shadows: vec![0f32; MAX_CHARACTERS * 16],
            now: 0.0,
        }
    }
    fn frame(&mut self, in_view: &dyn Fn(f64, f64, f64) -> bool) {
        self.now += 1000.0 / 60.0;
        step(
            &mut self.c,
            &self.prev,
            &self.curr,
            0.0,
            &self.layout,
            self.now,
            &mut self.shadows,
            in_view,
        );
    }
}

#[test]
fn residents_not_drawn_are_in_no_part_nor_in_its_shadow_copy_near_or_far() {
    let mut s = Six::new();
    // Resident 1 away, resident 3 out of view; the camera near, then far off (low detail).
    write(&s.layout, &mut s.prev, 1);
    write(&s.layout, &mut s.curr, 1);
    let in_view = |x: f64, _: f64, _: f64| (x - 4.5).abs() > 0.1;
    for far in [false, true, false] {
        cam(
            &mut s.c,
            0.0,
            1.6,
            if far { 120.0 } else { 6.0 },
            720.0,
            0.8,
        );
        for _ in 0..10 {
            s.frame(&in_view);
        }
        assert_eq!(drawn_rows(&s.c, false, 0), vec![0, 2, 4, 5]);
        assert_eq!(drawn_rows(&s.c, true, 0), vec![0, 2, 4, 5]);
    }
    // Back in view and home: drawn again, every part.
    write(&s.layout, &mut s.prev, -1);
    write(&s.layout, &mut s.curr, -1);
    for _ in 0..3 {
        s.frame(&all);
    }
    assert_eq!(drawn_rows(&s.c, false, 0), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(drawn_rows(&s.c, true, 0), vec![0, 1, 2, 3, 4, 5]);
}

#[test]
fn the_default_camera_draws_the_full_body_at_any_size_of_drawing_and_poses_them_in_turn() {
    let mut s = Six::new();
    let mid = ((N - 1) as f64 * 1.5) / 2.0;
    let run = |s: &mut Six, radius: f64, height: f64, frames: usize| {
        let (alpha, beta) = (DEFAULT_ORBIT.alpha, DEFAULT_ORBIT.beta);
        cam(
            &mut s.c,
            mid + radius * alpha.cos() * beta.sin(),
            radius * beta.cos(),
            radius * alpha.sin() * beta.sin(),
            height,
            LENS.fov,
        );
        let mut lagging = 0;
        for _ in 0..frames {
            s.frame(&all);
            lagging += (0..N).filter(|&i| s.c.rig(i).unwrap().lag > 0.0).count();
        }
        (
            drawn(&s.c, "body", 0),
            drawn(&s.c, "lod.body", 0),
            lagging as f64 / (frames * N) as f64,
        )
    };
    for height in [720.0, 1080.0, 1440.0, 2160.0] {
        let (body, lod, _) = run(&mut s, DEFAULT_ORBIT.radius, height, 6);
        assert_eq!((height, body, lod), (height, true, false));
        // Zoomed all the way out (the far town: the low-detail body), then back; and the closest camera.
        let (body, lod, _) = run(&mut s, RADIUS_LIMITS[1], height, 3);
        assert_eq!((body, lod), (false, true), "{height} far");
        let (body, lod, _) = run(&mut s, DEFAULT_ORBIT.radius, height, 3);
        assert_eq!((body, lod), (true, false), "{height} back");
        let (body, lod, _) = run(&mut s, RADIUS_LIMITS[0], height, 3);
        assert_eq!((body, lod), (true, false), "{height} close");
    }
    // In the default view, on the full body, still posed in full only every few frames; close up, every frame.
    assert!(run(&mut s, DEFAULT_ORBIT.radius, 1080.0, 60).2 > 0.3);
    run(&mut s, RADIUS_LIMITS[0], 1080.0, 5);
    assert_eq!(run(&mut s, RADIUS_LIMITS[0], 1080.0, 60).2, 0.0);
}

#[test]
fn the_body_or_its_low_detail_copy_is_drawn_by_the_distance_and_not_both() {
    let mut s = Six::new();
    // This view's camera: 720 px tall at 0.8 rad, so 42.6 px per 5 cm at 1 m.
    let run = |s: &mut Six, dist: f64, frames: usize| {
        cam(&mut s.c, 0.0, 1.6, dist, 720.0, 0.8);
        for _ in 0..frames {
            s.frame(&all);
        }
        (drawn(&s.c, "body", 0), drawn(&s.c, "lod.body", 0))
    };
    assert_eq!(run(&mut s, 10.0, 3), (true, false));
    assert_eq!(run(&mut s, 40.0, 3), (false, true));
    assert_eq!(run(&mut s, 10.0, 3), (true, false));
}

#[test]
fn only_those_posed_in_the_shadow_square_draw_the_suns_map_again() {
    let mut s = Six::new();
    let run = |s: &mut Six, frames: usize| {
        let (mut posed, mut shadow_posed) = (0, 0);
        for _ in 0..frames {
            s.frame(&all);
            posed += usize::from(s.c.posed);
            shadow_posed += usize::from(s.c.shadow_posed);
        }
        (posed, shadow_posed)
    };
    // Without a square (it covers everything), and with one round them: as they breathe and blink.
    run(&mut s, 10);
    assert!(run(&mut s, 30).1 > 20);
    s.c.set_shadow_test(Some(square(3.0, 0.0, 30.0)));
    assert!(run(&mut s, 30).1 > 20);
    // The square 100 m off: they still pose (a mirror would show them), the map isn't drawn again for them.
    s.c.set_shadow_test(Some(square(100.0, 0.0, 30.0)));
    let off = run(&mut s, 30);
    assert!(off.0 > 20);
    assert_eq!(off.1, 0);
}

#[test]
fn the_shadow_only_copies_draw_only_those_who_may_cast_and_one_who_comes_there_draws_the_suns_again()
 {
    let mut s = Six::new();
    for _ in 0..5 {
        s.frame(&all);
    }
    assert_eq!(drawn_rows(&s.c, true, 0), vec![0, 1, 2, 3, 4, 5]);
    // Only those short of x = 4 may cast: the others' shadow-only copies go, the bodies stay.
    s.c.set_cast_test(Some(Box::new(|x, _| x < 4.0)));
    for _ in 0..3 {
        s.frame(&all);
    }
    assert_eq!(drawn_rows(&s.c, true, 0), vec![0, 1, 2]);
    assert_eq!(drawn_rows(&s.c, false, 0), vec![0, 1, 2, 3, 4, 5]);
    // The sun's square 100 m off; everyone may cast again: listed again, and the map drawn again with them, once.
    s.c.set_shadow_test(Some(square(100.0, 0.0, 30.0)));
    for _ in 0..3 {
        s.frame(&all);
    }
    s.c.set_cast_test(Some(Box::new(|_, _| true)));
    s.frame(&all);
    assert!(s.c.shadow_posed);
    assert_eq!(drawn_rows(&s.c, true, 0), vec![0, 1, 2, 3, 4, 5]);
    s.frame(&all);
    assert!(!s.c.shadow_posed);
}

#[test]
fn far_off_posed_in_full_every_few_frames_and_carried_along_between() {
    let mut s = Six::new();
    // Walking along x at 2 m/s, a snapshot every third frame, the camera 120 m off (all of them far).
    cam(&mut s.c, 0.0, 1.6, 120.0, 720.0, 0.8);
    let mut t = 0.0;
    let walk = |layout: &SnapshotLayout, snap: &mut [f32], t: f64| {
        write(layout, snap, -1);
        let k = &layout.sim;
        for i in 0..N {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            snap[(o + k.x) as usize] = (i as f64 * 1.5 + t * 2.0) as f32;
            snap[(o + k.moving) as usize] = 1.0;
            snap[(o + k.yaw) as usize] = std::f64::consts::FRAC_PI_2 as f32;
        }
    };
    walk(&s.layout, &mut s.prev, t);
    walk(&s.layout, &mut s.curr, t);
    let (mut lagging, mut worst) = (0, 0f64);
    for f in 0..240 {
        if f % 3 == 0 {
            s.prev.copy_from_slice(&s.curr);
            t += 0.05;
            walk(&s.layout, &mut s.curr, t);
        }
        let alpha = (f % 3) as f64 / 3.0;
        s.now += 1000.0 / 60.0;
        step(
            &mut s.c,
            &s.prev,
            &s.curr,
            alpha,
            &s.layout,
            s.now,
            &mut s.shadows,
            &all,
        );
        if f < 30 {
            continue;
        }
        for i in 0..N {
            let o =
                (s.layout.header_len + i as f64 * s.layout.sim_stride + s.layout.sim.x) as usize;
            let x = f64::from(s.prev[o]) + (f64::from(s.curr[o]) - f64::from(s.prev[o])) * alpha;
            // Where the snapshot has them, every frame (their contact shadow under them), posed in full or not.
            worst = worst.max((f64::from(s.shadows[i * 16 + 12]) - x).abs());
            let lag = s.c.rig(i).unwrap().lag;
            if lag > 0.0 {
                lagging += 1;
            }
            assert!(lag < 4.5 / 60.0);
        }
    }
    assert!(lagging as f64 / (210 * N) as f64 > 0.5);
    assert!(worst < 1e-3, "{worst}");
}

#[test]
fn the_pose_textures_changed_rows_go_up_in_bands_not_one_band_from_the_first_to_the_last() {
    let mut c = characters(
        RecView {
            record_uploads: true,
            ..RecView::default()
        },
        true,
    );
    let stride = c.width() * 4;
    // Rows 0-2 and 6 (three rows between: one band), then rows 700 and 702 (hundreds on: a band of their own).
    for i in [0, 1, 2, 6, 700, 702] {
        c.visible[i] = 1;
        c.data[i * stride] += 1.0;
    }
    c.view_mut().uploads.clear();
    c.upload();
    assert_eq!(c.view().uploads, vec![(0, 7), (700, 3)]);
    assert!(c.posed);
    // Nothing changed since: nothing uploaded.
    c.view_mut().uploads.clear();
    c.upload();
    assert!(c.view().uploads.is_empty());
    assert!(!c.posed);
}

#[test]
fn a_seat_or_a_bed_under_a_resident_is_found_in_their_square_of_the_town_the_same_one_as_among_them_all()
 {
    let mut c = characters(RecView::default(), true);
    // Sofas, beds and chairs across the squares' edges (every 4 m), either side of 0, touching and overlapping.
    let defs = [
        "sofaThree",
        "bedDouble",
        "diningChair",
        "chaise",
        "bed",
        "diningChair",
    ];
    let objects: Vec<ObjectPlacement> = (0..24)
        .map(|j| {
            let def = defs[j % defs.len()];
            let (w, d) = content()
                .object(def)
                .and_then(|d| d.footprint)
                .unwrap_or((1.0, 1.0));
            object(
                j,
                def,
                ((j * 7) % 19) as f64 - 9.0,
                ((j * 5) % 13) as f64 - 6.0,
                (j % 4) as f64,
                w,
                d,
            )
        })
        .collect();
    build(&mut c, &[], &objects, Keep::None);
    let mut placed: Vec<(i64, Rc<PlacedObject>)> = c
        .object_by_id
        .iter()
        .map(|(k, v)| (*k, v.clone()))
        .collect();
    placed.sort_by_key(|p| p.0);
    let all: Vec<Rc<PlacedObject>> = placed
        .into_iter()
        .map(|p| p.1)
        .filter(|o| o.restful)
        .collect();
    // (`objectAt` as it was: over every seat and bed in town, the nearest middle, the first of equals.)
    let among = |x: f64, z: f64| {
        let mut best: Option<&Rc<PlacedObject>> = None;
        let mut best_d = f64::INFINITY;
        for o in &all {
            if x < o.min_x - 0.05 || x > o.max_x + 0.05 || z < o.min_z - 0.05 || z > o.max_z + 0.05
            {
                continue;
            }
            let d = (x - o.cx).abs() + (z - o.cz).abs();
            if d < best_d {
                (best, best_d) = (Some(o), d);
            }
        }
        best.cloned()
    };
    let mut found = 0;
    let mut x = -12.0;
    while x <= 14.0 {
        let mut z = -9.0;
        while z <= 10.0 {
            let o = c.object_at(x, z);
            let a = among(x, z);
            assert_eq!(
                o.as_ref().map(Rc::as_ptr),
                a.as_ref().map(Rc::as_ptr),
                "at {x}, {z}"
            );
            if o.is_some() {
                found += 1;
            }
            z += 0.05;
        }
        x += 0.05;
    }
    assert!(found > 1000);
    assert!(c.object_at(f64::NAN, 0.0).is_none());
}

#[test]
fn the_pose_textures_rows_are_the_skinning_matrices() {
    use crate::characters::pose::{
        Placement, PoseScratch, bone_matrix, make_additive, reset_additive, sample_clip, skin,
    };
    let c = characters(RecView::default(), true);
    let set = c.set().unwrap();
    let nb = set.bones.len();
    let mut q = vec![0f32; nb * 4];
    let mut p = [0f32; 3];
    sample_clip(set, set.clips.get("walk").unwrap(), 0.3, &mut q, &mut p);
    let mut add = make_additive(nb);
    reset_additive(&mut add);
    let mut head = [0f32; 3];
    for body in set.bodies.values() {
        let place = Placement {
            x: 3.0,
            y: 0.2,
            z: -4.0,
            qx: 0.0,
            qy: 0.4f64.sin(),
            qz: 0.0,
            qw: 0.4f64.cos(),
            scale: 1.05,
            head: Some(1.1),
            build: Some(1.15),
            eyes: None,
        };
        let mut columns = vec![0f32; nb * 16];
        let mut rows = vec![0f32; nb * 12 + 8];
        skin(
            set,
            body,
            &q,
            &p,
            &add,
            &place,
            &mut PoseScratch::new(nb),
            &mut columns,
            0,
            &mut head,
            false,
        );
        skin(
            set,
            body,
            &q,
            &p,
            &add,
            &place,
            &mut PoseScratch::new(nb),
            &mut rows,
            8,
            &mut head,
            true,
        );
        let mut m = [0f32; 16];
        for b in 0..nb {
            bone_matrix(&rows, 8, b, &mut m);
            assert_eq!(m.to_vec(), columns[b * 16..b * 16 + 16].to_vec());
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// residentsGround.test.ts

/// Walking speed (m/s) along +x from x = 0, and how long (s).
const SPEED: f64 = 1.3;
const SECONDS: f64 = 4.0;

/// The head's height over the land under it, frame by frame, walking up `land` (None: flat); the floors; `xs` where
/// they were each frame.
fn walk(land: Option<fn(f64, f64) -> f64>) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut c = characters(RecView::default(), false);
    build(
        &mut c,
        &[sim(0, "female", serde_json::json!({}))],
        &[],
        Keep::None,
    );
    if let Some(l) = land {
        c.set_ground(Some(Box::new(l)));
    }
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&FIELDS, tps, tpm, ds);
    let w = |snap: &mut [f32], n: usize| {
        let k = &layout.sim;
        let o = layout.header_len;
        snap[layout.header.speed as usize] = 1.0;
        snap[layout.header.sim_count as usize] = 1.0;
        for (f, v) in [
            (k.id, 0.0),
            (k.x, (SPEED * n as f64) / tps),
            (k.z, 10.0),
            (k.yaw, std::f64::consts::FRAC_PI_2),
            (k.pose, 0.0),
            (k.moving, 1.0),
            (k.partner, -1.0),
            (k.emotion, 1.0),
            (k.object, -1.0),
            (k.action, -1.0),
            (k.mood.unwrap(), 0.5),
        ] {
            snap[(o + f) as usize] = v as f32;
        }
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    w(&mut prev, 0);
    w(&mut curr, 0);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let (mut over, mut floors, mut xs) = (Vec::new(), Vec::new(), Vec::new());
    let mut tick = 0;
    let fps = 60.0;
    for n in 0..(SECONDS * fps) as usize {
        let t = n as f64 / fps;
        let due = (t * tps).floor() as usize;
        while tick < due {
            tick += 1;
            prev.copy_from_slice(&curr);
            w(&mut curr, tick);
        }
        let alpha = (t * tps - tick as f64).min(1.0);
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
        // (Past the first half second: walking, not setting off.)
        if t > 0.5
            && let Some(h) = c.head(0)
        {
            over.push(h[1] - land.map_or(0.0, |l| l(h[0], h[2])));
            floors.push(c.rig(0).unwrap().floor_y);
            xs.push(h[0]);
        }
    }
    (over, floors, xs)
}

#[test]
fn walks_on_a_hill_as_tall_over_it_as_on_flat_ground() {
    let (flat, flat_floors, _) = walk(None);
    let (hill, hill_floors, _) = walk(Some(|x, _| 2.0 + 0.2 * x));
    assert!(flat.len() > 100);
    assert_eq!(hill.len(), flat.len());
    let mean = |a: &[f64]| a.iter().sum::<f64>() / a.len() as f64;
    assert_eq!(flat_floors.iter().fold(0f64, |m, v| m.max(v.abs())), 0.0);
    assert!(hill_floors.iter().fold(f64::INFINITY, |m, &v| m.min(v)) > 2.0);
    assert!((mean(&hill) - mean(&flat)).abs() < 0.06);
    assert!(hill.iter().fold(f64::INFINITY, |m, &v| m.min(v)) > 1.2);
}

#[test]
fn flat_land_changes_nothing() {
    let (none, _, _) = walk(None);
    let (flat, _, _) = walk(Some(|_, _| 0.0));
    assert_eq!(flat, none);
}

#[test]
fn a_step_in_the_ground_is_eased_over_a_few_frames_a_slope_is_followed_as_it_is() {
    const STEP_AT: f64 = (SPEED * SECONDS) / 2.0;
    let (_, floors, _) = walk(Some(|x, _| if x > STEP_AT { 0.4 } else { 0.0 }));
    let jumps: Vec<f64> = floors.windows(2).map(|w| w[1] - w[0]).collect();
    let most = jumps.iter().fold(f64::NEG_INFINITY, |m, &v| m.max(v));
    // No frame takes the whole step: about a third of what is left at 60 frames a second.
    assert!(most < 0.2 && most > 0.05, "{most}");
    // Within 120 ms of the step (7 frames), all but a few centimetres of it taken.
    let at = floors.iter().position(|&f| f > 0.01).unwrap();
    assert!(at > 0);
    assert!(floors[at + 7] > 0.38);
    // A slope (1 in 5) is followed frame by frame, nothing eased.
    let (_, floors, xs) = walk(Some(|x, _| 2.0 + 0.2 * x));
    for i in 0..floors.len() {
        assert!((floors[i] - (2.0 + 0.2 * xs[i])).abs() < 0.5);
    }
}
