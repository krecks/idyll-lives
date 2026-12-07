//! `cargo check-clips`: checks the residents' clips (`client-scene`'s `characters::clips`) baked on the built rig (was
//! `tools/characters/check_clips.ts`):
//!
//! ```text
//! cargo check-clips [rig.json] [--body male|female|all] [--stage <stage>[,<stage>...]|all] [--update-baseline] [--reach]
//! ```
//!
//! - `--body`: the bodies to check on (default `male`, the reference). `--stage`: the life stages (`baby`, `child`,
//!   `teen`, `youngAdult`, `adult`, `elder`, or `all`; default `youngAdult,baby`).
//! - `--reach`: also list every limb an IK solve placed whose target was out of its reach or inside its fold.
//! - `--update-baseline`: rewrite `tools/characters/clip-baseline.json` with this run's failures, keeping the entries
//!   of bodies and stages it didn't check, and exit 0.
//!
//! What it checks: every clip the runtime plays exists with the right loop flag; no NaNs; loops wrap seamlessly; the
//! planted foot of the locomotion clips slides less than 1 cm per cycle against the ground speed, a foot flat on the
//! floor in any other loop (or the short one-shots) stays put, and so does one while the body turns on the spot;
//! every clip's length is within 15 % of its target; seated on a 0.45 m seat (a child's on the kids' chair) the feet
//! reach the floor, on each deep seat the knees clear its front, the seated clips keep `sit`'s pelvis; on the floor no
//! knee or ankle goes under it; `lie` lies straight and down; the baby's lying clips keep the baby on the mattress
//! and inside the crib. Loop flags, NaNs, seams and lengths are the same on every skeleton: they are checked once
//! (body and stage `*`). A failure listed in the baseline is printed as known and doesn't fail; a listed one that
//! no longer fails is printed as fixed (remove it). Exits non-zero on a new failure.
//!
//! Not here: how far a foot on the floor travels while a resident starts or stops walking (`transitions.ts`, which runs
//! the residents' runtime on a scripted snapshot): see `crate::transitions`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use client_scene::characters::actions::gait_sway;
use client_scene::characters::clips::clip_defs;
use client_scene::characters::clips::dsl::{ClipDef, bake_with_report};
use client_scene::characters::clips::games::{BOULDER, FOOS, FOOS_LANES, POOL, SMASH, foos_clip};
use client_scene::characters::clips::ik::turned;
use client_scene::characters::clips::locomotion::{
    turn_angles, turn_clip, turn_def, turn_seconds, turn_share,
};
use client_scene::characters::clips::low::{KNEEL_TABLE, SIT_LOW};
use client_scene::characters::clips::play::{BALL_PIT, HOUSE_PLAY, PLAY_TENT};
use client_scene::characters::clips::reach::{BOARD, CHEST, CLOCK, FEEDER, PRESS, PUT_AWAY};
use client_scene::characters::clips::rides::{
    BUNK_DOWN, BUNK_UP, RIDE_HORSE, RIDE_ROUND, RIDE_SEESAW, RIDE_SPRING, RIDE_SWING, ROW, ROW_S,
    SLIDE, SWING_S,
};
use client_scene::characters::clips::seated::FLOOR_SITS;
use client_scene::characters::clips::shot::{SHOT, STREET_SHOT};
use client_scene::characters::clips::street::{CLIMB, CLIMB_LANES, FOUNTAIN, Size, climb_clip};
use client_scene::characters::clips::uses::{
    CUT_ROSE, EYEPIECE, LECTERN, PICK_APPLE, PICK_HIGH, PICK_LEMON, SHOWER_CHILD,
};
use client_scene::characters::data::{CharacterSet, Clip};
use client_scene::characters::seat_fit::{
    LegSide, SEAT_FIT, feet_down, leg_turn, perch, seat_size,
};
use serde_json::{Value, json};

use crate::ordered::Node;
use crate::worldsample::fixed;

pub const USAGE: &str = "usage: cargo check-clips [rig.json] [--body male|female|all] [--stage baby|child|teen|youngAdult|adult|elder[,..]|all] [--update-baseline] [--reach]";

const STAGES: [&str; 6] = ["baby", "child", "teen", "youngAdult", "adult", "elder"];
const SEAT_HEIGHT: f64 = 0.45;
/// The baby lying in the crib: how far out to the side a joint may reach (m, reference skeleton).
const BABY_REACH: f64 = 0.6;

type Q = [f64; 4];
type P = [f64; 3];

/// An insertion-ordered map (the TS's object: a later key of the same name replaces the value where it stood).
#[derive(Default)]
struct Ordered<T>(Vec<(String, T)>);

impl<T> Ordered<T> {
    fn set(&mut self, k: impl Into<String>, v: T) {
        let k = k.into();
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k, v)),
        }
    }
    fn get(&self, k: &str) -> Option<&T> {
        self.0.iter().find(|e| e.0 == k).map(|e| &e.1)
    }
}

/// A clip's sizes (the tallest first): the shortest resident each is for (m) and its clips (one per lane for the laned ones).
type Sized = Vec<(f64, Vec<String>)>;

fn one<F>(sizes: &[Size<F>]) -> Sized {
    sizes
        .iter()
        .map(|s| (s.min, vec![s.clip.clone()]))
        .collect()
}

fn laned<F>(sizes: &[Size<F>], lanes: usize, name: impl Fn(&str, usize) -> String) -> Sized {
    sizes
        .iter()
        .map(|s| (s.min, (0..lanes).map(|l| name(&s.clip, l)).collect()))
        .collect()
}

/// The turns on the spot: every size each way, a grown-up's and a child's.
struct Turn {
    clip: String,
    deg: i32,
    sgn: f64,
    child: bool,
}

fn turns() -> Vec<Turn> {
    turn_angles()
        .into_iter()
        .flat_map(|deg| {
            [1.0, -1.0].into_iter().flat_map(move |sgn| {
                [false, true].into_iter().map(move |child| Turn {
                    clip: turn_clip(deg, sgn > 0.0, child),
                    deg,
                    sgn,
                    child,
                })
            })
        })
        .collect()
}

