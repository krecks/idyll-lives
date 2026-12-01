//! `cargo blend-analysis` (was `tools/characters/blend_analysis.ts`): exploratory, prints numbers. What the runtime's
//! crossfade pipeline does to the baked clips: how wide the transitions it starts are, the clips that bake a big pelvis
//! yaw, the pop when a fade is interrupted under the 0.5 rule, the upper-body clip swapped at full weight, nlerp against
//! slerp, and (section 6) how far a foot on the floor travels over a start and a stop (`transitions`).

use client_scene::characters::actions::{action, step_in};
use client_scene::characters::clips::clip_defs;
use client_scene::characters::clips::dsl::bake;
use client_scene::characters::data::{CharacterSet, Clip};
use client_scene::characters::pose::sample_clip;

use crate::transitions::{PHASES, STAGES, TRAVEL_LIMIT, measure, summarise};
use crate::worldsample::fixed;

/// The `ACTIONS` the TS tool reads, in the table's order, with whether `stand` is a plain list and whether `sit` is a clip name (a
/// function of the object is skipped by that tool); and the keys of `STEP_IN`, in its order.
const TAGS: [(&str, bool, bool); 33] = [
    ("eat", true, false),
    ("cook", false, true),
    ("type", true, true),
    ("write", true, false),
    ("watch", true, false),
    ("play", false, true),
    ("music", true, false),
    ("paint", true, false),
    ("exercise", false, true),
    ("run", true, false),
    ("lift", true, false),
    ("dance", true, false),
    ("talk", true, false),
    ("sing", true, false),
    ("water", true, false),
    ("cuddle", true, false),
    ("feed", true, true),
    ("change", true, false),
    ("prune", true, false),
    ("tinker", false, true),
    ("admire", true, false),
    ("phone", true, false),
    ("phoneScreen", true, true),
    ("listen", true, false),
    ("meditate", true, false),
    ("knock", true, false),
    ("chop", true, false),
    ("stir", true, false),
    ("flip", true, false),
    ("serve", true, false),
    ("mix", true, false),
    ("buy", true, false),
    ("sell", true, false),
];
const STEP_IN_KEYS: [&str; 34] = [
    "drinkingFountain",
    "phoneBooth",
    "climbingFrame",
    "slide",
    "poolTable",
    "foosball",
    "hotHeaded.smashBin",
    "energetic.boulderingWall",
    "yogaMat",
    "whiteboard",
    "wallCabinet:fetch",
    "wallCabinetGlass:fetch",
    "wallCabinetCorner:fetch",
    "chinaCabinet:fetch",
    "grandfatherClock:tinker",
    "flowerbed:tend",
    "flowerbed:smell",
    "lawnMower",
    "basketballHoop:exercise",
    "energetic.streetballHoop:exercise",
    "romantic.roseArbourSwing:prune",
    "foodie.cookbookLectern:read",
    "trainTable:play",
    "busStop",
    "kind.songbirdFeeder:garden",
    "trashCan:clean",
    "microwave",
    "cheerful.karaokeMachine",
    "outgoing.karaokeStage",
    "telescope:look",
    "garden.apple:eat",
    "garden.lemonTree:harvest",
    "ballPit",
    "playTent",
];

#[derive(Clone, Default)]
struct D {
    max: f64,
    bone: usize,
    rms: f64,
}
struct Edge {
    a: String,
    b: String,
    fade: f64,
    why: String,
}

