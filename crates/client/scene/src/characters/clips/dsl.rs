//! A small language for the residents' animation clips, baked at load into the runtime's `Clip`s (30 fps
//! quaternions per clip bone, plus the pelvis position): a port of characters/clips/dsl.ts (S-03).
//!
//! Conventions: a pose gives bones local rotations as Euler angles in degrees, `[x, y, z]`, applied about x, then
//! y, then z of the parent's frame. A side-less key (`thigh`) sets the left bone and the mirrored right one
//! (x, -y, -z); a sided key (`thigh_r`) sets one side and wins over the side-less one. `move` is the pelvis'
//! offset from its rest position (m, on the reference skeleton). Every clip holds the hands in a fist (`GRIP`)
//! unless it sets the finger bones itself (or `hands: open`). Keys are at phase t in 0..1 of the clip.

use crate::characters::data::{CharacterSet, Clip, OrdMap};
use client_base::noise::clamp;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub type Vec3 = [f64; 3];
pub type Rot = [f64; 3];

const SIDED: [&str; 12] = [
    "clavicle",
    "upperarm",
    "lowerarm",
    "hand",
    "thumb_01",
    "thumb_02",
    "fingers_01",
    "fingers_02",
    "thigh",
    "calf",
    "foot",
    "ball",
];

/// A pose: Euler angles (degrees) by bone key, and the pelvis' `move`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoseSpec {
    pub bones: BTreeMap<String, Rot>,
    pub mv: Option<Vec3>,
}

impl PoseSpec {
    pub fn new() -> PoseSpec {
        PoseSpec::default()
    }
    /// `{ ...self, key: v }`.
    pub fn with(mut self, key: impl Into<String>, v: Rot) -> PoseSpec {
        self.bones.insert(key.into(), v);
        self
    }
    /// `{ ...self, key: v }` when `v` is given (an undefined value in the TS).
    pub fn with_opt(self, key: impl Into<String>, v: Option<Rot>) -> PoseSpec {
        match v {
            Some(v) => self.with(key, v),
            None => self,
        }
    }
    pub fn with_move(mut self, v: Vec3) -> PoseSpec {
        self.mv = Some(v);
        self
    }
    /// `{ ...self, ...other }`.
    pub fn merge(mut self, other: PoseSpec) -> PoseSpec {
        self.bones.extend(other.bones);
        if other.mv.is_some() {
            self.mv = other.mv;
        }
        self
    }
    /// `Object.assign(self, other)`.
    pub fn assign(&mut self, other: PoseSpec) {
        self.bones.extend(other.bones);
        if other.mv.is_some() {
            self.mv = other.mv;
        }
    }
    pub fn get(&self, key: &str) -> Option<Rot> {
        self.bones.get(key).copied()
    }
    pub fn has(&self, key: &str) -> bool {
        self.bones.contains_key(key)
    }
}

/// `{ ...a, ...b, ... }`.
#[macro_export]
macro_rules! spread {
    ($first:expr $(, $rest:expr)* $(,)?) => {{
        let out: $crate::characters::clips::dsl::PoseSpec = $first;
        $( let out = out.merge($rest); )*
        out
    }};
}

#[derive(Clone)]
pub enum Ease {
    Linear,
    Smooth,
    In,
    Out,
    Custom(Rc<dyn Fn(f64) -> f64>),
}

impl Ease {
    fn apply(&self, t: f64) -> f64 {
        match self {
            Ease::Linear => t,
            Ease::In => t * t,
            Ease::Out => 1.0 - (1.0 - t) * (1.0 - t),
            Ease::Smooth => t * t * (3.0 - 2.0 * t),
            Ease::Custom(f) => f(t),
        }
    }
}

/// A key: phase (0..1), the pose (made at bake time), the easing into it.
#[derive(Clone)]
pub struct Key {
    pub t: f64,
    pub pose: Rc<dyn Fn() -> PoseSpec>,
    pub ease: Ease,
}