/// The clips made in sizes (the tallest first), with whether they loop and their length (s).
fn sized() -> Vec<(Sized, bool, f64)> {
    let mut list: Vec<(Sized, bool, f64)> = vec![
        (one(&FOUNTAIN), true, 3.0),
        (laned(&CLIMB, CLIMB_LANES.len(), climb_clip), true, 13.0),
        (laned(&FOOS, FOOS_LANES.len(), foos_clip), true, 3.2),
        (one(&POOL), true, 8.0),
        (one(&SMASH), true, 3.4),
        (one(&BOULDER), true, 16.0),
        (one(&BALL_PIT), true, 12.0),
        (one(&PLAY_TENT), true, 24.0),
        (one(&HOUSE_PLAY), true, 24.0),
        (one(&SLIDE), true, 14.0),
        (one(&BUNK_UP), false, 7.0),
        (one(&BUNK_DOWN), false, 6.5),
        (one(&RIDE_HORSE), true, 2.4),
        (one(&RIDE_SPRING), true, 2.0),
        (one(&RIDE_SEESAW), true, 2.8),
        (one(&RIDE_ROUND), true, 2.4),
        (one(&RIDE_SWING), true, SWING_S),
        (one(&ROW), true, ROW_S),
        (one(&EYEPIECE), true, 6.0),
        (one(&PICK_APPLE), false, 3.3),
        (one(&PICK_LEMON), false, 3.3),
        (one(&PICK_HIGH), true, 3.2),
        (one(&CUT_ROSE), true, 3.2),
        (one(&LECTERN), true, 6.0),
        (
            vec![
                (SHOWER_CHILD, vec!["shower".into()]),
                (0.0, vec!["showerChild".into()]),
            ],
            true,
            14.0,
        ),
    ];
    for (_, s) in PUT_AWAY.iter() {
        list.push((one(s), true, 3.2));
    }
    list.extend([
        (one(&CLOCK), true, 4.5),
        (one(&FEEDER), true, 4.0),
        (one(&BOARD), true, 6.0),
        (one(&CHEST), true, 6.4),
        (one(&PRESS), true, 4.0),
        (one(&SHOT), true, 3.2),
        (one(&STREET_SHOT), true, 3.2),
        (one(&KNEEL_TABLE), true, 6.0),
        (one(&SIT_LOW), true, 5.0),
    ]);
    list
}

/// The socials' clips (clips/social.ts) and their lengths (s).
const SOCIAL: [(&str, f64); 17] = [
    ("compliment", 3.0),
    ("deepTalk", 4.0),
    ("flirt", 3.2),
    ("sweetTalk", 3.4),
    ("argue", 2.2),
    ("insult", 2.4),
    ("apologize", 3.4),
    ("joke", 2.8),
    ("introduce", 3.0),
    ("askPartner", 3.2),
    ("breakUp", 3.0),
    ("prank", 2.6),
    ("laugh", 2.0),
    ("shrug", 2.4),
    ("rebuffed", 2.6),
    ("refuse", 2.4),
    ("phoneText", 3.0),
];

/// A skeleton: a body at a life stage, as the runtime poses it (scale 1).
struct Skeleton {
    body: String,
    stage: String,
    rest_t: Vec<f64>,
    pelvis_scale: f64,
    seat_drop: Option<f64>,
    height: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Failure {
    clip: String,
    check: String,
    what: String,
    body: String,
    stage: String,
}

impl Failure {
    fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.clip, self.check, self.what, self.body, self.stage
        )
    }
}

struct Rig {
    json: Value,
    bones: Vec<String>,
    parents: Vec<i64>,
    clip_bones: usize,
    fps: f64,
    source_pelvis: P,
}

impl Rig {
    fn bone(&self, name: &str) -> usize {
        self.bones
            .iter()
            .position(|b| b == name)
            .unwrap_or_else(|| panic!("no bone {name}"))
    }
    fn skeleton(&self, body: &str, stage: &str) -> Result<Skeleton, String> {
        let b = &self.json["bodies"][body];
        let s = if b["stage"] == stage {
            b
        } else {
            &b["stages"][stage]
        };
        if s.is_null() {
            return Err(format!("check_clips: {body} has no {stage} stage"));
        }
        Ok(Skeleton {
            body: body.into(),
            stage: stage.into(),
            rest_t: s["restT"]
                .as_array()
                .map_or(vec![], |a| a.iter().filter_map(Value::as_f64).collect()),
            pelvis_scale: s["pelvisScale"].as_f64().unwrap_or(1.0),
            seat_drop: s["seatDrop"].as_f64(),
            height: s["height"].as_f64().unwrap_or(0.0),
        })
    }
}

// --- maths ----------------------------------------------------------------------------------------

fn quat(c: &Clip, cb: usize, f: usize, b: usize) -> Q {
    let o = (f * cb + b) * 4;
    [0, 1, 2, 3].map(|k| f64::from(c.q[o + k]) / 32767.0)
}

fn angle(a: Q, b: Q) -> f64 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]).abs();
    2.0 * d.min(1.0).acos() * 180.0 / std::f64::consts::PI
}