struct Ctx<'a> {
    set: &'a CharacterSet,
    clips: &'a [(String, Clip)],
    nb: usize,
}
impl Ctx<'_> {
    fn clip(&self, n: &str) -> Option<&Clip> {
        self.clips.iter().find(|(k, _)| k == n).map(|(_, c)| c)
    }
    fn dur(&self, n: &str) -> f64 {
        self.clip(n).map_or(f64::NAN, |c| c.duration)
    }
    fn pose(&self, n: &str, t: f64, q: &mut [f32]) {
        let c = self.clip(n).unwrap_or_else(|| panic!("no clip {n}"));
        sample_clip(self.set, c, t, q, &mut [0f32; 3]);
    }
    fn last(&self, n: &str) -> f64 {
        (self.dur(n) - 1.0 / self.set.fps).max(0.0)
    }
    fn samples(&self, n: &str) -> [f64; 5] {
        let d = self.dur(n);
        [0.0, d * 0.25, d * 0.5, d * 0.75, self.last(n)]
    }
    /// Angle (deg) between two local rotations.
    fn ang(a: &[f32], b: &[f32], k: usize) -> f64 {
        let o = k * 4;
        let d = (0..4)
            .map(|i| f64::from(a[o + i]) * f64::from(b[o + i]))
            .sum::<f64>()
            .abs();
        2.0 * d.min(1.0).acos() * 180.0 / std::f64::consts::PI
    }
    fn diff(&self, a: &[f32], b: &[f32], mask: Option<&[f32]>) -> D {
        let (mut max, mut at, mut sum) = (0.0, 0, 0.0);
        for k in 0..self.nb {
            if mask.is_some_and(|m| m[k] <= 0.0) {
                continue;
            }
            let d = Self::ang(a, b, k);
            sum += d * d;
            if d > max {
                (max, at) = (d, k);
            }
        }
        D {
            max,
            bone: at,
            rms: (sum / self.nb as f64).sqrt(),
        }
    }
    fn widest(&self, a: &str, b: &str, mask: Option<&[f32]>) -> D {
        let (mut q1, mut q2) = (vec![0f32; self.nb * 4], vec![0f32; self.nb * 4]);
        let mut worst = D {
            max: 0.0,
            bone: 0,
            rms: 0.0,
        };
        let mut named = false;
        for ta in self.samples(a) {
            self.pose(a, ta, &mut q1);
            for tb in self.samples(b) {
                self.pose(b, tb, &mut q2);
                let d = self.diff(&q1, &q2, mask);
                let rms = d.rms;
                if d.max > worst.max {
                    worst = d;
                    named = true;
                }
                if rms > worst.rms {
                    worst.rms = rms;
                }
            }
        }
        let _ = named;
        worst
    }
}

fn nlerp(a: &[f32], b: &[f32], t: f64, out: &mut [f32], nb: usize) {
    for k in 0..nb {
        let o = k * 4;
        let mut v = [
            f64::from(b[o]),
            f64::from(b[o + 1]),
            f64::from(b[o + 2]),
            f64::from(b[o + 3]),
        ];
        if (0..4).map(|i| f64::from(a[o + i]) * v[i]).sum::<f64>() < 0.0 {
            v = v.map(|x| -x);
        }
        let m: [f64; 4] =
            std::array::from_fn(|i| f64::from(a[o + i]) + (v[i] - f64::from(a[o + i])) * t);
        let l = 1.0 / m.iter().map(|x| x * x).sum::<f64>().sqrt();
        for i in 0..4 {
            out[o + i] = (m[i] * l) as f32;
        }
    }
}
fn slerp(a: &[f32], b: &[f32], t: f64, out: &mut [f32], nb: usize) {
    for k in 0..nb {
        let o = k * 4;
        let mut v = [
            f64::from(b[o]),
            f64::from(b[o + 1]),
            f64::from(b[o + 2]),
            f64::from(b[o + 3]),
        ];
        let mut dot = (0..4).map(|i| f64::from(a[o + i]) * v[i]).sum::<f64>();
        if dot < 0.0 {
            v = v.map(|x| -x);
            dot = -dot;
        }
        let th = dot.min(1.0).acos();
        let s = th.sin();
        let ka = if s < 1e-6 {
            1.0 - t
        } else {
            ((1.0 - t) * th).sin() / s
        };
        let kb = if s < 1e-6 { t } else { (t * th).sin() / s };
        for i in 0..4 {
            out[o + i] = (f64::from(a[o + i]) * ka + v[i] * kb) as f32;
        }
    }
}
fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}
fn pad(s: String, n: usize) -> String {
    format!("{s:>n$}")
}
fn pad_end(s: &str, n: usize) -> String {
    format!("{s:<n$}")
}
fn q(v: &[f64], p: f64) -> f64 {
    v[((v.len() - 1) as f64 * p).floor() as usize]
}