/// A key made by a function of the pose, eased `smooth`.
pub fn key(t: f64, pose: impl Fn() -> PoseSpec + 'static) -> Key {
    Key {
        t,
        pose: Rc::new(pose),
        ease: Ease::Smooth,
    }
}
/// A key holding a fixed pose.
pub fn key_pose(t: f64, pose: PoseSpec) -> Key {
    Key {
        t,
        pose: Rc::new(move || pose.clone()),
        ease: Ease::Smooth,
    }
}
impl Key {
    pub fn ease(mut self, e: Ease) -> Key {
        self.ease = e;
        self
    }
    pub fn out(self) -> Key {
        self.ease(Ease::Out)
    }
    pub fn ease_in(self) -> Key {
        self.ease(Ease::In)
    }
    pub fn linear(self) -> Key {
        self.ease(Ease::Linear)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mask {
    Upper,
    Legs,
    Hands,
}

#[derive(Clone, Debug)]
pub struct ClipOptions {
    pub seconds: f64,
    pub looped: bool,
    /// Locomotion: ground speed of the planted foot (m/s, reference skeleton).
    pub speed: Option<f64>,
    /// 'open': keep the rest (open) hand instead of the fist.
    pub open_hands: bool,
}

impl ClipOptions {
    pub fn new(seconds: f64, looped: bool) -> ClipOptions {
        ClipOptions {
            seconds,
            looped,
            speed: None,
            open_hands: false,
        }
    }
    pub fn speed(mut self, s: f64) -> ClipOptions {
        self.speed = Some(s);
        self
    }
    pub fn open(mut self) -> ClipOptions {
        self.open_hands = true;
        self
    }
}

pub type PoseFn = Rc<dyn Fn(f64) -> PoseSpec>;

#[derive(Clone)]
struct Layer {
    pose: PoseFn,
    mask: Option<Mask>,
    additive: bool,
}

/// The fist every clip holds: fingers curl past a right angle at the knuckles and more at the middle joints; the
/// thumb turns in front of them and lies across.
pub fn grip() -> PoseSpec {
    PoseSpec::new()
        .with("fingers_01", [0.0, 0.0, 100.0])
        .with("fingers_02", [0.0, 0.0, 110.0])
        .with("thumb_01", [11.0, -3.0, 12.0])
        .with("thumb_02", [48.0, -16.0, -23.0])
}

/// A clip: made by `clip` (keys) or `cycle` (a function of the phase); `layer` adds on top.
#[derive(Clone)]
pub struct ClipDef {
    layers: Vec<Layer>,
    pub name: String,
    pub options: ClipOptions,
    pub sample: PoseFn,
}

impl ClipDef {
    /// A layer over the clip: replaces the bones it names (within `mask`), or adds its angles (`additive`).
    pub fn layer(
        mut self,
        pose: impl Fn(f64) -> PoseSpec + 'static,
        mask: Option<Mask>,
        additive: bool,
    ) -> ClipDef {
        self.layers.push(Layer {
            pose: Rc::new(pose),
            mask,
            additive,
        });
        self
    }
}

/// A clip from key poses (phase 0..1).
pub fn clip(name: &str, options: ClipOptions, keys: Vec<Key>) -> ClipDef {
    assert!(!keys.is_empty(), "clip {name}: no keys");
    let mut sorted = keys;
    sorted.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    let looped = options.looped;
    let sample = move |phase: f64| -> PoseSpec {
        if sorted.len() == 1 {
            return (sorted[0].pose)();
        }
        let i = sorted
            .iter()
            .position(|k| k.t > phase)
            .map_or(-1i64, |p| p as i64)
            - 1;
        let (a, b, t0, t1);
        if i == -2 {
            // Past the last key: hold it, or (loops) blend towards the first.
            a = &sorted[sorted.len() - 1];
            b = if looped { &sorted[0] } else { a };
            t0 = a.t;
            t1 = if looped { b.t + 1.0 } else { a.t + 1.0 };
        } else if i == -1 {
            // Before the first key: (loops) from the last one, else hold the first.
            b = &sorted[0];
            a = if looped { &sorted[sorted.len() - 1] } else { b };
            t0 = if looped { a.t - 1.0 } else { -1.0 };
            t1 = b.t;
        } else {
            a = &sorted[i as usize];
            b = &sorted[i as usize + 1];
            t0 = a.t;
            t1 = b.t;
        }
        let u = if t1 > t0 {
            (phase - t0) / (t1 - t0)
        } else {
            0.0
        };
        mix(&(a.pose)(), &(b.pose)(), b.ease.apply(u.max(0.0).min(1.0)))
    };
    ClipDef {
        layers: Vec::new(),
        name: name.to_string(),
        options,
        sample: Rc::new(sample),
    }
}

/// A clip sampled from a function of the phase every frame (walk cycles, breathing).
pub fn cycle(name: &str, options: ClipOptions, f: impl Fn(f64) -> PoseSpec + 'static) -> ClipDef {
    ClipDef {
        layers: Vec::new(),
        name: name.to_string(),
        options,
        sample: Rc::new(f),
    }
}

/// Euler angles per bone name (both sides expanded; side-less keys mirrored onto the right).
type Expanded = BTreeMap<String, Rot>;

fn expand(spec: &PoseSpec) -> Expanded {
    let mut out = Expanded::new();
    for (k, v) in &spec.bones {
        if SIDED.contains(&k.as_str()) {
            if !spec.bones.contains_key(&format!("{k}_l")) {
                out.insert(format!("{k}_l"), [v[0], v[1], v[2]]);
            }
            if !spec.bones.contains_key(&format!("{k}_r")) {
                out.insert(format!("{k}_r"), [v[0], -v[1], -v[2]]);
            }
        } else {
            out.insert(k.clone(), [v[0], v[1], v[2]]);
        }
    }
    out
}

/// Linear blend of two poses (angles and `move`); bones missing on one side blend from rest.
pub fn mix(a: &PoseSpec, b: &PoseSpec, t: f64) -> PoseSpec {
    let ea = expand(a);
    let eb = expand(b);
    let mut out = PoseSpec::new();
    let zero = [0.0, 0.0, 0.0];
    for k in ea.keys().chain(eb.keys()) {
        let x = ea.get(k).unwrap_or(&zero);
        let y = eb.get(k).unwrap_or(&zero);
        out.bones.insert(
            k.clone(),
            [
                x[0] + (y[0] - x[0]) * t,
                x[1] + (y[1] - x[1]) * t,
                x[2] + (y[2] - x[2]) * t,
            ],
        );
    }
    if a.mv.is_some() || b.mv.is_some() {
        let ma = a.mv.unwrap_or(zero);
        let mb = b.mv.unwrap_or(zero);
        out.mv = Some([
            ma[0] + (mb[0] - ma[0]) * t,
            ma[1] + (mb[1] - ma[1]) * t,
            ma[2] + (mb[2] - ma[2]) * t,
        ]);
    }
    out
}

/// Poses added together (angles and moves summed per bone; sided keys stay sided).
pub fn add(specs: &[PoseSpec]) -> PoseSpec {
    let mut out = PoseSpec::new();
    let mut mv: Option<Vec3> = None;
    for s in specs {
        for (k, v) in expand(s) {
            let o = out.bones.get(&k).copied().unwrap_or([0.0, 0.0, 0.0]);
            out.bones.insert(k, [o[0] + v[0], o[1] + v[1], o[2] + v[2]]);
        }
        if let Some(m) = s.mv {
            let o = mv.unwrap_or([0.0, 0.0, 0.0]);
            mv = Some([o[0] + m[0], o[1] + m[1], o[2] + m[2]]);
        }
    }
    out.mv = mv;
    out
}

fn mask_has(mask: Mask, bone: &str) -> bool {
    let starts = |ps: &[&str]| ps.iter().any(|p| bone.starts_with(p));
    match mask {
        Mask::Upper => starts(&[
            "spine_02", "spine_03", "neck_01", "Head", "clavicle", "upperarm", "lowerarm", "hand",
            "thumb", "fingers",
        ]),
        Mask::Legs => starts(&["thigh_", "calf_", "foot_", "ball_"]),
        Mask::Hands => starts(&["hand", "thumb", "fingers"]),
    }
}

// --- leg IK -----------------------------------------------------------------------------------

/// The reference skeleton while clips bake: rest joints (model space), parents, leg lengths, the palm centre.
pub struct Reference {
    joints: HashMap<String, Vec3>,
    parents: HashMap<String, String>,
    pub thigh: f64,
    pub shin: f64,
    /// The left palm centre from the wrist (rest frame; the right mirrors x).
    pub grip: Vec3,
    /// The reference's back's length and head's size as shares of the body the clips' numbers were written on.
    pub torso: f64,
    pub head: f64,
}

impl Reference {
    pub fn joint(&self, name: &str) -> Vec3 {
        self.joints[name]
    }
    /// The parent bone's name ('' for the root).
    pub fn parent(&self, name: &str) -> &str {
        self.parents.get(name).map_or("", String::as_str)
    }
}

/// The body the clips' numbers were written on (m): the pelvis joint, the neck joint above it, and the eyes above
/// the head joint.
pub struct Written {
    pub pelvis: f64,
    pub torso: f64,
    pub eyes: f64,
}
pub const WRITTEN: Written = Written {
    pelvis: 0.947,
    torso: 0.4772,
    eyes: 0.1035,
};

/// What `bake` tells of each limb an IK solve placed: the clip, the limb, how far its target was from the limb's
/// root as a share of the limb's length, and the fold (the two bones' difference in length, the same share).
#[derive(Clone, Debug)]
pub struct Reach {
    pub clip: String,
    pub limb: String,
    pub reach: f64,
    pub fold: f64,
}

thread_local! {
    static REF: RefCell<Option<Rc<Reference>>> = const { RefCell::new(None) };
    static REPORT: RefCell<Option<Vec<Reach>>> = const { RefCell::new(None) };
    static BAKING: RefCell<String> = const { RefCell::new(String::new()) };
}

/// An IK solve's reach (`ik::two_bone`, `leg_ik`): `want` m to the target, on bones `l1` and `l2` long.
pub fn reached(limb: &str, want: f64, l1: f64, l2: f64) {
    REPORT.with(|r| {
        if let Some(v) = r.borrow_mut().as_mut() {
            let clip = BAKING.with(|b| b.borrow().clone());
            v.push(Reach {
                clip,
                limb: limb.to_string(),
                reach: want / (l1 + l2),
                fold: (l1 - l2).abs() / (l1 + l2),
            });
        }
    });
}

/// The reference skeleton; only while clips bake (for IK helpers).
pub fn reference() -> Rc<Reference> {
    REF.with(|r| r.borrow().clone())
        .expect("reference: only while baking clips")
}

/// Thigh, calf and foot rotations that put the ankle of leg `side` at its rest position + `ankle` (m, reference
/// skeleton) while the pelvis is moved by `mv`, the knee bending forward and the sole staying level.
pub fn leg_ik(side: char, ankle: Vec3, mv: Vec3) -> PoseSpec {
    let r = reference();
    let hip = r.joint(&format!("thigh_{side}"));
    let foot = r.joint(&format!("foot_{side}"));
    let dx = foot[0] + ankle[0] - (hip[0] + mv[0]);
    let dy = foot[1] + ankle[1] - (hip[1] + mv[1]);
    let dz = foot[2] + ankle[2] - (hip[2] + mv[2]);
    let (l1, l2) = (r.thigh, r.shin);
    reached(
        &format!("leg_{side}"),
        (dx * dx + dy * dy + dz * dz).sqrt(),
        l1,
        l2,
    );
    let d = (dx * dx + dy * dy + dz * dz).sqrt().min((l1 + l2) * 0.9995);
    let knee = std::f64::consts::PI
        - clamp((l1 * l1 + l2 * l2 - d * d) / (2.0 * l1 * l2), -1.0, 1.0).acos();
    let lift = clamp((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d), -1.0, 1.0).acos();
    let pitch = dz.atan2(-dy);
    let roll = clamp(dx / d.max(1e-6), -1.0, 1.0).asin();
    let k = r.joint(&format!("calf_{side}"));
    let rest1 = (k[2] - hip[2]).atan2(hip[1] - k[1]);
    let rest2 = (foot[2] - k[2]).atan2(k[1] - foot[1]);
    let thigh = -(pitch + lift - rest1);
    let calf = rest2 - thigh - (pitch + lift - knee);
    let deg = 180.0 / std::f64::consts::PI;
    PoseSpec::new()
        .with(format!("thigh_{side}"), [thigh * deg, 0.0, roll * deg])
        .with(format!("calf_{side}"), [calf * deg, 0.0, 0.0])
        .with(
            format!("foot_{side}"),
            [-(thigh + calf) * deg, 0.0, -roll * deg],
        )
}

// --- baking -----------------------------------------------------------------------------------

fn reference_body(set: &CharacterSet) -> &crate::characters::data::BodyData {
    let name = set.reference.as_ref().map_or("male", |r| r.body.as_str());
    set.bodies
        .get(name)
        .or_else(|| set.bodies.values().next())
        .expect("a body")
}

/// The reference skeleton's rest joint positions (model space) from its body's local translations.
fn reference_joints(set: &CharacterSet) -> Vec<Vec3> {
    let body = reference_body(set);
    let n = set.bones.len();
    let mut world = vec![0f32; n * 3];
    for b in 0..n {
        let p = set.parents[b];
        for k in 0..3 {
            world[b * 3 + k] = body.rest_t[b * 3 + k]
                + if p >= 0 {
                    world[p as usize * 3 + k]
                } else {
                    0.0
                };
        }
    }
    (0..n)
        .map(|b| {
            [
                f64::from(world[b * 3]),
                f64::from(world[b * 3 + 1]),
                f64::from(world[b * 3 + 2]),
            ]
        })
        .collect()
}

/// Bakes clip definitions into the runtime's clips for `set`; also what each IK solve reached.
pub fn bake_with_report(defs: &[ClipDef], set: &CharacterSet) -> (OrdMap<Clip>, Vec<Reach>) {
    let list = reference_joints(set);
    let joint = |name: &str| list[set.bone[name]];
    let len = |a: &str, b: &str| {
        let (p, q) = (joint(a), joint(b));
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    };
    let body = reference_body(set);
    let joints: HashMap<String, Vec3> = set
        .bones
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), list[i]))
        .collect();
    let parents: HashMap<String, String> = set
        .bones
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                n.clone(),
                if set.parents[i] >= 0 {
                    set.bones[set.parents[i] as usize].clone()
                } else {
                    String::new()
                },
            )
        })
        .collect();
    let r = Reference {
        joints,
        parents,
        thigh: set
            .reference
            .as_ref()
            .map_or_else(|| len("thigh_l", "calf_l"), |r| r.thigh),
        shin: set
            .reference
            .as_ref()
            .map_or_else(|| len("calf_l", "foot_l"), |r| r.shin),
        grip: body.grip.unwrap_or([-0.02, -0.055, 0.0]),
        torso: (joint("neck_01")[1] - joint("pelvis")[1]) / WRITTEN.torso,
        head: (joint("eye_l")[1] - joint("Head")[1]) / WRITTEN.eyes,
    };
    REF.with(|c| *c.borrow_mut() = Some(Rc::new(r)));
    REPORT.with(|c| *c.borrow_mut() = Some(Vec::new()));
    let mut out = OrdMap::default();
    for def in defs {
        BAKING.with(|b| *b.borrow_mut() = def.name.clone());
        out.insert(def.name.clone(), bake_one(def, set));
    }
    REF.with(|c| *c.borrow_mut() = None);
    let report = REPORT.with(|c| c.borrow_mut().take()).unwrap_or_default();
    (out, report)
}