fn qmul(a: Q, b: Q) -> Q {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn rotate(q: Q, v: P) -> P {
    let t = [
        2.0 * (q[1] * v[2] - q[2] * v[1]),
        2.0 * (q[2] * v[0] - q[0] * v[2]),
        2.0 * (q[0] * v[1] - q[1] * v[0]),
    ];
    [
        v[0] + q[3] * t[0] + (q[1] * t[2] - q[2] * t[1]),
        v[1] + q[3] * t[1] + (q[2] * t[0] - q[0] * t[2]),
        v[2] + q[3] * t[2] + (q[0] * t[1] - q[1] * t[0]),
    ]
}

fn hypot3(a: P, b: P) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// What the check holds: the rig, the baked clips, the failures so far.
struct Check {
    rig: Rig,
    clips: Vec<(String, Clip)>,
    failures: Vec<(Failure, String)>,
    pelvis: usize,
    ref_height: f64,
    sized: Vec<(Sized, bool, f64)>,
    turns: Vec<Turn>,
    planted: BTreeSet<String>,
    deep: Vec<(String, f64, f64, f64)>,
}

impl Check {
    fn clip(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.0 == name).map(|c| &c.1)
    }

    fn fail(&mut self, sk: Option<&Skeleton>, clip: &str, check: &str, what: &str, msg: String) {
        let f = Failure {
            clip: clip.into(),
            check: check.into(),
            what: what.into(),
            body: sk.map_or("*".into(), |s| s.body.clone()),
            stage: sk.map_or("*".into(), |s| s.stage.clone()),
        };
        self.failures.push((f, msg));
    }

    /// World joint positions of frame `f` on `sk` (rest rotations are the identity), as pose.ts `skin` at scale 1;
    /// `add`: model-space rotations per bone, as the runtime's `addRotation`.
    fn fk(&self, c: &Clip, f: usize, sk: &Skeleton, add: Option<&HashMap<usize, Q>>) -> Vec<P> {
        let (n, cb) = (self.rig.bones.len(), self.rig.clip_bones);
        let mut wq: Vec<Q> = Vec::with_capacity(n);
        let mut wt: Vec<P> = Vec::with_capacity(n);
        let sp = self.rig.source_pelvis;
        for b in 0..n {
            let lq = if b < cb {
                quat(c, cb, f, b)
            } else {
                [0.0, 0.0, 0.0, 1.0]
            };
            let mut t = [sk.rest_t[b * 3], sk.rest_t[b * 3 + 1], sk.rest_t[b * 3 + 2]];
            if b == self.pelvis {
                for k in 0..3 {
                    t[k] += (f64::from(c.pelvis[f * 3 + k]) - sp[k]) * sk.pelvis_scale;
                }
            }
            let p = self.rig.parents[b];
            let q;
            if p < 0 {
                q = lq;
                wt.push(t);
            } else {
                let p = p as usize;
                let r = rotate(wq[p], t);
                wt.push([wt[p][0] + r[0], wt[p][1] + r[1], wt[p][2] + r[2]]);
                q = qmul(wq[p], lq);
            }
            wq.push(match add.and_then(|a| a.get(&b)) {
                Some(a) => qmul(*a, q),
                None => q,
            });
        }
        wt
    }

    fn rest(&self) -> Clip {
        let cb = self.rig.clip_bones;
        Clip {
            name: "rest".into(),
            frames: 1,
            looped: false,
            q: (0..cb * 4)
                .map(|k| if k % 4 == 3 { 32767 } else { 0 })
                .collect(),
            pelvis: self.rig.source_pelvis.map(|v| v as f32).to_vec(),
            speed: 0.0,
            duration: 0.0,
        }
    }

    fn knee_bend(&self, w: &[P], side: &str) -> f64 {
        let [a, k, f] = ["thigh", "calf", "foot"].map(|j| w[self.rig.bone(&format!("{j}_{side}"))]);
        let u = [k[0] - a[0], k[1] - a[1], k[2] - a[2]];
        let v = [f[0] - k[0], f[1] - k[1], f[2] - k[2]];
        ((u[0] * v[0] + u[1] * v[1] + u[2] * v[2])
            / u[0].hypot(u[1]).hypot(u[2])
            / v[0].hypot(v[1]).hypot(v[2]))
        .acos()
            * 180.0
            / std::f64::consts::PI
    }

    /// A leg of the pose `w` (world joints) as `measureLegs` measures it.
    fn leg_side(&self, w: &[P], side: &str) -> LegSide {
        let [h, k, a] = ["thigh", "calf", "foot"].map(|j| w[self.rig.bone(&format!("{j}_{side}"))]);
        LegSide {
            hy: h[1],
            hz: h[2],
            l1: (k[1] - h[1]).hypot(k[2] - h[2]),
            l2: (a[1] - k[1]).hypot(a[2] - k[2]),
            t0: (k[2] - h[2]).atan2(h[1] - k[1]),
            c0: (a[2] - k[2]).atan2(k[1] - a[1]),
        }
    }

    /// The seated legs' turns (`seatLegs`) for the pose `w`, the ankles' floor `floor` m up (body space), as `fk`'s additive rotations.
    fn seat_legs(&self, w: &[P], floor: f64) -> HashMap<usize, Q> {
        let mut add = HashMap::new();
        let about = |a: f64| [(a / 2.0).sin(), 0.0, 0.0, (a / 2.0).cos()];
        for side in ["l", "r"] {
            let leg = self.leg_side(w, side);
            let [y, z] = feet_down(&leg, floor, 0.0);
            let mut turn = [0.0, 0.0];
            leg_turn(&leg, y, z, &mut turn);
            add.insert(self.rig.bone(&format!("thigh_{side}")), about(turn[0]));
            // (The calf's turn is relative to the turned thigh, which turns it too.)
            add.insert(self.rig.bone(&format!("calf_{side}")), about(turn[1]));
        }
        add
    }

    /// The clips a resident of `sk`'s height plays (of the sized ones, the size `stepFit` picks; a baby only its own).
    fn clips_at(&self, sk: &Skeleton) -> Vec<&(String, Clip)> {
        let mut other: BTreeSet<&str> = BTreeSet::new();
        for (sizes, _, _) in &self.sized {
            let pick = sizes
                .iter()
                .position(|(min, _)| sk.height >= *min)
                .unwrap_or(sizes.len() - 1);
            for (i, s) in sizes.iter().enumerate() {
                if i != pick {
                    other.extend(s.1.iter().map(String::as_str));
                }
            }
        }
        self.clips
            .iter()
            .filter(|(name, _)| {
                !matches!(name.as_str(), "babyLieAsleep" | "babyLieAwake")
                    && !other.contains(name.as_str())
            })
            .collect()
    }

    fn check_skeleton(&mut self, sk: &Skeleton) {
        if sk.stage == "baby" {
            return self.check_baby(sk);
        }
        let rest = self.rest();
        let rest_ankle = self.fk(&rest, 0, sk, None)[self.rig.bone("foot_l")][1];
        let dt = 1.0 / self.rig.fps;
        let sway = gait_sway(&sk.body).unwrap_or(0.0);
        let mut fails: Vec<(String, &'static str, String, String)> = vec![];
        let names: Vec<(String, Clip)> = self.clips_at(sk).into_iter().cloned().collect();
        for (name, c) in &names {
            if c.speed > 0.0 {
                // Locomotion: the planted (lowest) foot moves back at the clip's ground speed (scaled by the legs, as
                // the runtime plays it); walking, the hips roll over the standing leg.
                let speed = c.speed * sk.pelvis_scale;
                for side in ["l", "r"] {
                    let (mut ys, mut zs) = (vec![], vec![]);
                    for f in 0..c.frames {
                        let roll = if name == "walk" {
                            (f as f64 / c.frames as f64 * std::f64::consts::PI * 2.0).sin() * sway
                        } else {
                            0.0
                        };
                        // (The pelvis rolled, the thighs turned back by it: the legs stay as the clip has them.)
                        let back = [0.0, 0.0, (-roll / 2.0).sin(), (-roll / 2.0).cos()];
                        let add: Option<HashMap<usize, Q>> = (roll != 0.0).then(|| {
                            HashMap::from([
                                (
                                    self.pelvis,
                                    [0.0, 0.0, (roll / 2.0).sin(), (roll / 2.0).cos()],
                                ),
                                (self.rig.bone("thigh_l"), back),
                                (self.rig.bone("thigh_r"), back),
                            ])
                        });
                        let p =
                            self.fk(c, f, sk, add.as_ref())[self.rig.bone(&format!("foot_{side}"))];
                        ys.push(p[1]);
                        zs.push(p[2]);
                    }
                    let low = ys.iter().copied().fold(f64::INFINITY, f64::min);
                    let mut slide = 0.0;
                    for f in 0..c.frames {
                        let g = (f + 1) % c.frames;
                        if ys[f] < low + 0.003 && ys[g] < low + 0.003 {
                            slide += (zs[g] - zs[f] + speed * dt).abs();
                        }
                    }
                    if slide > 0.01 {
                        fails.push((
                            name.clone(),
                            "slide",
                            format!("foot_{side}"),
                            format!(
                                "{name}: the {side} foot slides {} cm per cycle",
                                fixed(slide * 100.0, 1)
                            ),
                        ));
                    }
                }
            } else if let Some(t) = self.turns.iter().find(|t| &t.clip == name) {
                // Turning on the spot: the runtime turns the Sim by the clip's share of the turn as it plays, so a
                // planted foot, turned with it onto the floor, stays put. (A child's on children, a grown-up's on the others.)
                if t.child != (sk.stage == "child") {
                    continue;
                }
                for side in ["l", "r"] {
                    let at: Vec<P> = (0..c.frames)
                        .map(|f| {
                            turned(
                                self.fk(c, f, sk, None)[self.rig.bone(&format!("foot_{side}"))],
                                t.sgn
                                    * f64::from(t.deg)
                                    * turn_share(t.deg, f as f64 / (c.frames - 1) as f64),
                            )
                        })
                        .collect();
                    let low = at.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                    let mut slide = 0.0;
                    for f in 1..c.frames {
                        if at[f][1] < low + 0.003 && at[f - 1][1] < low + 0.003 {
                            slide += (at[f][0] - at[f - 1][0]).hypot(at[f][2] - at[f - 1][2]);
                        }
                    }
                    if slide > 0.01 {
                        fails.push((name.clone(), "slide", format!("foot_{side}"), format!("{name}: the {side} foot slides {} cm on the floor as the body turns", fixed(slide * 100.0, 1))));
                    }
                }
            } else if c.looped || self.planted.contains(name) {
                // Feet flat on the floor stay put (every other loop; the short one-shots).
                for side in ["l", "r"] {
                    let (mut slide, mut prev): (f64, Option<P>) = (0.0, None);
                    let last = if c.looped { c.frames } else { c.frames - 1 };
                    for f in 0..=last {
                        let p = self.fk(c, f % c.frames, sk, None)
                            [self.rig.bone(&format!("foot_{side}"))];
                        let down = (p[1] - rest_ankle).abs() < 0.004;
                        if let (true, Some(q)) = (down, prev) {
                            slide += (p[0] - q[0]).hypot(p[2] - q[2]);
                        }
                        prev = down.then_some(p);
                    }
                    if slide > 0.01 {
                        fails.push((
                            name.clone(),
                            "slide",
                            format!("foot_{side}"),
                            format!(
                                "{name}: the {side} foot slides {} cm on the floor",
                                fixed(slide * 100.0, 1)
                            ),
                        ));
                    }
                }
            }
        }
        for (clip, check, what, msg) in fails {
            self.fail(Some(sk), &clip, check, &what, msg);
        }
        self.check_seated_and_lying(sk, rest_ankle);
    }

    fn check_seated_and_lying(&mut self, sk: &Skeleton, rest_ankle: f64) {
        let pelvis = self.pelvis;
        let mut fails: Vec<(String, &'static str, String, String)> = vec![];
        // Seated clips share sit's pelvis (the runtime fits seats to it): within 1 cm.
        if let Some(sit) = self.clip("sit").cloned() {
            let at = |c: &Clip, f: usize| self.fk(c, f, sk, None)[pelvis];
            let ref0 = at(&sit, 0);
            let mut seated: Vec<(String, i64)> = vec![
                ("sitTalk".into(), 0),
                ("sitHands".into(), 0),
                ("scatter".into(), 0),
                ("sitTieShoes".into(), 0),
                ("sitTieShoes".into(), 60),
            ];
            seated.extend(SIT_LOW.iter().map(|s| (s.clip.clone(), 0)));
            seated.extend([("sitDown".into(), -1), ("standUp".into(), 0)]);
            for (name, f) in seated {
                let Some(c) = self.clip(&name) else { continue };
                let p = at(c, if f < 0 { c.frames - 1 } else { f as usize });
                let d = hypot3(p, ref0);
                if d > 0.01 {
                    fails.push((
                        name.clone(),
                        "seated",
                        "pelvis".into(),
                        format!(
                            "{name}: the seated pelvis is {} cm from sit's",
                            fixed(d * 100.0, 1)
                        ),
                    ));
                }
            }
            // On the seat, the legs fitted as the runtime does (`seatLegs`): the feet reach the floor (within 2 cm).
            if let Some(drop) = sk.seat_drop {
                let seat = if sk.stage == "child" {
                    0.31
                } else {
                    SEAT_HEIGHT
                };
                let w = self.fk(&sit, 0, sk, None);
                let root = seat - (w[pelvis][1] - drop);
                let fitted = self.fk(&sit, 0, sk, Some(&self.seat_legs(&w, rest_ankle - root)));
                for side in ["l", "r"] {
                    let gap = fitted[self.rig.bone(&format!("foot_{side}"))][1] + root - rest_ankle;
                    if gap.abs() > 0.02 {
                        fails.push((
                            "sit".into(),
                            "sit",
                            "feet".into(),
                            format!(
                                "sit: on a {} m seat the {side} foot is {} cm off the floor",
                                num(seat),
                                fixed(gap * 100.0, 0)
                            ),
                        ));
                    }
                }
                // On a deep seat, the hips moved forward (`perch`): the knee joints clear its front.
                let size = seat_size(sk.height);
                for (id, h, front, fwd) in &self.deep {
                    let r = h - (w[pelvis][1] - drop);
                    let legs = self.fk(&sit, 0, sk, Some(&self.seat_legs(&w, rest_ankle - r)));
                    let p = perch(&self.leg_side(&w, "l"), w[pelvis][2], front - fwd, size);
                    for side in ["l", "r"] {
                        let knee = fwd + p + legs[self.rig.bone(&format!("calf_{side}"))][2]
                            - w[pelvis][2];
                        let short = front + SEAT_FIT.clear * size - 0.01 - knee;
                        if short > 0.0 {
                            fails.push(("sit".into(), "deep", id.clone(), format!("sit: on {id} the {side} knee is {} cm short of clearing its front (the shin in the cushion)", fixed(short * 100.0, 0))));
                        }
                    }
                }
            }
        }
        // On the floor (a floor cushion, the ground): the knees and ankles over the floor, the ankles on it; sitting
        // down there and getting up end and start there.
        for fs in FLOOR_SITS.iter() {
            let name = fs.name;
            let Some(floor) = self.clip(&format!("sit{name}")).cloned() else {
                continue;
            };
            let Some(drop) = sk.seat_drop else { continue };
            let w = self.fk(&floor, 0, sk, None);
            let root = fs.seat - (w[pelvis][1] - drop);
            for side in ["l", "r"] {
                for (j, what) in [("calf", "knee"), ("foot", "ankle")] {
                    let y = w[self.rig.bone(&format!("{j}_{side}"))][1] + root;
                    if y < 0.02 {
                        fails.push((
                            format!("sit{name}"),
                            "floor",
                            format!("{j}_{side}"),
                            format!(
                                "sit{name}: the {side} {what} is {} cm into the floor",
                                fixed((0.02 - y) * 100.0, 0)
                            ),
                        ));
                    }
                    if j == "foot" && y > 0.15 {
                        fails.push((format!("sit{name}"), "floor", format!("{j}_{side}"), format!("sit{name}: the {side} ankle is {} cm up, on neither the floor nor the other foot", fixed(y * 100.0, 0))));
                    }
                }
            }
            for (c, f) in [
                (format!("sitDown{name}"), -1i64),
                (format!("standUp{name}"), 0),
            ] {
                let Some(clip) = self.clip(&c) else { continue };
                let p = self.fk(
                    clip,
                    if f < 0 { clip.frames - 1 } else { f as usize },
                    sk,
                    None,
                )[pelvis];
                let d = hypot3(p, w[pelvis]);
                if d > 0.01 {
                    fails.push((
                        c.clone(),
                        "seated",
                        "pelvis".into(),
                        format!(
                            "{c}: the seated pelvis is {} cm from sit{name}'s",
                            fixed(d * 100.0, 1)
                        ),
                    ));
                }
            }
        }
        // Lying: legs nearly straight, hands in front of the body (the lengths on the reference skeleton, scaled to the stage's height).
        if let Some(lie) = self.clip("lie") {
            let w = self.fk(lie, 0, sk, None);
            let cm5 = 0.05 * (sk.height / self.ref_height);
            for side in ["l", "r"] {
                let [a, k, f] =
                    ["thigh", "calf", "foot"].map(|j| w[self.rig.bone(&format!("{j}_{side}"))]);
                let bend = self.knee_bend(&w, side);
                if bend > 20.0 {
                    fails.push((
                        "lie".into(),
                        "lie-knee",
                        format!("calf_{side}"),
                        format!("lie: the {side} knee is bent {} deg", fixed(bend, 0)),
                    ));
                }
                if w[self.rig.bone(&format!("hand_{side}"))][2] < w[pelvis][2] + cm5 {
                    fails.push((
                        "lie".into(),
                        "lie-hand",
                        format!("hand_{side}"),
                        format!("lie: the {side} hand is not in front of the body"),
                    ));
                }
                // Down on the mattress (z is up once lying): the knees can't rise above the hips and the ankles must be well below the pelvis.
                if k[2] > a[2] {
                    fails.push((
                        "lie".into(),
                        "lie-knee-up",
                        format!("calf_{side}"),
                        format!(
                            "lie: the {side} knee is {} cm above the hip (the legs float)",
                            fixed((k[2] - a[2]) * 100.0, 1)
                        ),
                    ));
                }
                if f[2] > w[pelvis][2] - cm5 {
                    fails.push(("lie".into(), "lie-heel", format!("foot_{side}"), format!("lie: the {side} ankle is {} cm from the pelvis, not under it (the heels float)", fixed((f[2] - w[pelvis][2]) * 100.0, 1))));
                }
            }
        }
        for (clip, check, what, msg) in fails {
            self.fail(Some(sk), &clip, check, &what, msg);
        }
    }

    fn check_baby(&mut self, sk: &Skeleton) {
        // The baby lying in the crib: on its back on the mattress (nothing behind the back of the pelvis and the
        // chest), within reach of the middle (not through the bars), the knees bent (drawn up).
        let k = sk.height / self.ref_height;
        let (pelvis, spine) = (self.pelvis, self.rig.bone("spine_03"));
        let mut fails: Vec<(String, &'static str, String)> = vec![];
        for name in ["babyLieAsleep", "babyLieAwake"] {
            let Some(c) = self.clip(name) else { continue };
            let (mut behind, mut wide, mut straight) = (0f64, 0f64, 180f64);
            for f in 0..c.frames {
                let w = self.fk(c, f, sk, None);
                let back = w[pelvis][2].min(w[spine][2]);
                for b in 1..self.rig.clip_bones {
                    behind = behind.max(back - w[b][2]);
                    wide = wide.max((w[b][0] - w[pelvis][0]).abs());
                }
                for side in ["l", "r"] {
                    straight = straight.min(self.knee_bend(&w, side));
                }
            }
            if std::env::var("VERBOSE").is_ok() {
                println!(
                    "{}/{} {name}: behind {} cm, out {} cm, knees bent at least {} deg",
                    sk.body,
                    sk.stage,
                    fixed(behind * 100.0, 1),
                    fixed(wide * 100.0, 1),
                    fixed(straight, 0)
                );
            }
            if behind > 0.03 * k {
                fails.push((
                    name.into(),
                    "baby-behind",
                    format!(
                        "{name}: a joint is {} cm behind the back (under the mattress)",
                        fixed(behind * 100.0, 1)
                    ),
                ));
            }
            if wide > BABY_REACH * k {
                fails.push((
                    name.into(),
                    "baby-wide",
                    format!(
                        "{name}: a joint reaches {} cm out to the side (through the crib's bars)",
                        fixed(wide * 100.0, 0)
                    ),
                ));
            }
            if straight < 25.0 {
                fails.push((
                    name.into(),
                    "baby-knee",
                    format!("{name}: a knee straightens to {} deg", fixed(straight, 0)),
                ));
            }
        }
        for (clip, check, msg) in fails {
            self.fail(Some(sk), &clip, check, "", msg);
        }
    }
}

/// A number as JavaScript writes it.
fn num(v: f64) -> String {
    client_base::js::number_to_string(v)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The shipped character set, baked on the built rig (`rig.json` and the meshes next to it).
pub fn load_set(rig_path: &Path) -> Result<(CharacterSet, String), String> {
    let text =
        std::fs::read_to_string(rig_path).map_err(|e| format!("{}: {e}", rig_path.display()))?;
    let (meshes, _) = CharacterSet::files(&text).map_err(|e| format!("{e:?}"))?;
    let dir = rig_path.parent().unwrap_or(Path::new("."));
    let bufs: Vec<Vec<u8>> = meshes
        .iter()
        .map(|m| std::fs::read(dir.join(m)).map_err(|e| format!("{m}: {e}")))
        .collect::<Result<_, _>>()?;
    let set = CharacterSet::parse(
        "http://localhost/assets/characters/rig.json",
        &text,
        &bufs,
        None,
    )
    .map_err(|e| format!("{e:?}"))?;
    Ok((set, text))
}

pub fn main_with(args: &[String]) -> i32 {
    match run(args.to_vec()) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("check_clips: {why}\n{USAGE}");
            2
        }
    }
}

fn run(args: Vec<String>) -> Result<i32, String> {
    let mut rig_path = root().join("web/public/assets/characters/rig.json");
    let (mut body_arg, mut stage_arg) = ("male".to_string(), "youngAdult,baby".to_string());
    let (mut update_baseline, mut list_reach) = (false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--body" => body_arg = it.next().ok_or("--body wants a body")?.clone(),
            "--stage" => stage_arg = it.next().ok_or("--stage wants a stage")?.clone(),
            "--update-baseline" => update_baseline = true,
            "--reach" => list_reach = true,
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            p => rig_path = PathBuf::from(p),
        }
    }
    let (set, rig_text) = load_set(&rig_path)?;
    let json: Value = serde_json::from_str(&rig_text).map_err(|e| e.to_string())?;
    let all_bodies: Vec<String> = json["bodies"]
        .as_object()
        .map_or(vec![], |o| o.keys().cloned().collect());
    let mut body_names: Vec<String> = if body_arg == "all" {
        all_bodies.clone()
    } else {
        body_arg.split(',').map(String::from).collect()
    };
    // (The bodies in the file's order, as the TS's `Object.keys`.)
    if body_arg == "all" {
        let order: Node = serde_json::from_str(&rig_text).map_err(|e| e.to_string())?;
        if let Some(Node::Object(b)) = order.get("bodies") {
            body_names = b.iter().map(|(k, _)| k.clone()).collect();
        }
    }
    for b in &body_names {
        if json["bodies"][b].is_null() {
            return Err(format!("no body {b} ({})", all_bodies.join(", ")));
        }
    }
    let stage_names: Vec<String> = if stage_arg == "all" {
        STAGES.iter().map(|s| s.to_string()).collect()
    } else {
        stage_arg.split(',').map(String::from).collect()
    };
    for s in &stage_names {
        if !STAGES.contains(&s.as_str()) {
            return Err(format!("no stage {s} ({})", STAGES.join(", ")));
        }
    }
    if body_names.is_empty() || stage_names.is_empty() {
        return Err("no body or stage".into());
    }
    let rig = Rig {
        bones: json["bones"].as_array().map_or(vec![], |a| {
            a.iter()
                .filter_map(|b| b.as_str().map(String::from))
                .collect()
        }),
        parents: json["parents"]
            .as_array()
            .map_or(vec![], |a| a.iter().filter_map(Value::as_i64).collect()),
        clip_bones: json["clipBones"].as_u64().unwrap_or(0) as usize,
        fps: json["fps"].as_f64().unwrap_or(30.0),
        source_pelvis: [0, 1, 2].map(|k| json["sourcePelvis"][k].as_f64().unwrap_or(0.0)),
        json,
    };

    let turns = turns();
    let mut defs: Vec<ClipDef> = clip_defs();
    defs.extend(turns.iter().map(|t| turn_def(t.deg, t.sgn > 0.0, t.child)));
    let (baked, reaches) = bake_with_report(&defs, &set);
    let sized = sized();
    let ref_body = rig.json["reference"]["body"]
        .as_str()
        .unwrap_or("male")
        .to_string();
    let ref_height = rig.json["bodies"][&ref_body]["height"]
        .as_f64()
        .unwrap_or(1.77);

    // `--reach`: every limb whose target was out of its reach or inside its fold, the worst first.
    if list_reach {
        // (`far` and `near` per clip and limb.)
        let mut far_near: Ordered<(f64, f64, f64)> = Ordered::default();
        for r in &reaches {
            let key = format!("{} {}", r.clip, r.limb);
            let e = far_near
                .get(&key)
                .copied()
                .unwrap_or((0.0, f64::INFINITY, r.fold));
            far_near.set(key, (e.0.max(r.reach), e.1.min(r.reach), e.2));
        }
        let mut rows: Vec<(&String, &(f64, f64, f64))> = far_near
            .0
            .iter()
            .map(|(k, v)| (k, v))
            .filter(|(_, v)| v.0 > 0.9995 || v.1 < v.2)
            .collect();
        rows.sort_by(|a, b| {
            (b.1.0 - 1.0)
                .max(b.1.2 - b.1.1)
                .total_cmp(&(a.1.0 - 1.0).max(a.1.2 - a.1.1))
        });
        for (k, v) in &rows {
            let (clip, limb) = k.split_once(' ').unwrap_or((k, ""));
            println!(
                "{:<28} {limb}  far {}  near {} (fold {})",
                clip,
                fixed(v.0, 3),
                fixed(v.1, 3),
                fixed(v.2, 3)
            );
        }
        println!(
            "{} of {} limbs out of reach or inside their fold",
            rows.len(),
            far_near.0.len()
        );
    }

    let furniture: Node = serde_json::from_str(
        &std::fs::read_to_string(root().join("crates/client/scene/src/characters/furniture.json"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let deep: Vec<(String, f64, f64, f64)> = match furniture.get("seats") {
        Some(Node::Object(o)) => o
            .iter()
            .filter_map(|(id, s)| {
                Some((
                    id.clone(),
                    s.get("h")?.number()?,
                    s.get("front")?.number()?,
                    s.get("fwd")?.number().unwrap_or(0.0),
                ))
            })
            .collect(),
        _ => vec![],
    };
    let mut planted: BTreeSet<String> = [
        "interact",
        "pickUp",
        "eat",
        "eatFork",
        "yes",
        "punchJab",
        "punchCross",
        "hit",
        "plant",
        "drink",
        "wave",
        "toss",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    planted.extend(
        PICK_APPLE
            .iter()
            .chain(PICK_LEMON.iter())
            .map(|s| s.clip.clone()),
    );
    let pelvis = rig.bone("pelvis");
    let mut ck = Check {
        rig,
        clips: baked.0.clone(),
        failures: vec![],
        pelvis,
        ref_height,
        sized,
        turns,
        planted,
        deep,
    };

    // The clips the runtime plays and whether they loop.
    let mut runtime: Ordered<bool> = Ordered::default();
    for (n, l) in [
        ("idle", true),
        ("talk", true),
        ("walk", true),
        ("jog", true),
        ("jogAlong", true),
        ("runAlong", true),
        ("sit", true),
        ("sitTalk", true),
        ("sitDown", false),
        ("standUp", false),
        ("sitHands", true),
        ("sitHandsNear", true),
        ("sitHandsFar", true),
        ("sitTieShoes", true),
    ] {
        runtime.set(n, l);
    }
    for fs in FLOOR_SITS.iter() {
        runtime.set(format!("sit{}", fs.name), true);
        runtime.set(format!("sitDown{}", fs.name), false);
        runtime.set(format!("standUp{}", fs.name), false);
    }
    for (n, l) in [
        ("interact", false),
        ("pickUp", false),
        ("dance", true),
        ("punchJab", false),
        ("punchCross", false),
        ("hit", false),
        ("kneel", true),
        ("crouch", true),
        ("eat", false),
        ("eatFork", false),
        ("water", true),
        ("harvest", true),
        ("pick", true),
        ("foldArms", true),
        ("no", true),
        ("yes", false),
        ("phone", true),
        ("rail", true),
        ("spell", true),
        ("push", true),
        ("plant", false),
        ("lantern", true),
        ("babyLieAsleep", true),
        ("babyLieAwake", true),
        ("dartThrow", true),
        ("pingPong", true),
        ("yoga", true),
    ] {
        runtime.set(n, l);
    }
    for (n, _) in SOCIAL {
        runtime.set(n, true);
    }
    for (sizes, l, _) in &ck.sized {
        for (_, clips) in sizes {
            for c in clips {
                runtime.set(c.clone(), *l);
            }
        }
    }
    runtime.set("brushHair", true);
    runtime.set("lieCurl", true);
    for t in &ck.turns {
        runtime.set(t.clip.clone(), false);
    }
    for (n, l) in [
        ("holdCup", true),
        ("toss", false),
        ("scatter", true),
        ("shake", true),
    ] {
        runtime.set(n, l);
    }
    // Phase-2 clips (the runtime picks them up later) and whether they loop.
    let phase2 = [
        ("lie", true),
        ("chop", true),
        ("stir", true),
        ("flip", true),
        ("drink", false),
        ("carry", true),
        ("carryOne", true),
        ("wave", false),
    ];
    // Lengths (s) from the plan's clip table; within 15 %.
    let mut length: Ordered<f64> = Ordered::default();
    for (n, s) in [
        ("idle", 2.5),
        ("talk", 2.9),
        ("walk", 1.1),
        ("jog", 0.7),
        ("jogAlong", 0.7),
        ("runAlong", 0.6),
        ("sit", 1.7),
        ("sitTalk", 2.9),
        ("sitDown", 1.33),
        ("standUp", 1.07),
        ("sitHands", 1.7),
        ("sitHandsNear", 1.7),
        ("sitHandsFar", 1.7),
        ("sitTieShoes", 8.0),
        ("interact", 2.0),
        ("pickUp", 0.87),
    ] {
        length.set(n, s);
    }
    for fs in FLOOR_SITS.iter() {
        length.set(format!("sit{}", fs.name), 1.7);
        length.set(format!("sitDown{}", fs.name), 1.6);
        length.set(format!("standUp{}", fs.name), 1.47);
    }
    for (n, s) in [
        ("dance", 1.0),
        ("punchJab", 0.87),
        ("punchCross", 1.0),
        ("hit", 0.33),
        ("kneel", 5.2),
        ("crouch", 2.9),
        ("eat", 1.33),
        ("eatFork", 1.33),
        ("water", 3.8),
        ("harvest", 2.5),
        ("pick", 3.0),
        ("plant", 2.8),
        ("foldArms", 2.5),
        ("yes", 2.5),
        ("no", 2.5),
        ("phone", 2.9),
        ("lantern", 2.5),
        ("rail", 2.5),
        ("spell", 2.1),
        ("push", 2.7),
        ("babyLieAsleep", 9.0),
        ("babyLieAwake", 6.0),
        ("dartThrow", 7.2),
        ("pingPong", 1.8),
        ("yoga", 48.0),
    ] {
        length.set(n, s);
    }
    for (n, s) in SOCIAL {
        length.set(n, s);
    }
    for (sizes, _, s) in &ck.sized {
        for (_, clips) in sizes {
            for c in clips {
                length.set(c.clone(), *s);
            }
        }
    }
    length.set("brushHair", 5.0);
    length.set("lieCurl", 2.4);
    for t in &ck.turns {
        length.set(t.clip.clone(), turn_seconds(t.deg));
    }
    for (n, s) in [
        ("holdCup", 2.5),
        ("toss", 3.2),
        ("scatter", 3.0),
        ("shake", 2.0),
    ] {
        length.set(n, s);
    }

    // --- the same on every skeleton ---
    for (name, looped) in runtime
        .0
        .iter()
        .map(|(n, l)| (n.as_str(), *l))
        .chain(phase2)
    {
        match ck.clip(name) {
            None => ck.fail(None, name, "missing", "", format!("missing clip {name}")),
            Some(c) if c.looped != looped => {
                let msg = format!("{name}: loop is {}, the runtime expects {looped}", c.looped);
                ck.fail(None, name, "loop", "", msg);
            }
            _ => {}
        }
    }
    let cb = ck.rig.clip_bones;
    let mut seams: Vec<(String, String, String)> = vec![];
    let mut nans: Vec<String> = vec![];
    for (name, c) in &ck.clips {
        if c.q.is_empty() || c.pelvis.iter().any(|v| !v.is_finite()) {
            nans.push(name.clone());
        }
        if c.looped && c.frames > 2 {
            // The step from the last frame to the first is in line with the steps either side of it.
            let n = c.frames;
            #[allow(clippy::needless_range_loop)]
            for b in 0..cb {
                let near = angle(quat(c, cb, n - 2, b), quat(c, cb, n - 1, b))
                    .max(angle(quat(c, cb, 0, b), quat(c, cb, 1, b)));
                let wrap = angle(quat(c, cb, n - 1, b), quat(c, cb, 0, b));
                if wrap > near + 2.0 {
                    seams.push((
                        name.clone(),
                        ck.rig.bones[b].clone(),
                        format!(
                            "{name}: {} jumps {} deg where the loop wraps",
                            ck.rig.bones[b],
                            fixed(wrap, 1)
                        ),
                    ));
                }
            }
        }
    }
    for n in nans {
        ck.fail(None, &n, "nan", "", format!("{n}: NaN"));
    }
    for (name, bone, msg) in seams {
        ck.fail(None, &name, "seam", &bone, msg);
    }
    let lens: Vec<(String, f64, f64)> = length
        .0
        .iter()
        .filter_map(|(n, t)| ck.clip(n).map(|c| (n.clone(), c.duration, *t)))
        .collect();
    for (name, dur, target) in lens {
        if (dur / target - 1.0).abs() > 0.15 {
            ck.fail(
                None,
                &name,
                "length",
                "",
                format!(
                    "{name}: {} s, the runtime expects ~{} s",
                    fixed(dur, 2),
                    num(target)
                ),
            );
        }
    }

    // --- per body and stage ---
    for b in &body_names {
        for s in &stage_names {
            let sk = ck.rig.skeleton(b, s)?;
            ck.check_skeleton(&sk);
        }
    }

    // --- starting and stopping a walk (the runtime itself) ---
    let walkers: Vec<String> = stage_names
        .iter()
        .filter(|s| *s != "baby")
        .cloned()
        .collect();
    if !walkers.is_empty() {
        for t in crate::transitions::summarise(&crate::transitions::measure(&body_names, &walkers)?)
        {
            for (kind, got, limit) in [
                ("start", &t.start, crate::transitions::TRAVEL_LIMIT.0),
                ("stop", &t.stop, crate::transitions::TRAVEL_LIMIT.1),
            ] {
                if got.1 > limit {
                    let sk = ck.rig.skeleton(&t.body, &t.stage)?;
                    ck.fail(Some(&sk), "walk", "travel", kind, format!("walk: a foot on the floor travels {} mm over a {kind} ({} mm at most; {} mm on average over the stride)", fixed(got.1 * 1000.0, 0), fixed(limit * 1000.0, 0), fixed(got.0 * 1000.0, 0)));
                }
            }
        }
    }

    // --- report ---
    let baseline = root().join("tools/characters/clip-baseline.json");
    let in_run = |f: &Failure| {
        (f.body == "*" || body_names.contains(&f.body))
            && (f.stage == "*" || stage_names.contains(&f.stage))
    };
    let known: Vec<Failure> = match std::fs::read_to_string(&baseline) {
        Ok(t) => serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())?["known"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|k| Failure {
                        clip: k["clip"].as_str().unwrap_or("").into(),
                        check: k["check"].as_str().unwrap_or("").into(),
                        what: k["what"].as_str().unwrap_or("").into(),
                        body: k["body"].as_str().unwrap_or("").into(),
                        stage: k["stage"].as_str().unwrap_or("").into(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.to_string()),
    };
    let known_keys: BTreeSet<String> = known.iter().map(Failure::key).collect();
    let failing: BTreeSet<String> = ck.failures.iter().map(|f| f.0.key()).collect();
    let place = |f: &Failure| {
        if f.body == "*" {
            String::new()
        } else {
            format!("{}/{} ", f.body, f.stage)
        }
    };
    let mut fresh = 0;
    for (f, msg) in &ck.failures {
        let old = known_keys.contains(&f.key());
        if !old {
            fresh += 1;
        }
        println!("{} {}{msg}", if old { "known" } else { "FAIL " }, place(f));
    }
    let fixed_now: Vec<&Failure> = known
        .iter()
        .filter(|f| in_run(f) && !failing.contains(&f.key()))
        .collect();
    for f in &fixed_now {
        println!(
            "{}",
            format!(
                "fixed — remove from the baseline: {}{} {} {}",
                place(f),
                f.clip,
                f.check,
                f.what
            )
            .trim_end()
        );
    }
    println!(
        "check_clips: {} clips on {} at {}: {fresh} new, {} known, {} fixed",
        ck.clips.len(),
        body_names.join(", "),
        stage_names.join(", "),
        ck.failures.len() - fresh,
        fixed_now.len()
    );

    if update_baseline {
        let mut seen = BTreeSet::new();
        let mut entries: Vec<Failure> = known
            .iter()
            .filter(|f| !in_run(f))
            .cloned()
            .chain(ck.failures.iter().map(|f| f.0.clone()))
            .filter(|f| seen.insert(f.key()))
            .collect();
        entries.sort_by_key(Failure::key);
        let about = "Known failures of `cargo check-clips`: printed as known, not failing. Body and stage \"*\": the same on every skeleton. Rewrite with --update-baseline.";
        let lines: Vec<String> = entries.iter().map(|e| format!("    {}", json!({"clip": e.clip, "check": e.check, "what": e.what, "body": e.body, "stage": e.stage}))).collect();
        std::fs::write(
            &baseline,
            format!(
                "{{\n  \"about\": {},\n  \"known\": [\n{}\n  ]\n}}\n",
                Value::from(about),
                lines.join(",\n")
            ),
        )
        .map_err(|e| e.to_string())?;
        println!(
            "check_clips: wrote {} known failures to {}",
            entries.len(),
            baseline.display()
        );
        return Ok(0);
    }
    Ok(i32::from(fresh > 0))
}