pub fn main_with(_args: &[String]) -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("blend_analysis: {e}");
            1
        }
    }
}

fn run() -> Result<(), String> {
    let (set, _) = crate::clipcheck::load_set(
        &crate::repo_root().join("web/public/assets/characters/rig.json"),
    )?;
    let baked = bake(&clip_defs(), &set);
    let clips: Vec<(String, Clip)> = baked
        .0
        .iter()
        .map(|(k, c)| (k.clone(), c.clone()))
        .collect();
    let nb = set.bones.len();
    let cx = Ctx {
        set: &set,
        clips: &clips,
        nb,
    };
    let bone = |n: &str| set.bone[n];
    let (mut q1, mut q2, mut qn, mut qs) = (
        vec![0f32; nb * 4],
        vec![0f32; nb * 4],
        vec![0f32; nb * 4],
        vec![0f32; nb * 4],
    );
    let bone_name = |i: usize| set.bones[i].as_str();

    let mut upper = vec![0f32; nb];
    #[allow(clippy::needless_range_loop)]
    for b in 0..nb {
        let (mut p2, mut w) = (b as i64, 0.0);
        while p2 >= 0 {
            let n = bone_name(p2 as usize);
            if n == "spine_02" {
                w = 1.0;
                break;
            }
            if n == "spine_01" && p2 as usize == b {
                w = 0.5;
            }
            p2 = i64::from(set.parents[p2 as usize]);
        }
        upper[b] = w;
    }

    // --- 1. the transitions the runtime starts ---
    let mut edges: Vec<Edge> = vec![];
    let mut add = |a: &str, b: &str, fade: f64, why: String| {
        if a == b
            || cx.clip(a).is_none()
            || cx.clip(b).is_none()
            || edges.iter().any(|e| e.a == a && e.b == b)
        {
            return;
        }
        edges.push(Edge {
            a: a.into(),
            b: b.into(),
            fade,
            why,
        });
    };
    const SEQ_FADE: f64 = 0.3;
    for (tag, stands, sits) in TAGS {
        let Some(act) = action(tag, "", 1.0, "", false, false) else {
            continue;
        };
        if let Some(seq) = act.stand.as_ref().filter(|s| stands && !s.is_empty()) {
            add("idle", &seq[0], 0.25, format!("{tag} start"));
            add("walk", &seq[0], 0.25, format!("{tag} start (walked in)"));
            for i in 0..seq.len() - 1 {
                add(&seq[i], &seq[i + 1], SEQ_FADE, format!("{tag} step"));
            }
            add(
                &seq[seq.len() - 1],
                &seq[0],
                SEQ_FADE,
                format!("{tag} repeat"),
            );
            add(&seq[seq.len() - 1], "idle", 0.25, format!("{tag} end"));
            add(
                &seq[seq.len() - 1],
                "walk",
                0.25,
                format!("{tag} end (walk off)"),
            );
        }
        if let Some(sit) = act.sit.as_deref().filter(|s| sits && !s.is_empty()) {
            add("sitDown", sit, SEQ_FADE, format!("{tag} seated"));
            add(sit, "standUp", SEQ_FADE, format!("{tag} up"));
        }
    }
    for key in STEP_IN_KEYS {
        let Some(step) = step_in(key) else { continue };
        for by in &step.by {
            let seq = &by.clips;
            if seq.is_empty() {
                continue;
            }
            add("idle", &seq[0], 0.25, format!("{key} step in"));
            add("walk", &seq[0], 0.25, format!("{key} step in (walked)"));
            for i in 0..seq.len() - 1 {
                add(&seq[i], &seq[i + 1], SEQ_FADE, format!("{key} step"));
            }
            add(&seq[seq.len() - 1], "idle", 0.25, format!("{key} step out"));
        }
    }
    for (a, b, f, w) in [
        ("idle", "walk", 0.25, "locomotion"),
        ("walk", "idle", 0.25, "locomotion"),
        ("walk", "jogAlong", 0.25, "locomotion"),
        ("jogAlong", "walk", 0.25, "locomotion"),
        ("sitDown", "sit", SEQ_FADE, "sitting"),
        ("sit", "standUp", SEQ_FADE, "standing"),
        ("standUp", "walk", 0.25, "rising"),
    ] {
        add(a, b, f, w.into());
    }
    struct Row {
        e: Edge,
        d: D,
        worst: f64,
    }
    let mut rows: Vec<Row> = edges
        .into_iter()
        .map(|e| {
            cx.pose(&e.a, cx.last(&e.a), &mut q1);
            cx.pose(&e.b, 0.0, &mut q2);
            let d = cx.diff(&q1, &q2, None);
            let worst = cx.widest(&e.a, &e.b, None).max;
            Row { e, d, worst }
        })
        .collect();
    rows.sort_by(|x, y| y.d.max.total_cmp(&x.d.max));
    let over = |d: f64| rows.iter().filter(|r| r.d.max > d).count();
    let mut h: Vec<f64> = rows.iter().map(|r| r.d.max).collect();
    h.sort_by(f64::total_cmp);
    println!(
        "  handoff width: median {}°, p90 {}°, max {}°",
        fixed(h[h.len() / 2], 0),
        fixed(h[(h.len() as f64 * 0.9).floor() as usize], 0),
        fixed(h[h.len() - 1], 0)
    );
    println!(
        "clips: {}; transitions the runtime can start (ACTIONS + STEP_IN): {}",
        clips.len(),
        rows.len()
    );
    println!(
        "  over 45°: {}, over 90°: {}, over 120°: {}",
        over(45.0),
        over(90.0),
        over(120.0)
    );
    println!(
        "\n=== 1. widest reachable transitions at the handoff (deg; `worst` = any phase pair) ==="
    );
    for r in rows.iter().take(15) {
        println!(
            "  {}° (worst {}°) rms {}° {} {} -> {}   ({}, fade {}s)",
            pad(fixed(r.d.max, 0), 4),
            pad(fixed(r.worst, 0), 3),
            pad(fixed(r.d.rms, 0), 2),
            pad_end(bone_name(r.d.bone), 11),
            r.e.a,
            r.e.b,
            r.e.why,
            client_base::js::number_to_string(r.e.fade)
        );
    }

    // --- 2. baked pelvis yaw ---
    let mut spinners: Vec<(String, f64)> = vec![];
    for (n, _) in &clips {
        let mut max = 0.0f64;
        let d = cx.dur(n);
        let ts = std::iter::once(0.0).chain((0..20).map(|i| d * f64::from(i + 1) / 20.0));
        for t in ts {
            cx.pose(n, t, &mut q1);
            let o = bone("pelvis") * 4;
            let (x, y, z, w) = (
                f64::from(q1[o]),
                f64::from(q1[o + 1]),
                f64::from(q1[o + 2]),
                f64::from(q1[o + 3]),
            );
            max = max.max(2.0 * x.hypot(y).hypot(z).atan2(w.abs()) * 180.0 / std::f64::consts::PI);
        }
        if max > 45.0 {
            spinners.push((n.clone(), max));
        }
    }
    spinners.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("\n=== 2. clips that turn the pelvis by more than 45° (baked yaw, deg) ===");
    let list: Vec<String> = spinners
        .iter()
        .take(18)
        .map(|s| format!("{} {}°", s.0, fixed(s.1, 0)))
        .collect();
    println!(
        "  {}/{}: {}{}",
        spinners.len(),
        clips.len(),
        list.join(", "),
        if spinners.len() > 18 { ", …" } else { "" }
    );
    let spin_edges: Vec<&Row> = rows
        .iter()
        .filter(|r| spinners.iter().any(|s| s.0 == r.e.a || s.0 == r.e.b) && r.d.max > 90.0)
        .collect();
    let names: Vec<String> = spin_edges
        .iter()
        .take(6)
        .map(|r| format!("{}->{}", r.e.a, r.e.b))
        .collect();
    println!(
        "  reachable transitions over 90° that involve one: {} ({})",
        spin_edges.len(),
        names.join(", ")
    );

    // --- 3. interrupting a fade ---
    println!("\n=== 3. pop when a fade is interrupted at the worst weight under the 0.5 rule ===");
    let w_i = 0.499;
    let mut pops: Vec<(usize, D)> = vec![];
    for (i, r) in rows.iter().enumerate() {
        let mut worst = D::default();
        let starts: Vec<f64> = if cx.clip(&r.e.a).is_some_and(|c| c.looped) {
            cx.samples(&r.e.a).to_vec()
        } else {
            vec![cx.last(&r.e.a)]
        };
        for t0 in starts {
            for f in [0.5, 0.75, 0.999] {
                let dt = f * r.e.fade;
                let w = f * 0.5;
                cx.pose(&r.e.a, cx.dur(&r.e.a).min(t0 + dt), &mut q1);
                cx.pose(&r.e.b, (cx.dur(&r.e.b) - 1.0 / set.fps).min(dt), &mut q2);
                nlerp(&q1, &q2, smooth(w), &mut qn, nb);
                let d = cx.diff(&qn, &q2, None);
                if d.max > worst.max {
                    worst = d;
                }
            }
        }
        pops.push((i, worst));
    }
    pops.sort_by(|x, y| y.1.max.total_cmp(&x.1.max));
    let mut pop_vals: Vec<f64> = pops.iter().map(|p| p.1.max).collect();
    pop_vals.sort_by(f64::total_cmp);
    println!(
        "  median {}°, p90 {}°, max {}°; over 30°: {}/{}",
        fixed(q(&pop_vals, 0.5), 0),
        fixed(q(&pop_vals, 0.9), 0),
        fixed(pop_vals[pop_vals.len() - 1], 0),
        pop_vals.iter().filter(|v| **v > 30.0).count(),
        pop_vals.len()
    );
    for (i, pop) in pops.iter().take(10) {
        let r = &rows[*i];
        let frames = (w_i * r.e.fade * 60.0).round();
        println!(
            "  {}° at {} rms {}°  {} -> {} (fade {}s, {} frames at 60 fps at risk)",
            pad(fixed(pop.max, 0), 3),
            pad_end(bone_name(pop.bone), 11),
            pad(fixed(pop.rms, 0), 2),
            r.e.a,
            r.e.b,
            client_base::js::number_to_string(r.e.fade),
            frames
        );
    }

    // --- 3b ---
    println!(
        "\n=== 3b. the pop left, by the weight `start` keeps `prev` up to (one-line change) ==="
    );
    for t in [0.5, 0.7, 0.85, 0.9, 0.95] {
        let mut left: Vec<f64> = rows.iter().map(|r| (1.0 - smooth(t)) * r.d.max).collect();
        left.sort_by(f64::total_cmp);
        println!(
            "  T={}: pop median {}°, p90 {}°, max {}°",
            client_base::js::number_to_string(t),
            pad(fixed(q(&left, 0.5), 1), 4),
            pad(fixed(q(&left, 0.9), 1), 5),
            pad(fixed(left[left.len() - 1], 1), 5)
        );
    }

    // --- 4. upper-body clip swapped at full weight ---
    println!("\n=== 4. upper-body clip swapped at full weight (residents.ts:2089) ===");
    for (a, b) in [
        ("carry", "eat"),
        ("carry", "carryOne"),
        ("eat", "drink"),
        ("brushHair", "carry"),
        ("phoneText", "eat"),
        ("carry", "phoneText"),
    ] {
        if cx.clip(a).is_none() || cx.clip(b).is_none() {
            println!("  {a} -> {b}: missing");
            continue;
        }
        let d = cx.widest(a, b, Some(&upper));
        println!(
            "  {a} -> {b}: {}° at {} in one frame (weight stays 1)",
            fixed(d.max, 0),
            bone_name(d.bone)
        );
    }
    println!(
        "  the upper layer takes over fully: {}/{nb} bones, half: {}",
        upper.iter().filter(|w| **w == 1.0).count(),
        upper.iter().filter(|w| **w == 0.5).count()
    );

    // --- 5. nlerp vs slerp ---
    println!("\n=== 5. nlerp vs slerp, for the widest transitions ===");
    let (mut dev, mut dev_bone, mut dev_pair, mut dev_why) = (0.0, 0, 0.0, String::new());
    for r in rows.iter().take(30) {
        for ta in cx.samples(&r.e.a) {
            cx.pose(&r.e.a, ta, &mut q1);
            for tb in cx.samples(&r.e.b) {
                cx.pose(&r.e.b, tb, &mut q2);
                nlerp(&q1, &q2, 0.5, &mut qn, nb);
                slerp(&q1, &q2, 0.5, &mut qs, nb);
                let d = cx.diff(&qn, &qs, None);
                if d.max > dev {
                    (dev, dev_bone, dev_pair, dev_why) = (
                        d.max,
                        d.bone,
                        cx.diff(&q1, &q2, None).max,
                        format!("{} -> {}", r.e.a, r.e.b),
                    );
                }
            }
        }
    }
    println!(
        "  midpoint: worst {}° off ({}) on {}, a {}° pair",
        fixed(dev, 1),
        bone_name(dev_bone),
        dev_why,
        fixed(dev_pair, 0)
    );
    let rate = |a: f64, t: f64, n: bool| {
        let rad = a * std::f64::consts::PI / 180.0;
        if n {
            2.0 * ((1.0 - t) * (rad / 2.0).sin()).atan2((1.0 - t) * (rad / 2.0).cos() + t) * 180.0
                / std::f64::consts::PI
        } else {
            a * t
        }
    };
    let (mut err, mut pair, mut why) = (0.0, 0.0, String::new());
    for r in rows.iter().take(30) {
        for t in [0.15, 0.25, 0.35, 0.65, 0.75, 0.85] {
            let e = (rate(r.d.max, t, true) - rate(r.d.max, t, false)).abs();
            if e > err {
                (err, pair, why) = (e, r.d.max, format!("{} -> {}", r.e.a, r.e.b));
            }
        }
    }
    println!(
        "  rate: worst {}° of arc off the constant rate on {}, a {}° pair (max swing speed x{})",
        fixed(err, 1),
        why,
        fixed(pair, 0),
        fixed(1.0 / (pair * std::f64::consts::PI / 720.0).cos(), 2)
    );
    let near = rows
        .iter()
        .filter(|r| (r.d.max * std::f64::consts::PI / 360.0).cos().abs() < 0.1)
        .count();
    println!(
        "  near-antipodal handoffs (|dot| < 0.1, the sign of the arc ambiguous): {near}/{}",
        rows.len()
    );

    // --- 6. a foot on the floor over a start and a stop ---
    let mm = |v: f64| pad(fixed(v * 1000.0, 0), 4);
    println!(
        "\n=== 6. a foot on the floor: its travel (mm) setting off and stopping at 1.5 m/s, the worse foot, over {PHASES} parts of the stride (the runtime's own posing; at most {} and {}) ===",
        client_base::js::number_to_string(TRAVEL_LIMIT.0 * 1000.0),
        client_base::js::number_to_string(TRAVEL_LIMIT.1 * 1000.0)
    );
    let bodies: Vec<String> = set.bodies.iter().map(|(k, _)| k.clone()).collect();
    let stages: Vec<String> = STAGES.iter().map(|s| s.to_string()).collect();
    for s in summarise(&measure(&bodies, &stages)?) {
        println!(
            "  {}{} start: mean {}, most {}   stop: mean {}, most {}   plain walking: {} a second",
            pad_end(&s.body, 7),
            pad_end(&s.stage, 11),
            mm(s.start.0),
            mm(s.start.1),
            mm(s.stop.0),
            mm(s.stop.1),
            mm(s.walk)
        );
    }
    Ok(())
}