/// Bakes clip definitions into the runtime's clips for `set`.
pub fn bake(defs: &[ClipDef], set: &CharacterSet) -> OrdMap<Clip> {
    bake_with_report(defs, set).0
}

const D2R: f64 = std::f64::consts::PI / 360.0;

/// `Math.round`: halves go up.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

fn bake_one(def: &ClipDef, set: &CharacterSet) -> Clip {
    let (seconds, looped) = (def.options.seconds, def.options.looped);
    let cb = set.clip_bones;
    let steps = (js_round(seconds * set.fps)).max(1.0) as usize;
    let frames = if looped { steps } else { steps + 1 };
    let mut q = vec![0i16; frames * cb * 4];
    let mut pelvis = vec![0f32; frames * 3];
    let sp = set.source_pelvis;
    let grip = if def.options.open_hands {
        Expanded::new()
    } else {
        expand(&grip())
    };
    for f in 0..frames {
        let phase = f as f64 / steps as f64;
        let spec = (def.sample)(phase);
        let mut pose = expand(&spec);
        let mut mv = spec.mv.unwrap_or([0.0, 0.0, 0.0]);
        for (k, v) in &grip {
            pose.entry(k.clone()).or_insert(*v);
        }
        for layer in &def.layers {
            let over = (layer.pose)(phase);
            for (k, v) in expand(&over) {
                if let Some(m) = layer.mask
                    && !mask_has(m, &k)
                {
                    continue;
                }
                let o = pose.get(&k).copied().unwrap_or([0.0, 0.0, 0.0]);
                pose.insert(
                    k,
                    if layer.additive {
                        [o[0] + v[0], o[1] + v[1], o[2] + v[2]]
                    } else {
                        v
                    },
                );
            }
            if let Some(m) = over.mv
                && (layer.mask.is_none() || layer.mask == Some(Mask::Legs))
            {
                mv = if layer.additive {
                    [mv[0] + m[0], mv[1] + m[1], mv[2] + m[2]]
                } else {
                    m
                };
            }
        }
        for b in 0..cb {
            let o = (f * cb + b) * 4;
            let Some(e) = pose.get(&set.bones[b]) else {
                q[o + 3] = 32767;
                continue;
            };
            // q = qz * qy * qx (x applied first).
            let (sx, cx) = (e[0] * D2R).sin_cos();
            let (sy, cy) = (e[1] * D2R).sin_cos();
            let (sz, cz) = (e[2] * D2R).sin_cos();
            // qy * qx
            let ax = cy * sx;
            let ay = sy * cx;
            let az = -sy * sx;
            let aw = cy * cx;
            // qz * (qy * qx)
            let x = cz * ax - sz * ay;
            let y = cz * ay + sz * ax;
            let z = cz * az + sz * aw;
            let w = cz * aw - sz * az;
            q[o] = js_round(x * 32767.0) as i16;
            q[o + 1] = js_round(y * 32767.0) as i16;
            q[o + 2] = js_round(z * 32767.0) as i16;
            q[o + 3] = js_round(w * 32767.0) as i16;
        }
        pelvis[f * 3] = (sp[0] + mv[0]) as f32;
        pelvis[f * 3 + 1] = (sp[1] + mv[1]) as f32;
        pelvis[f * 3 + 2] = (sp[2] + mv[2]) as f32;
    }
    Clip {
        name: def.name.clone(),
        frames,
        looped,
        q,
        pelvis,
        speed: def.options.speed.unwrap_or(0.0),
        duration: (if looped { frames } else { frames - 1 }) as f64 / set.fps,
    }
}
