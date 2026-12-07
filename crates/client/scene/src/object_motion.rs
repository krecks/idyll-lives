//! Placed objects' moving parts: a port of web/src/render/shared/objectMotion.ts (S-02), and of the dev pages' clip
//! timing, web/src/debug/clipBench.ts (`bench`).
//!
//! The clips of their models (`MotionParts`) played while residents use them, as the model entry's `motions` say. A
//! use that starts opens its clips (each `delay` seconds in, if it says; only the one for the resident's slot, if it
//! says); each plays back after its `hold` seconds or when the use ends, or, with `every`, plays from rest to rest
//! again every so many seconds while the use lasts; with `out`, it opens again for that long when the use ends (a
//! phone box's door letting the caller out). A loop (`loops`: a rocking chair) goes round from rest to rest while the
//! use lasts, then finishes its round. An object that is open (the sim's `open`: a wall bed folded down) holds its
//! `motions.open` clip open as long as it stays so, and its `motions.night` clip (a coop's hatch shut) from dusk to
//! dawn (a thing it lights, the candles' flames, only while its room's lights are on: `set_unlit`); curtains (content
//! `overWindow`) hold theirs while the sim has them drawn shut (`set_curtains_shut`), not by the clock. A machine
//! running on its own (the sim's `running`) goes round its `motions.running` clip as a use's loop does. A crop's
//! `motions.growth` clip is held where its growth stage is, moving on to the next stage at the clip's own pace. An
//! ambient clip (`idle`: a ceiling fan) goes round all the time (a lamp's only while it's switched on), but only
//! within `ambient_range` of the camera (none on Low), without the shadows being redrawn for it. A fire (content
//! `light.fire`) holds its uses' clips open while it burns at night, and its `burn` clip goes round. A clock's hands
//! (`clock`) show the game's time, set each game minute (each five on Low) within `CLOCK_RANGE` of the camera or the
//! ambient range. A part moved by several clips at once takes all their poses (`part_pose`). Each instance's parts
//! draw from buffers of their own (`MovingTarget`), written only while something moves.
//!
//! Time is the residents' animation time: it stops while the game is paused and runs faster (up to 2.5 times) at
//! higher speeds.
//!
//! Rust shape: the engine's draws are `usize` ids and its matrix buffers `usize` ids too (`MotionHooks` reads and
//! writes them: `objects::ObjectBuffers` is the engine-free store); the states keep each clip by name (the TS kept a
//! reference to the clip, set again on each `set`); a use is a `Use` value, not the TS's `"id:action:interaction"`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use client_base::content_types_a::ObjectDef;
use client_base::js::{self, Record};
use client_base::lens::PLAYBACK_RATE;
use client_base::protocol_build::ObjectPlacement;
use client_base::render_types::{ObjectClipInfo, ObjectClipKind as Kind};
use client_base::snapshot_layout::{HeaderLayout, SnapshotLayout};
use client_base::storeys::object_centre;

use crate::math::{invert, multiply};
use crate::model_clips::{ModelClip, Playing, part_pose};
use crate::model_entry::Motions;

/// A model's moving parts as the motion needs them: by mesh of the template, the part it belongs to (-1 the still
/// body), and the clips (by name, in the file's order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionParts {
    pub parts: Vec<i32>,
    pub clips: Vec<(String, ModelClip)>,
}

impl MotionParts {
    pub fn clip(&self, name: &str) -> Option<&ModelClip> {
        self.clips.iter().find(|(n, _)| n == name).map(|(_, c)| c)
    }
}

/// One placed object's instance: the buffer its matrix lives in (16 floats at `index * 16`), and its moving parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionTarget {
    pub matrices: usize,
    pub index: usize,
    pub moving: Option<MovingTarget>,
}

/// An instance's moving parts: each part's draws draw from a buffer of their own (the same index as the instance's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovingTarget {
    pub parts: Vec<MovingPart>,
    /// Per part: its pose now (16 floats each, identity at rest): where it is, before the instance's matrix.
    pub poses: Vec<f32>,
}

/// A moving part's draws and the buffer they draw from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovingPart {
    pub meshes: Vec<usize>,
    pub matrices: usize,
}

/// How an engine's draws go.
pub trait MotionHooks {
    /// The instance's placement (its 16 floats in its buffer).
    fn placement(&self, target: &MotionTarget) -> [f32; 16];
    /// Writes an instance's moving parts after its matrix (`MovingTarget.poses`, then the placement); with `written`,
    /// the draws go in it for the caller to send up once.
    fn write_moving(&mut self, target: &MotionTarget, written: Option<&mut Vec<usize>>);
    /// Sends a draw's buffer up, its bounds worked out again with `bounds`.
    fn upload(&mut self, draw: usize, bounds: bool);
}

/// Where a crop's growth clip stands (shares of it) for each stage, planted to picked: ripe at rest (the catalog's
/// picture), then picked (the crop gone), growing (smaller) and just planted (seedlings).
pub const GROWTH_TIMES: [f64; 4] = [1.0, 2.0 / 3.0, 0.0, 1.0 / 3.0];

/// Where the resident in slot `k` of `o` is and which way they face (sim coordinates, yaw as sim-core's), as
/// sim-core's `slot_position` and `slot_yaw` have it: at its place (content `places`, turned and sized with it), else
/// spread along the object's width (a bunk's two a hair apart, the upper one right), facing its front.
pub fn slot_place(o: &ObjectPlacement, def: Option<&ObjectDef>, k: usize) -> (f64, f64, f64) {
    let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
    let pi = std::f64::consts::PI;
    if let Some(place) = def.and_then(|d| d.places.as_ref()).and_then(|p| p.get(k)) {
        let a = (o.rot * pi) / 2.0 + (o.turn.unwrap_or(0.0) * pi) / 180.0;
        let (fw, fd) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let x = place.at.0 * o.size.map_or(1.0, |s| s[0] / 100.0 / fw);
        let z = place.at.1 * o.size.map_or(1.0, |s| s[1] / 100.0 / fd);
        let (s, c) = (libm::sin(a), libm::cos(a));
        return (
            cx + c * x + s * z,
            cz - s * x + c * z,
            a + (place.facing.unwrap_or(0.0) * pi) / 180.0,
        );
    }
    let n = def.and_then(|d| d.slots).unwrap_or(1.0).max(1.0);
    let yaw = (o.rot * pi) / 2.0;
    let width = match o.size {
        Some(s) => s[0] / 100.0,
        None if o.rot % 2.0 != 0.0 => o.d,
        None => o.w,
    };
    let bunk = def.and_then(|d| d.bunk).unwrap_or(false);
    let across = (k as f64 - (n - 1.0) / 2.0) * if bunk { 0.04 } else { width / n };
    (
        cx + libm::cos(yaw) * across,
        cz - libm::sin(yaw) * across,
        yaw,
    )
}

/// Which of an object's slots (content `slots`, from 0) a resident at x, z is in: the nearest of their places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotPlaces(Vec<(f64, f64)>);

impl SlotPlaces {
    pub fn of(o: &ObjectPlacement, def: Option<&ObjectDef>) -> SlotPlaces {
        let n = def.and_then(|d| d.slots).unwrap_or(1.0).max(1.0) as usize;
        SlotPlaces(
            (0..n)
                .map(|k| slot_place(o, def, k))
                .map(|(x, z, _)| (x, z))
                .collect(),
        )
    }

    pub fn slot(&self, x: f64, z: f64) -> usize {
        let p = &self.0;
        let mut best = 0;
        for k in 1..p.len() {
            if (p[k].0 - x).hypot(p[k].1 - z) < (p[best].0 - x).hypot(p[best].1 - z) {
                best = k;
            }
        }
        best
    }
}

/// Poses for `parts` moving parts, all at rest.
pub fn rest_poses(parts: usize) -> Vec<f32> {
    let mut poses = vec![0.0; parts * 16];
    for k in 0..parts {
        identity_at(&mut poses, k * 16);
    }
    poses
}

/// The identity matrix into `out` at `offset`.
pub fn identity_at(out: &mut [f32], offset: usize) {
    out[offset..offset + 16].fill(0.0);
    for i in 0..4 {
        out[offset + i * 5] = 1.0;
    }
}

/// A placed object with moving parts.
#[derive(Clone, Debug, PartialEq)]
pub struct MovingObject {
    pub id: f64,
    pub target: MotionTarget,
    pub motion: Rc<MotionParts>,
    pub motions: Rc<Motions>,
    /// Its definition's interaction ids, by the snapshot's `interaction` index.
    pub interactions: Rc<Vec<String>>,
    /// Open (the placement's `open`): its `motions.open` clip is held open.
    pub open: bool,
    /// A crop's growth stage (the placement's `growth`: 0 planted, 1 growing, 2 ripe, 3 picked).
    pub stage: Option<f64>,
    /// A machine running on its own (the placement's `running`).
    pub running: bool,
    /// The slots' places, for clips with a `slot`.
    pub slot_of: Option<SlotPlaces>,
    /// A lamp with a switch: its `idle` clip goes round only while it's switched on.
    pub lamp: bool,
    /// A fire: these clips (its flames, its uses') are held open while it burns at night.
    pub burns: Option<Vec<String>>,
    /// Curtains: their `night` clip is held while they're drawn shut, not from dusk to dawn.
    pub curtain: bool,
}

/// Metres from the camera within which clocks show the time, at least (Low has no ambient range).
const CLOCK_RANGE: f64 = 30.0;
/// Game minutes between the clocks' hands being set: on Medium and High, and on Low.
const CLOCK_STEP: f64 = 1.0;
const CLOCK_STEP_LOW: f64 = 5.0;
/// Frames between looks at clocks that came into range while the time stood still.
const CLOCK_LOOK: u32 = 30;

/// The use that opened a clip: none (`""` in the TS), a machine running on its own, or a resident's (id, action, interaction).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    None,
    Running,
    Sim(u32, i32, i32),
}

/// A clip of one object: how far it has played, and what plays it.
#[derive(Clone, Debug)]
struct ClipState {
    name: String,
    /// Seconds into the clip (0: at rest).
    time: f64,
    use_: Use,
    /// Animation time it plays back from (Infinity: when the use ends).
    until: f64,
    /// Animation time it starts opening (its `delay` after the use starts), or its next round (`every`).
    start: f64,
    every: Option<f64>,
    out: Option<f64>,
    leaving: bool,
    over: Option<i8>,
    progress: Option<f64>,
    kind: Kind,
}

impl ClipState {
    fn new(name: &str, time: f64, kind: Kind) -> ClipState {
        ClipState {
            name: name.to_string(),
            time,
            use_: Use::None,
            until: f64::INFINITY,
            start: 0.0,
            every: None,
            out: None,
            leaving: false,
            over: None,
            progress: None,
            kind,
        }
    }
}

/// A clip a use wants this frame.
#[derive(Clone, Debug)]
struct Wanted {
    use_: Use,
    hold: Option<f64>,
    delay: Option<f64>,
    every: Option<f64>,
    out: Option<f64>,
    over: Option<i8>,
    progress: Option<f64>,
    kind: Kind,
}

impl Wanted {
    fn looped(use_: Use) -> Wanted {
        Wanted {
            use_,
            hold: None,
            delay: None,
            every: None,
            out: None,
            over: None,
            progress: None,
            kind: Kind::Loop,
        }
    }
}

/// What `update` moved: parts that a use moves (bounds and shadows follow), or only ambient ones (neither does).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    pub moved: bool,
    pub ambient: bool,
}

fn truthy(x: Option<f64>) -> bool {
    x.is_some_and(|x| x != 0.0 && !x.is_nan())
}

fn find<'a>(clips: &'a mut [ClipState], name: &str) -> Option<&'a mut ClipState> {
    clips.iter_mut().find(|c| c.name == name)
}

/// The real rate a snapshot plays at (`gameSpeed.ts` `playbackRate`, on the snapshot's floats).
pub fn playback_rate(snap: &[f32], header: &HeaderLayout) -> f64 {
    if let Some(r) = header.rate {
        return snap.get(r as usize).map_or(0.0, |&v| v as f64);
    }
    let speed = js::to_int32(
        snap.get(header.speed as usize)
            .map_or(f64::NAN, |&v| v as f64),
    );
    usize::try_from(speed)
        .ok()
        .and_then(|i| PLAYBACK_RATE.get(i))
        .copied()
        .unwrap_or(1.0)
}

/// Writes an instance's moving parts' poses where the clips playing (`playing`, each at its seconds) have them
/// together (`part_pose`; at rest where none does). The caller writes them after its placement
/// (`MotionHooks::write_moving`; the TS's `poseParts` called it here).
pub fn pose_parts(target: &mut MotionTarget, playing: &[Playing]) {
    let Some(moving) = target.moving.as_mut() else {
        return;
    };
    for part in 0..moving.parts.len() {
        if !part_pose(playing, part as f64, &mut moving.poses, part * 16) {
            identity_at(&mut moving.poses, part * 16);
        }
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Growth => "growth",
        _ => "",
    }
}

fn playing<'a>(motion: &'a MotionParts, clips: &[ClipState]) -> Vec<Playing<'a>> {
    clips
        .iter()
        .filter_map(|c| {
            Some(Playing {
                clip: motion.clip(&c.name)?,
                time: c.time,
                kind: Some(kind_name(c.kind)),
            })
        })
        .collect()
}

/// Poses `o`'s parts where `clips` have them and writes them (`written`: the draws whose buffers changed; else they go up now).
fn pose<H: MotionHooks>(
    hooks: &mut H,
    o: &mut MovingObject,
    clips: &[ClipState],
    written: Option<&mut Vec<usize>>,
) {
    if o.target.moving.is_none() {
        return;
    }
    let motion = o.motion.clone();
    pose_parts(&mut o.target, &playing(&motion, clips));
    hooks.write_moving(&o.target, written);
}

/// A crop's growth clip and where its stage has it (seconds), if it has both.
fn growth(o: &MovingObject) -> Option<(String, f64)> {
    let name = o.motions.growth.as_ref()?;
    let stage = o.stage?;
    let clip = o.motion.clip(name)?;
    let share = if stage >= 0.0 && stage.fract() == 0.0 {
        GROWTH_TIMES.get(stage as usize).copied()
    } else {
        None
    };
    Some((name.clone(), share.unwrap_or(0.0) * clip.duration))
}

fn distance2<H: MotionHooks>(hooks: &H, o: &MovingObject, eye: [f64; 3]) -> f64 {
    let m = hooks.placement(&o.target);
    (m[12] as f64 - eye[0]).powi(2)
        + (m[13] as f64 - eye[1]).powi(2)
        + (m[14] as f64 - eye[2]).powi(2)
}

fn push_unique(list: &mut Vec<usize>, draw: usize) {
    if !list.contains(&draw) {
        list.push(draw);
    }
}

fn id_key(id: f64) -> i64 {
    id as i64
}

pub struct ObjectMotion<H: MotionHooks> {
    pub hooks: H,
    objects: Vec<MovingObject>,
    by_id: HashMap<i64, usize>,
    /// The ids of those running on their own.
    running: Vec<i64>,
    /// By object id, the clips in the order they started. Kept across world rebuilds, so a door mid-swing carries on.
    states: HashMap<i64, Vec<ClipState>>,
    clock: f64,
    last_now: f64,
    /// Uses this frame: by object id, the clips wanted by clip name.
    wanted: HashMap<i64, Record<Wanted>>,
    ambient_range: f64,
    /// The objects with clock hands (indices into `objects`), and the step of the game's time each shows.
    clocks: Vec<usize>,
    clock_shown: HashMap<i64, f64>,
    clock_step: f64,
    clock_frames: u32,
    minute: f64,
    night: Option<bool>,
    snap_night: bool,
    lamps_off: HashSet<i64>,
    curtains_shut: Option<HashSet<i64>>,
    snap_curtains: bool,
    unlit: Box<dyn Fn(f64) -> bool>,
    /// Reduce motion (the settings'): a fire's flames hold still.
    pub reduced_motion: bool,
    moved_draws: Vec<usize>,
    written_draws: Vec<usize>,
    held_now: Vec<String>,
}

impl<H: MotionHooks> ObjectMotion<H> {
    pub fn new(hooks: H) -> ObjectMotion<H> {
        ObjectMotion {
            hooks,
            objects: Vec::new(),
            by_id: HashMap::new(),
            running: Vec::new(),
            states: HashMap::new(),
            clock: 0.0,
            last_now: 0.0,
            wanted: HashMap::new(),
            ambient_range: 0.0,
            clocks: Vec::new(),
            clock_shown: HashMap::new(),
            clock_step: -1.0,
            clock_frames: 0,
            minute: 0.0,
            night: None,
            snap_night: false,
            lamps_off: HashSet::new(),
            curtains_shut: None,
            snap_curtains: false,
            unlit: Box::new(|_| false),
            reduced_motion: false,
            moved_draws: Vec::new(),
            written_draws: Vec::new(),
            held_now: Vec::new(),
        }
    }

    /// The things numbered again (`to`: old id to new; an id not in it keeps its number): a town taken on in place
    /// whose new game numbers the same things otherwise.
    pub fn renumber(&mut self, to: &HashMap<i64, f64>) {
        let re = |id: i64| to.get(&id).map_or(id, |&n| n as i64);
        fn rekey<V>(m: &mut HashMap<i64, V>, re: impl Fn(i64) -> i64) {
            *m = std::mem::take(m)
                .into_iter()
                .map(|(k, v)| (re(k), v))
                .collect();
        }
        for o in &mut self.objects {
            o.id = re(o.id as i64) as f64;
        }
        rekey(&mut self.by_id, re);
        rekey(&mut self.states, re);
        rekey(&mut self.wanted, re);
        rekey(&mut self.clock_shown, re);
        self.running.iter_mut().for_each(|id| *id = re(*id));
        self.lamps_off = self.lamps_off.iter().map(|&id| re(id)).collect();
        if let Some(shut) = &mut self.curtains_shut {
            *shut = shut.iter().map(|&id| re(id)).collect();
        }
    }

    /// Fixed-step playback: the clips' clock back to 0, so the same frames move the same.
    pub fn restart_clock(&mut self) {
        self.clock = 0.0;
        self.last_now = 0.0;
        self.clock_frames = 0;
    }

    /// The lamps' level (0 by day to 1 at night): night clips close from about half way up and open again below. The
    /// first level after a world is built shows them as they are, without playing.
    pub fn set_lamps(&mut self, level: f64) {
        let night = if self.night == Some(true) {
            level > 0.4
        } else {
            level > 0.55
        };
        if self.night.is_none() {
            self.snap_night = true;
        }
        self.night = Some(night);
    }

    /// Ambient clips play within `range` metres of the camera (0: nowhere, all at rest).
    pub fn set_ambient_range(&mut self, range: f64) {
        self.ambient_range = range;
    }

    /// The lamps (and fires) switched off, by object id.
    pub fn set_lamps_off(&mut self, off: impl IntoIterator<Item = f64>) {
        self.lamps_off = off.into_iter().map(id_key).collect();
    }

    /// The curtains drawn shut, by object id: drawn while they are, played as they're drawn or opened.
    pub fn set_curtains_shut(&mut self, shut: impl IntoIterator<Item = f64>) {
        if self.curtains_shut.is_none() {
            self.snap_curtains = true;
        }
        self.curtains_shut = Some(shut.into_iter().map(id_key).collect());
    }

    /// Which objects glow with their room's lights and have them out now: their `night` clip is held open only while
    /// the room is lit.
    pub fn set_unlit(&mut self, unlit: Box<dyn Fn(f64) -> bool>) {
        self.unlit = unlit;
    }

    /// What opened or closed, or grew, since the world was built: the clips follow on from here.
    pub fn patch(&mut self, objects: &[ObjectPlacement]) {
        for o in objects {
            let Some(&i) = self.by_id.get(&id_key(o.id)) else {
                continue;
            };
            let moving = &mut self.objects[i];
            moving.open = o.open.unwrap_or(false);
            moving.stage = o.growth;
            moving.running = o.running.unwrap_or(false);
        }
        self.find_running();
    }

    fn find_running(&mut self) {
        self.running.clear();
        for (&id, &i) in &self.by_id {
            let o = &self.objects[i];
            if o.running && o.motions.running.is_some() {
                self.running.push(id);
            }
        }
        // (The TS kept them in the world's order; any order gives the same wants.)
        self.running.sort_unstable();
    }

    /// The clips on object `id` and how far in each is (dev tools).
    pub fn clips_of(&self, id: f64) -> Option<Vec<(String, ObjectClipInfo)>> {
        let states = self.states.get(&id_key(id))?;
        let o = self.object(id);
        Some(
            states
                .iter()
                .map(|c| {
                    let duration = o
                        .and_then(|o| o.motion.clip(&c.name))
                        .map_or(0.0, |c| c.duration);
                    (
                        c.name.clone(),
                        ObjectClipInfo {
                            kind: c.kind,
                            time: c.time,
                            duration,
                        },
                    )
                })
                .collect(),
        )
    }

    /// Object `id`'s model clips (dev tools).
    pub fn motions_of(&self, id: f64) -> Option<&Motions> {
        self.object(id).map(|o| &*o.motions)
    }

    /// The object `id` as set, with its target (its moving parts' poses).
    pub fn object(&self, id: f64) -> Option<&MovingObject> {
        self.by_id.get(&id_key(id)).map(|&i| &self.objects[i])
    }

    /// Whether fire `id`'s flames are going round (lit, at night, near the camera, motion not reduced).
    pub fn burning(&self, id: f64) -> bool {
        let Some(burn) = self.object(id).and_then(|o| o.motions.burn.as_ref()) else {
            return false;
        };
        !self.reduced_motion
            && self
                .states
                .get(&id_key(id))
                .is_some_and(|c| c.iter().any(|c| &c.name == burn))
    }

    /// The clips `o` holds open now: its `open` one while open, its `night` one at night (curtains' while drawn), a
    /// fire's flames while it burns at night.
    fn held(&self, o: &MovingObject, held: &mut Vec<String>) {
        held.clear();
        if let (true, Some(open)) = (o.open, &o.motions.open) {
            held.push(open.clone());
        }
        if let Some(night) = &o.motions.night {
            let shut = if o.curtain {
                self.curtains_shut
                    .as_ref()
                    .is_some_and(|s| s.contains(&id_key(o.id)))
            } else {
                self.night == Some(true) && !(self.unlit)(o.id)
            };
            if shut {
                held.push(night.clone());
            }
        }
        if let (Some(true), Some(burns)) = (self.night, &o.burns)
            && !self.lamps_off.contains(&id_key(o.id))
        {
            held.extend(burns.iter().cloned());
        }
    }

    /// The objects of a newly built world; those still mid-clip are posed again.
    pub fn set(&mut self, objects: Vec<MovingObject>) {
        let before: HashSet<i64> = self.by_id.keys().copied().collect();
        self.by_id = objects
            .iter()
            .enumerate()
            .map(|(i, o)| (id_key(o.id), i))
            .collect();
        self.objects = objects;
        self.find_running();
        let by_id = &self.by_id;
        self.states.retain(|id, _| by_id.contains_key(id));
        // What is open when first seen is shown open, without the opening; what opens later opens on screen.
        let mut held = std::mem::take(&mut self.held_now);
        for i in 0..self.objects.len() {
            let o = &self.objects[i];
            let id = id_key(o.id);
            if before.contains(&id) {
                continue;
            }
            if let Some((name, at)) = growth(o) {
                let clips = self.states.entry(id).or_default();
                match find(clips, &name) {
                    Some(c) => *c = ClipState::new(&name, at, Kind::Growth),
                    None => clips.push(ClipState::new(&name, at, Kind::Growth)),
                }
            }
            self.held(o, &mut held);
            for name in &held {
                let Some(clip) = o.motion.clip(name) else {
                    continue;
                };
                let clips = self.states.entry(id).or_default();
                if find(clips, name).is_none() {
                    clips.push(ClipState::new(name, clip.duration, Kind::Use));
                }
            }
        }
        self.held_now = held;
        // Clocks: their hands are set by the next frame (`set_clocks`).
        self.clocks = (0..self.objects.len())
            .filter(|&i| self.objects[i].motions.clock.is_some())
            .collect();
        self.clock_shown.clear();
        self.clock_step = -1.0;
        for &i in &self.clocks {
            let o = &self.objects[i];
            let clock = o.motions.clock.as_ref().unwrap();
            for name in [&clock.hour, &clock.minute].into_iter().flatten() {
                if o.motion.clip(name).is_none() {
                    continue;
                }
                let clips = self.states.entry(id_key(o.id)).or_default();
                if find(clips, name).is_none() {
                    clips.push(ClipState::new(name, 0.0, Kind::Clock));
                }
            }
        }
        for (id, clips) in self.states.iter_mut() {
            let o = &mut self.objects[self.by_id[id]];
            clips.retain(|c| o.motion.clip(&c.name).is_some());
            pose(&mut self.hooks, o, clips, None);
        }
    }

    pub fn clear(&mut self) {
        self.objects.clear();
        self.by_id.clear();
        self.running.clear();
        self.states.clear();
        self.clocks.clear();
        self.clock_shown.clear();
        self.night = None;
    }

    /// Plays this frame's clips, the ambient ones near `eye` (the camera). `curr`: the snapshot drawn, `now` the
    /// frame's time (ms), `action_tags` the layout's animation tags.
    pub fn update(
        &mut self,
        curr: &[f32],
        layout: &SnapshotLayout,
        now: f64,
        action_tags: &[String],
        eye: [f64; 3],
    ) -> Moved {
        let mut dt = if self.last_now != 0.0 && !self.last_now.is_nan() {
            ((now - self.last_now) / 1000.0).max(0.0).min(0.1)
        } else {
            0.0
        };
        self.last_now = now;
        self.minute = curr
            .get(layout.header.minute as usize)
            .map_or(0.0, |&v| v as f64);
        let mut result = Moved::default();
        if self.objects.is_empty() {
            return result;
        }
        dt *= playback_rate(curr, &layout.header).min(2.5);
        self.clock += dt;

        self.find_uses(curr, layout, action_tags);
        // (Kept from frame to frame: no allocations once warm.)
        let mut moved = std::mem::take(&mut self.moved_draws);
        let mut written = std::mem::take(&mut self.written_draws);
        let mut held = std::mem::take(&mut self.held_now);
        moved.clear();
        written.clear();
        let mut ambient = false;
        let reach = self.ambient_range * self.ambient_range;
        for i in 0..self.objects.len() {
            let o = &self.objects[i];
            let id = id_key(o.id);
            self.held(o, &mut held);
            let near = || reach > 0.0 && distance2(&self.hooks, o, eye) < reach;
            let off = self.lamps_off.contains(&id);
            // (A lamp's, a fan's blades, only while it's switched on.)
            let idle = o
                .motions
                .idle
                .as_ref()
                .filter(|_| !(o.lamp && off) && near());
            // A fire's flames flicker: their `burn` clip goes round while it burns at night, near the camera.
            let burning = o
                .motions
                .burn
                .as_ref()
                .filter(|_| self.night == Some(true) && !self.reduced_motion && !off && near());
            let growth = growth(o);
            let wanted = self.wanted.get(&id);
            if (wanted.is_some()
                || !held.is_empty()
                || idle.is_some()
                || growth.is_some()
                || burning.is_some())
                && !self.states.contains_key(&id)
            {
                self.states.insert(id, Vec::new());
            }
            let Some(clips) = self.states.get_mut(&id) else {
                continue;
            };
            for name in &held {
                if o.motion.clip(name).is_some() && find(clips, name).is_none() {
                    clips.push(ClipState::new(name, 0.0, Kind::Use));
                }
            }
            // The first lighting of a world: night clips as it is, without playing (curtains as the sim first says).
            let snap = o.motions.night.as_ref().filter(|_| {
                if o.curtain {
                    self.snap_curtains
                } else {
                    self.snap_night
                }
            });
            if let Some((name, at)) = &growth
                && find(clips, name).is_none()
            {
                clips.push(ClipState::new(name, *at, Kind::Growth));
            }
            if let Some(idle) = idle
                && o.motion.clip(idle).is_some()
                && find(clips, idle).is_none()
            {
                clips.push(ClipState::new(idle, 0.0, Kind::Idle));
            }
            // (Each fire on a beat of its own: its id offsets where its flames are in their round.)
            if let Some(burning) = burning
                && let Some(clip) = o.motion.clip(burning)
                && find(clips, burning).is_none()
            {
                clips.push(ClipState::new(
                    burning,
                    (o.id * 0.37) % clip.duration,
                    Kind::Burn,
                ));
            }
            let mut changed = false;
            let mut drifted = false;
            if let Some(wanted) = wanted {
                for (name, want) in wanted.entries() {
                    if o.motion.clip(name).is_none() {
                        continue;
                    }
                    if let Some(state) = find(clips, name)
                        && state.use_ == want.use_
                    {
                        state.progress = want.progress;
                        continue;
                    }
                    // A new use: open (again, from its delay on), go round, start its rounds, or go along with it.
                    let start = self.clock + want.delay.unwrap_or(0.0);
                    let until = want.hold.map_or(f64::INFINITY, |h| start + h);
                    let kind = if want.over.is_some_and(|o| o != 0) {
                        Kind::Over
                    } else if truthy(want.every) {
                        Kind::Repeat
                    } else {
                        want.kind
                    };
                    let fresh = ClipState {
                        name: name.to_string(),
                        time: 0.0,
                        use_: want.use_,
                        until,
                        start,
                        every: want.every,
                        out: want.out,
                        leaving: false,
                        over: want.over,
                        progress: want.progress,
                        kind,
                    };
                    match find(clips, name) {
                        Some(state) => {
                            *state = ClipState {
                                time: state.time,
                                ..fresh
                            }
                        }
                        None => clips.push(fresh),
                    }
                }
            }
            let mut k = 0;
            while k < clips.len() {
                let d = o.motion.clip(&clips[k].name).map_or(0.0, |c| c.duration);
                let want = wanted.and_then(|w| w.get(&clips[k].name));
                let state = &mut clips[k];
                if state.kind == Kind::Clock {
                    k += 1;
                    continue;
                }
                if state.kind == Kind::Idle || state.kind == Kind::Burn {
                    // Round and round near the camera (a fire's flames while it burns); at rest further off.
                    let keep = if state.kind == Kind::Idle {
                        idle
                    } else {
                        burning
                    };
                    if keep != Some(&state.name) {
                        clips.remove(k);
                        drifted = true;
                        continue;
                    } else if dt != 0.0 && d > 0.0 {
                        state.time = (state.time + dt) % d;
                        drifted = true;
                    }
                    k += 1;
                    continue;
                }
                if state.kind == Kind::Over {
                    if state.use_ != Use::None && want.is_some_and(|w| w.use_ == state.use_) {
                        // Where the use has got to.
                        let p = state.progress.unwrap_or(0.0).max(0.0).min(1.0);
                        let time = (if state.over == Some(-1) { 1.0 - p } else { p }) * d;
                        if time != state.time {
                            changed = true;
                        }
                        state.time = time;
                        k += 1;
                        continue;
                    }
                    // Over: as an ordinary clip now, held open if the object is so. One played to its end stays there a
                    // moment (the crop squashed away while its growth clip goes on to picked) before it plays back.
                    let linger = if state.over == Some(1) { 1.0 } else { 0.0 };
                    state.kind = Kind::Use;
                    state.use_ = Use::None;
                    state.start = self.clock;
                    state.until = self.clock + linger;
                    state.leaving = linger > 0.0;
                    state.over = None;
                }
                if state.kind == Kind::Growth {
                    // On towards where the stage has it.
                    let at = match &growth {
                        Some((g, at)) if *g == state.name => *at,
                        _ => 0.0,
                    };
                    let time = if state.time < at {
                        at.min(state.time + dt)
                    } else {
                        at.max(state.time - dt)
                    };
                    if time != state.time {
                        changed = true;
                    }
                    state.time = time;
                    if growth.is_none() && time == 0.0 {
                        clips.remove(k);
                        continue;
                    }
                    k += 1;
                    continue;
                }
                let using = state.use_ != Use::None && want.is_some_and(|w| w.use_ == state.use_);
                // (A use that ended leaves the use empty: nothing wanted then is no use keeping it open; one that lets
                // them out opens again for its `out` seconds.)
                if !using && want.is_none() {
                    if state.use_ != Use::None && truthy(state.out) {
                        state.start = self.clock;
                        state.until = self.clock + state.out.unwrap();
                        state.leaving = true;
                    }
                    state.use_ = Use::None;
                }
                if state.kind == Kind::Repeat {
                    // From rest to rest each round, the first its `delay` into the use, then every `every` seconds;
                    // once not used, it finishes its round.
                    if state.time == 0.0 || state.time.is_nan() {
                        if !using {
                            clips.remove(k);
                            continue;
                        }
                        if dt == 0.0 || self.clock < state.start {
                            k += 1;
                            continue;
                        }
                        state.start = (state.start + state.every.unwrap_or(d)).max(self.clock);
                    }
                    let time = state.time + dt;
                    state.time = if time >= d { 0.0 } else { time };
                    changed = true;
                    if state.time == 0.0 && !using {
                        clips.remove(k);
                        continue;
                    }
                    k += 1;
                    continue;
                }
                let is_held = held.contains(&state.name);
                if state.kind == Kind::Loop && !is_held {
                    // Round and round while used; once not, on to the end of the round and stop there (at rest: a
                    // loop ends where it starts). One that never got going stops where it is.
                    if !using && (state.time == 0.0 || state.time + dt >= d) {
                        changed = true;
                        clips.remove(k);
                        continue;
                    }
                    let time = if using && d > 0.0 {
                        (state.time + dt) % d
                    } else {
                        state.time + dt
                    };
                    if time != state.time {
                        changed = true;
                    }
                    state.time = time;
                    k += 1;
                    continue;
                }
                let open = is_held
                    || ((using || state.leaving)
                        && self.clock >= state.start
                        && self.clock < state.until);
                let step = if snap == Some(&state.name) { d } else { dt };
                let time = (state.time + if open { step } else { -step })
                    .max(0.0)
                    .min(d);
                if time != state.time {
                    changed = true;
                }
                state.time = time;
                // Closed again after its `hold`, it stays so (kept) until the use ends; a new use opens it again.
                if time == 0.0 && !open && !using {
                    clips.remove(k);
                    continue;
                }
                k += 1;
            }
            if changed || drifted {
                let o = &mut self.objects[i];
                pose(&mut self.hooks, o, clips, Some(&mut written));
                if changed {
                    for part in &o.target.moving.as_ref().unwrap().parts {
                        for &draw in &part.meshes {
                            push_unique(&mut moved, draw);
                        }
                    }
                } else {
                    ambient = true;
                }
            }
            if clips.is_empty() {
                self.states.remove(&id);
            }
        }
        self.held_now = held;
        self.snap_night = false;
        self.snap_curtains = false;
        if !self.clocks.is_empty() && self.set_clocks(eye, &mut written) {
            ambient = true;
        }
        // Each buffer written goes up once, however many of its instances moved; culled by where the parts are now (an
        // open door reaches out of the closed model's box). Ambient clips stay about where they are at rest: their
        // bounds aren't worth working out again.
        for &draw in &written {
            self.hooks.upload(draw, moved.contains(&draw));
        }
        for &draw in &moved {
            if !written.contains(&draw) {
                self.hooks.upload(draw, true);
            }
        }
        result.moved = !moved.is_empty();
        result.ambient = ambient;
        self.moved_draws = moved;
        self.written_draws = written;
        result
    }

    /// How object `id`'s seat (`motions.ride`: the first part its clip moves) has moved from rest, in world space (a
    /// point at rest times it is where it is now), for the residents sitting or lying on it; None while it rests.
    pub fn ride(&self, id: f64) -> Option<[f32; 16]> {
        let o = self.object(id)?;
        let name = o.motions.ride.as_ref()?;
        let clips = self.states.get(&id_key(id))?;
        let state = clips.iter().find(|c| &c.name == name)?;
        let part = o.motion.clip(&state.name)?.tracks.first()?.part;
        let mut tmp = [0.0f32; 16];
        if !part_pose(&playing(&o.motion, clips), part, &mut tmp, 0) {
            return None;
        }
        // (As the TS's Float32Arrays: each step rounded to f32.)
        let round = |m: [f64; 16]| m.map(|v| v as f32 as f64);
        let placed = self.hooks.placement(&o.target).map(|v| v as f64);
        let mut inv = [0.0; 16];
        invert(&placed, &mut inv);
        let mut a = [0.0; 16];
        multiply(&round(inv), &tmp.map(|v| v as f64), &mut a);
        let mut out = [0.0; 16];
        multiply(&round(a), &placed, &mut out);
        Some(out.map(|v| v as f32))
    }

    /// The ids of the objects with a clip playing (or held) now.
    pub fn playing_ids(&self) -> impl Iterator<Item = f64> + '_ {
        self.states.keys().map(|&k| k as f64)
    }

    /// How far round (0..1) object `id`'s loop is now (a bike's pedals, for the rider's feet); None while none plays.
    pub fn loop_phase(&self, id: f64) -> Option<f64> {
        let o = self.object(id)?;
        for state in self.states.get(&id_key(id))? {
            let d = o.motion.clip(&state.name).map_or(0.0, |c| c.duration);
            if state.kind == Kind::Loop && d > 0.0 {
                return Some((state.time / d) % 1.0);
            }
        }
        None
    }

    /// Which objects residents use this frame, and the clip each use plays.
    fn find_uses(&mut self, curr: &[f32], layout: &SnapshotLayout, action_tags: &[String]) {
        self.wanted.clear();
        // Machines running on their own, nobody at them: round and round, as a use's loop (one use all the while).
        for &id in &self.running {
            let o = &self.objects[self.by_id[&id]];
            if let Some(clip) = &o.motions.running {
                let mut w = Record::new();
                w.set(clip, Wanted::looped(Use::Running));
                self.wanted.insert(id, w);
            }
        }
        let k = &layout.sim;
        let at = |i: f64| curr.get(i as usize).map_or(f64::NAN, |&v| v as f64);
        let (h, s) = (layout.header_len, layout.sim_stride);
        let count = js::to_int32(at(layout.header.sim_count));
        for j in 0..count.max(0) {
            let o = h + j as f64 * s;
            let id = js::to_int32(at(o + k.object));
            let act = js::to_int32(at(o + k.action));
            // Only while using it, not while walking to it.
            if id < 0 || act < 0 {
                continue;
            }
            let Some(&index) = self.by_id.get(&(id as i64)) else {
                continue;
            };
            let object = &self.objects[index];
            let interaction = k.interaction.map_or(-1, |i| js::to_int32(at(o + i)));
            let it = usize::try_from(interaction)
                .ok()
                .and_then(|i| object.interactions.get(i))
                .map_or("", |s| s.as_str());
            let tag = action_tags.get(act as usize).map_or("", |s| s.as_str());
            let uses = &object.motions.uses;
            let clips = uses.get(it).or_else(|| uses.get(tag));
            let loops = &object.motions.loops;
            let looped = loops.get(it).or_else(|| loops.get(tag));
            if clips.is_none() && looped.is_none() {
                continue;
            }
            let use_ = Use::Sim((at(o + k.id) as f32).to_bits(), act, interaction);
            let progress = k.progress.map(|p| at(o + p));
            let wanted = self.wanted.entry(id as i64).or_default();
            let mut slot: Option<usize> = None;
            for c in clips.into_iter().flatten() {
                // A clip for one slot (a bunk's duvet): only for the resident there.
                if let Some(only) = c.slot {
                    let s = *slot.get_or_insert_with(|| {
                        object
                            .slot_of
                            .as_ref()
                            .map_or(0, |p| p.slot(at(o + k.x), at(o + k.z)))
                    });
                    if only != s as f64 {
                        continue;
                    }
                }
                // (Along with the use only where the snapshot says how far it is.)
                let along = c
                    .over
                    .filter(|&v| v != 0 && progress.is_some_and(|p| p >= 0.0));
                let want = Wanted {
                    use_,
                    hold: c.hold,
                    delay: c.delay,
                    every: c.every,
                    out: c.out,
                    over: along,
                    progress,
                    kind: Kind::Use,
                };
                wanted.set(&c.clip, want);
            }
            if let Some(l) = looped {
                wanted.set(l, Wanted::looped(use_));
            }
        }
    }

    /// Sets the hands of the clocks near `eye` that show another time than the game's (to the game minute; to five on
    /// Low), including those come near while it stood still (looked for every `CLOCK_LOOK` frames). True if any moved.
    fn set_clocks(&mut self, eye: [f64; 3], written: &mut Vec<usize>) -> bool {
        let step = if self.ambient_range > 0.0 {
            CLOCK_STEP
        } else {
            CLOCK_STEP_LOW
        };
        let shown = (self.minute / step).floor();
        self.clock_frames += 1;
        let look = self.clock_frames >= CLOCK_LOOK;
        if look {
            self.clock_frames = 0;
        } else if shown == self.clock_step {
            return false;
        }
        self.clock_step = shown;
        let range = self.ambient_range.max(CLOCK_RANGE);
        let minute = shown * step;
        let mut moved = false;
        for n in 0..self.clocks.len() {
            let o = &mut self.objects[self.clocks[n]];
            let id = id_key(o.id);
            let Some(clips) = self.states.get_mut(&id) else {
                continue;
            };
            if self.clock_shown.get(&id) == Some(&shown)
                || distance2(&self.hooks, o, eye) > range * range
            {
                continue;
            }
            let clock = o.motions.clock.clone().unwrap();
            let at = clock.at.unwrap_or(0.0);
            for (name, period) in [(&clock.hour, 720.0), (&clock.minute, 60.0)] {
                let Some(name) = name else { continue };
                let d = o.motion.clip(name).map_or(0.0, |c| c.duration);
                if let Some(state) = find(clips, name).filter(|s| s.kind == Kind::Clock) {
                    state.time = ((((minute - at) / period) % 1.0 + 1.0) % 1.0) * d;
                }
            }
            self.clock_shown.insert(id, shown);
            pose(&mut self.hooks, o, clips, Some(written));
            moved = true;
        }
        moved
    }
}

/// How the dev pages play a model's clips the way the game does (`/clips.html`, `/inspect.html`): which kind each
/// clip is by the model entry's `motions`, how long its turn takes, and where it is at a time into the bench.
///
/// - a use's clip (`uses`, `open`, `night`, and clips nothing plays): at rest (and its `delay`), opening, held open,
///   closing again;
/// - a use's clip that repeats (`every`): at rest (and its `delay`), then from rest to rest twice, `every` seconds apart;
/// - a loop (`loops`, `running`): at rest, then round after round, stopping at rest;
/// - the ambient clip (`idle`): round after round, always, alongside the others;
/// - a clock's hands (`clock`): always, an hour of the game's time a second;
/// - the growth clip (`growth`): each stage in turn, moving on to the next at the clip's pace (`GROWTH_TIMES`).
pub mod bench {
    use super::GROWTH_TIMES;
    use crate::model_clips::ModelClip;
    use serde_json::Value;
    use std::collections::HashMap;

    /// How a clip plays.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Use,
        Repeat,
        Loop,
        Idle,
        Growth,
        Clock,
    }

    /// Seconds at rest before a clip plays, held open (a use), and running (a loop's rounds, at least two).
    pub const REST: f64 = 0.9;
    pub const HOLD: f64 = 1.6;
    pub const RUNNING: f64 = 2.4;
    /// How long each growth stage shows.
    pub const STAGE: f64 = 1.6;

    /// How a clip the entry names plays (and a use's `delay` and `every`, a clock hand's `period` and `at`).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Playing {
        pub kind: Kind,
        pub delay: Option<f64>,
        pub every: Option<f64>,
        pub period: Option<f64>,
        pub at: Option<f64>,
    }

    impl Playing {
        fn of(kind: Kind) -> Playing {
            Playing {
                kind,
                delay: None,
                every: None,
                period: None,
                at: None,
            }
        }
    }

    fn number(v: Option<&Value>) -> Option<f64> {
        v.and_then(Value::as_f64)
    }

    fn truthy(v: Option<f64>) -> bool {
        v.is_some_and(|x| x != 0.0 && !x.is_nan())
    }

    fn name(v: Option<&Value>) -> Option<&str> {
        v.and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    /// How each clip the entry's `motions` (as written, read loosely) names plays; clips it doesn't name play as a use's.
    pub fn kinds(motions: Option<&Value>) -> HashMap<String, Playing> {
        let mut out = HashMap::new();
        let Some(m) = motions.filter(|m| m.is_object()) else {
            return out;
        };
        for value in m
            .get("uses")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|u| u.values())
        {
            let list = value
                .as_array()
                .map_or(std::slice::from_ref(value), |a| a.as_slice());
            for u in list.iter().filter(|u| !u.is_string()) {
                let (delay, every) = (number(u.get("delay")), number(u.get("every")));
                if let (true, Some(clip)) = (
                    truthy(delay) || truthy(every),
                    u.get("clip").and_then(Value::as_str),
                ) {
                    let kind = if truthy(every) {
                        Kind::Repeat
                    } else {
                        Kind::Use
                    };
                    out.insert(
                        clip.to_string(),
                        Playing {
                            delay,
                            every,
                            ..Playing::of(kind)
                        },
                    );
                }
            }
        }
        for clip in m
            .get("loops")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|l| l.values())
        {
            if let Some(clip) = clip.as_str() {
                out.insert(clip.to_string(), Playing::of(Kind::Loop));
            }
        }
        for (key, kind) in [
            ("running", Kind::Loop),
            ("idle", Kind::Idle),
            ("growth", Kind::Growth),
        ] {
            if let Some(clip) = name(m.get(key)) {
                out.insert(clip.to_string(), Playing::of(kind));
            }
        }
        let clock = m.get("clock");
        let at = number(clock.and_then(|c| c.get("at")));
        for (key, period) in [("hour", 720.0), ("minute", 60.0)] {
            if let Some(clip) = name(clock.and_then(|c| c.get(key))) {
                out.insert(
                    clip.to_string(),
                    Playing {
                        period: Some(period),
                        at,
                        ..Playing::of(Kind::Clock)
                    },
                );
            }
        }
        out
    }

    /// A clip as a bench shows it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Shown<'a> {
        pub name: &'a str,
        pub playing: Playing,
        pub clip: &'a ModelClip,
    }

    /// A model's clips as the entry says they play, in the file's order.
    pub fn shown_clips<'a>(
        clips: &'a [(String, ModelClip)],
        motions: Option<&Value>,
    ) -> Vec<Shown<'a>> {
        let of = kinds(motions);
        clips
            .iter()
            .map(|(name, clip)| Shown {
                name,
                playing: of.get(name).copied().unwrap_or(Playing::of(Kind::Use)),
                clip,
            })
            .collect()
    }

    /// Seconds one clip's turn takes.
    pub fn turn_length(c: &Shown) -> f64 {
        let d = c.clip.duration;
        let (delay, every) = (
            c.playing.delay.unwrap_or(0.0),
            c.playing.every.unwrap_or(0.0),
        );
        match c.playing.kind {
            Kind::Repeat => REST + delay + every + d.max(every),
            Kind::Loop => REST + d * 2f64.max((RUNNING / d.max(1e-3)).ceil()),
            Kind::Growth => GROWTH_TIMES.len() as f64 * STAGE,
            _ => REST + delay + d + HOLD + d,
        }
    }

    /// `Math.sign`.
    fn sign(x: f64) -> f64 {
        if x > 0.0 {
            1.0
        } else if x < 0.0 {
            -1.0
        } else {
            x
        }
    }

    /// How far into its clip a turn is at `t` seconds into it.
    pub fn clip_time(c: &Shown, t: f64) -> f64 {
        let d = c.clip.duration;
        let (delay, every) = (
            c.playing.delay.unwrap_or(0.0),
            c.playing.every.unwrap_or(0.0),
        );
        if c.playing.kind == Kind::Growth {
            let n = GROWTH_TIMES.len();
            let stage = ((t / STAGE).floor() as usize).min(n - 1);
            let from = GROWTH_TIMES[(stage + n - 1) % n] * d;
            let to = GROWTH_TIMES[stage] * d;
            return from + sign(to - from) * (to - from).abs().min(t - stage as f64 * STAGE);
        }
        if t < REST + delay {
            return 0.0;
        }
        let t = t - (REST + delay);
        match c.playing.kind {
            Kind::Repeat => {
                let r = t % every.max(d);
                if r < d { r } else { 0.0 }
            }
            Kind::Loop => {
                if d > 0.0 {
                    t % d
                } else {
                    0.0
                }
            }
            _ if t < d => t,
            _ if t < d + HOLD => d,
            _ => 0f64.max(2.0 * d + HOLD - t),
        }
    }

    fn takes_turn(c: &Shown) -> bool {
        c.playing.kind != Kind::Idle && c.playing.kind != Kind::Clock
    }

    /// Seconds every clip that takes a turn (not the ambient one or a clock's hands) takes, one after another.
    pub fn cycle_length(clips: &[Shown]) -> f64 {
        clips
            .iter()
            .filter(|c| takes_turn(c))
            .map(turn_length)
            .sum()
    }

    /// Where each clip is at a time into the bench (by clip name, in the order set), and the one taking its turn.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Times {
        pub at: Vec<(String, f64)>,
        pub turn: Option<String>,
    }

    impl Times {
        pub fn get(&self, name: &str) -> Option<f64> {
            self.at.iter().find(|(n, _)| n == name).map(|(_, t)| *t)
        }
    }

    /// Where each of `clips` is at `seconds` into the bench, and the one taking its turn: only `solo` if it is set;
    /// every clip held at `hold` seconds (at most its length) if that is set.
    pub fn times(clips: &[Shown], seconds: f64, solo: Option<&str>, hold: Option<f64>) -> Times {
        let mut at = Vec::new();
        let playing: Vec<&Shown> = clips
            .iter()
            .filter(|c| solo.is_none_or(|s| c.name == s))
            .collect();
        if let Some(hold) = hold {
            for c in &playing {
                at.push((c.name.to_string(), hold.min(c.clip.duration)));
            }
            let turn = if playing.len() == 1 {
                Some(playing[0].name.to_string())
            } else {
                None
            };
            return Times { at, turn };
        }
        for c in playing.iter().filter(|c| c.playing.kind == Kind::Idle) {
            let d = c.clip.duration;
            at.push((c.name.to_string(), if d > 0.0 { seconds % d } else { 0.0 }));
        }
        // An hour of the game's time a second.
        for c in playing.iter().filter(|c| c.playing.kind == Kind::Clock) {
            let (period, from) = (
                c.playing.period.unwrap_or(f64::NAN),
                c.playing.at.unwrap_or(0.0),
            );
            at.push((
                c.name.to_string(),
                ((((seconds * 60.0 - from) / period) % 1.0 + 1.0) % 1.0) * c.clip.duration,
            ));
        }
        let turns: Vec<Shown> = playing
            .iter()
            .filter(|c| takes_turn(c))
            .map(|c| **c)
            .collect();
        let cycle = cycle_length(&turns);
        let mut t = if cycle > 0.0 { seconds % cycle } else { 0.0 };
        for c in &turns {
            let length = turn_length(c);
            if t < length {
                at.push((c.name.to_string(), clip_time(c, t)));
                return Times {
                    at,
                    turn: Some(c.name.to_string()),
                };
            }
            t -= length;
        }
        Times { at, turn: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_clips::ClipTrack;
    use client_base::snapshot_layout::SimLayout;

    /// A clip of one part, `duration` seconds, its poses all at rest (only its time matters here).
    fn clip(duration: f64) -> ModelClip {
        let samples = (duration * 30.0).round() as usize + 1;
        let mut poses = vec![0.0f32; samples * 16];
        for k in 0..samples {
            for i in 0..4 {
                poses[k * 16 + i * 5] = 1.0;
            }
        }
        ModelClip {
            duration,
            tracks: vec![ClipTrack {
                part: 0.0,
                poses,
                depth: 0.0,
            }],
        }
    }

    struct NoHooks;
    impl MotionHooks for NoHooks {
        fn placement(&self, _: &MotionTarget) -> [f32; 16] {
            [0.0; 16]
        }
        fn write_moving(&mut self, _: &MotionTarget, _: Option<&mut Vec<usize>>) {}
        fn upload(&mut self, _: usize, _: bool) {}
    }

    /// A frame's snapshot and layout: game speed 1, no residents.
    fn frame() -> (Vec<f32>, SnapshotLayout) {
        let mut layout = SnapshotLayout {
            header_len: 3.0,
            sim_stride: 0.0,
            ..Default::default()
        };
        layout.header.minute = 0.0;
        layout.header.speed = 1.0;
        layout.header.sim_count = 2.0;
        (vec![600.0, 1.0, 0.0], layout)
    }

    fn update(m: &mut ObjectMotion<NoHooks>, now: f64) {
        let (curr, layout) = frame();
        m.update(&curr, &layout, now, &[], [0.0; 3]);
    }

    fn run(m: &mut ObjectMotion<NoHooks>, from: f64, to: f64) {
        let mut t = from;
        while t <= to {
            update(m, t);
            t += 50.0;
        }
    }

    fn target() -> MotionTarget {
        MotionTarget {
            matrices: 0,
            index: 0,
            moving: Some(MovingTarget {
                parts: vec![MovingPart {
                    meshes: vec![1],
                    matrices: 1,
                }],
                poses: rest_poses(1),
            }),
        }
    }

    fn motions(json: &str) -> Rc<Motions> {
        let entry: crate::model_entry::ModelEntryX = serde_json::from_str(&format!(
            r#"{{"type":"model","url":"x.glb","motions":{json}}}"#
        ))
        .unwrap();
        Rc::new(crate::model_entry::motions_of(Some(&entry)).unwrap())
    }

    fn object(id: f64, clips: Vec<(&str, f64)>, motions: Rc<Motions>) -> MovingObject {
        MovingObject {
            id,
            target: target(),
            motion: Rc::new(MotionParts {
                parts: vec![0],
                clips: clips
                    .into_iter()
                    .map(|(n, d)| (n.to_string(), clip(d)))
                    .collect(),
            }),
            motions,
            interactions: Rc::new(vec![]),
            open: false,
            stage: None,
            running: false,
            slot_of: None,
            lamp: false,
            burns: None,
            curtain: false,
        }
    }

    fn washer(running: bool) -> MovingObject {
        MovingObject {
            interactions: Rc::new(vec!["laundry".into(), "unload".into()]),
            running,
            ..object(
                7.0,
                vec![("drum_spin", 1.2), ("door_open", 1.0)],
                motions(r#"{"uses":{"laundry":["door_open"]},"running":"drum_spin"}"#),
            )
        }
    }

    fn placement(running: bool) -> ObjectPlacement {
        serde_json::from_str(&format!(
            r#"{{"id":7,"def":"laundryWasher","x":0,"z":0,"rot":0,"w":1,"d":1,"quality":0,"sellValue":0,"running":{running}}}"#
        ))
        .unwrap()
    }

    fn clip_info(m: &ObjectMotion<NoHooks>, id: f64, name: &str) -> Option<ObjectClipInfo> {
        m.clips_of(id)?
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| c)
    }

    // objectMotion.test.ts: a machine running on its own.
    #[test]
    fn turns_its_drum_with_nobody_at_it_and_stops_at_rest_once_done() {
        let mut motion = ObjectMotion::new(NoHooks);
        motion.set(vec![washer(false)]);
        update(&mut motion, 1000.0);
        assert!(motion.clips_of(7.0).is_none());

        // Loaded: it runs, round after round.
        motion.patch(&[placement(true)]);
        let mut times = Vec::new();
        let mut t = 1050.0;
        while t <= 3000.0 {
            update(&mut motion, t);
            times.push(clip_info(&motion, 7.0, "drum_spin").map_or(-1.0, |c| c.time));
            t += 50.0;
        }
        assert_eq!(
            clip_info(&motion, 7.0, "drum_spin").unwrap().kind,
            Kind::Loop
        );
        assert!(times.iter().all(|&t| (0.0..1.2).contains(&t)));
        assert!(times.windows(2).any(|w| w[1] < w[0])); // came round again

        // Done: the drum finishes its round and rests; the door never moved.
        motion.patch(&[placement(false)]);
        run(&mut motion, 3050.0, 5000.0);
        assert!(clip_info(&motion, 7.0, "drum_spin").is_none());
        assert!(clip_info(&motion, 7.0, "door_open").is_none());
    }

    #[test]
    fn a_world_built_while_it_runs_shows_it_running() {
        let mut motion = ObjectMotion::new(NoHooks);
        motion.set(vec![washer(true)]);
        update(&mut motion, 1000.0);
        update(&mut motion, 1100.0);
        assert_eq!(
            clip_info(&motion, 7.0, "drum_spin").unwrap().kind,
            Kind::Loop
        );
    }

    fn curtains(id: f64, curtain: bool) -> MovingObject {
        MovingObject {
            curtain,
            ..object(id, vec![("close", 1.0)], motions(r#"{"night":"close"}"#))
        }
    }

    fn shown(m: &ObjectMotion<NoHooks>, id: f64) -> f64 {
        clip_info(m, id, "close").map_or(0.0, |c| c.time)
    }

    // objectMotion.test.ts: curtains drawn as the simulation has them (sim-core `curtains.rs`).
    #[test]
    fn drawn_while_shut_whatever_the_hour_a_night_clip_of_anything_else_keeps_to_the_clock() {
        let mut motion = ObjectMotion::new(NoHooks);
        motion.set_lamps(1.0); // (night)
        motion.set_curtains_shut([2.0]);
        motion.set(vec![
            curtains(1.0, true),
            curtains(2.0, true),
            curtains(3.0, false),
        ]);
        run(&mut motion, 1000.0, 3000.0);
        assert_eq!(shown(&motion, 1.0), 0.0); // open at night: the player opened them
        assert_eq!(shown(&motion, 2.0), 1.0); // drawn
        assert_eq!(shown(&motion, 3.0), 1.0); // a coop's hatch: shut at night

        // Day: the drawn ones stay drawn; opened, they play open.
        motion.set_lamps(0.0);
        run(&mut motion, 3050.0, 5000.0);
        assert_eq!(shown(&motion, 2.0), 1.0);
        assert_eq!(shown(&motion, 3.0), 0.0);
        motion.set_curtains_shut([]);
        update(&mut motion, 5050.0);
        let opening = shown(&motion, 2.0);
        assert!(opening > 0.0 && opening < 1.0);
        run(&mut motion, 5100.0, 7000.0);
        assert_eq!(shown(&motion, 2.0), 0.0);
    }

    #[test]
    fn the_first_word_of_them_shows_them_as_they_are_without_playing() {
        let mut motion = ObjectMotion::new(NoHooks);
        motion.set(vec![curtains(1.0, true)]);
        update(&mut motion, 1000.0);
        motion.set_curtains_shut([1.0]);
        update(&mut motion, 1050.0);
        assert_eq!(shown(&motion, 1.0), 1.0);
    }

    /// The game at `minute`, one resident (id 5 at 0.5, 0.5) using object `object` with animation tag 0.
    fn using(object: f32, minute: f32) -> (Vec<f32>, SnapshotLayout) {
        let mut layout = SnapshotLayout {
            header_len: 3.0,
            sim_stride: 5.0,
            ..Default::default()
        };
        layout.header.minute = 0.0;
        layout.header.speed = 1.0;
        layout.header.sim_count = 2.0;
        layout.sim = SimLayout {
            id: 0.0,
            x: 1.0,
            z: 2.0,
            object: 3.0,
            action: 4.0,
            ..SimLayout::default()
        };
        (vec![minute, 1.0, 1.0, 5.0, 0.5, 0.5, object, 0.0], layout)
    }

    // Beyond the TS's cases (goldens from the TS, `bun -e`, S-02's notes): a use opens its clip, holds it for `hold`,
    // closes; a clock shows the game's time.
    #[test]
    fn a_use_opens_holds_and_closes_and_clocks_show_the_time() {
        let mut motion = ObjectMotion::new(NoHooks);
        let fridge = object(
            4.0,
            vec![("door", 0.5)],
            motions(r#"{"uses":{"fetch":[{"clip":"door","hold":1}]}}"#),
        );
        let clock = object(
            9.0,
            vec![("h", 2.0), ("m", 2.0)],
            motions(r#"{"clock":{"hour":"h","minute":"m"}}"#),
        );
        motion.set(vec![fridge, clock]);
        let tags = vec!["fetch".to_string()];
        let mut times = Vec::new();
        let mut t = 1000.0;
        while t <= 3000.0 {
            let (curr, layout) = using(4.0, 90.0);
            motion.update(&curr, &layout, t, &tags, [0.0; 3]);
            times.push(clip_info(&motion, 4.0, "door").map_or(-1.0, |c| c.time));
            t += 50.0;
        }
        assert_eq!(times, GOLDEN_DOOR.to_vec());
        // 01:30: the hour hand an eighth round (90 / 720), the minute hand half round.
        assert_eq!(clip_info(&motion, 9.0, "h").unwrap().time, 0.25);
        assert_eq!(clip_info(&motion, 9.0, "m").unwrap().time, 1.0);
    }

    /// Measure (`cargo test -p client-scene --release -- --ignored update_cost --nocapture`): 94 ambient things near
    /// the camera, the inventory's lot, posed and written each frame into `objects::ObjectBuffers`.
    #[test]
    #[ignore]
    fn update_cost() {
        let mut motion = ObjectMotion::new(crate::objects::ObjectBuffers::default());
        let fans: Vec<MovingObject> = (0..94)
            .map(|i| {
                let body = motion.hooks.add(vec![0.0; 16]);
                let part = motion.hooks.add(vec![0.0; 16]);
                let mut o = object(i as f64, vec![("spin", 2.0)], motions(r#"{"idle":"spin"}"#));
                o.target = MotionTarget {
                    matrices: body,
                    index: 0,
                    moving: Some(MovingTarget {
                        parts: vec![MovingPart {
                            meshes: vec![part],
                            matrices: part,
                        }],
                        poses: rest_poses(1),
                    }),
                };
                o
            })
            .collect();
        motion.set_ambient_range(60.0);
        motion.set(fans);
        let (curr, layout) = frame();
        let frames = 10_000;
        let start = std::time::Instant::now();
        for f in 0..frames {
            motion.update(&curr, &layout, 1000.0 + f as f64 * 16.0, &[], [0.0; 3]);
            motion.hooks.take_uploads();
        }
        let per = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("94 ambient things: {per:.4} ms a frame");
    }

    /// The door's time each frame, from the TS (`ObjectMotion` on the same frames).
    #[rustfmt::skip]
    const GOLDEN_DOOR: [f64; 41] = [0.0, 0.05, 0.1, 0.15000000000000002, 0.2, 0.25, 0.3, 0.35, 0.39999999999999997, 0.44999999999999996, 0.49999999999999994, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.45, 0.4, 0.35000000000000003, 0.30000000000000004, 0.25000000000000006, 0.20000000000000007, 0.15000000000000008, 0.10000000000000007, 0.05000000000000007, 6.938893903907228e-17, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

    mod clip_bench {
        use super::super::bench::*;
        use crate::model_clips::ModelClip;
        use serde_json::json;

        fn clip(duration: f64) -> ModelClip {
            ModelClip {
                duration,
                tracks: vec![],
            }
        }
        /// `toBeCloseTo`: within 0.005.
        fn close(a: f64, b: f64) -> bool {
            (a - b).abs() < 0.005
        }

        // clipBench.test.ts
        #[test]
        fn reads_loops_the_ambient_clip_growth_clock_hands_and_a_use_that_repeats() {
            let m = json!({
                "uses": { "use": [{ "clip": "water", "every": 2 }, "door"], "wait": { "clip": "lid", "delay": 0.5 } },
                "loops": { "run": "belt" },
                "idle": "sway",
                "growth": "grow",
                "clock": { "hour": "hour", "minute": "minute", "at": 30 },
            });
            let of = kinds(Some(&m));
            let p = |kind, delay, every, period, at| Playing {
                kind,
                delay,
                every,
                period,
                at,
            };
            assert_eq!(
                of.get("water"),
                Some(&p(Kind::Repeat, None, Some(2.0), None, None))
            );
            assert_eq!(
                of.get("lid"),
                Some(&p(Kind::Use, Some(0.5), None, None, None))
            );
            assert_eq!(of.get("door"), None);
            assert_eq!(of["belt"].kind, Kind::Loop);
            assert_eq!(of["sway"].kind, Kind::Idle);
            assert_eq!(of["grow"].kind, Kind::Growth);
            assert_eq!(
                of.get("hour"),
                Some(&p(Kind::Clock, None, None, Some(720.0), Some(30.0)))
            );
            assert_eq!(
                of.get("minute"),
                Some(&p(Kind::Clock, None, None, Some(60.0), Some(30.0)))
            );
        }

        #[test]
        fn a_clip_the_entry_names_nowhere_plays_as_a_use() {
            let clips = vec![("door".to_string(), clip(1.0))];
            let shown = shown_clips(&clips, None);
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].name, "door");
            assert_eq!(shown[0].playing.kind, Kind::Use);
            assert_eq!(shown[0].playing.delay, None);
        }

        #[test]
        fn rests_opens_holds_open_and_closes() {
            let clips = vec![("door".to_string(), clip(1.0))];
            let door = shown_clips(&clips, None)[0];
            assert!(close(turn_length(&door), REST + 1.0 + HOLD + 1.0));
            assert_eq!(clip_time(&door, REST / 2.0), 0.0);
            assert!(close(clip_time(&door, REST + 0.5), 0.5));
            assert_eq!(clip_time(&door, REST + 1.0 + HOLD / 2.0), 1.0);
            assert!(close(clip_time(&door, REST + 1.0 + HOLD + 0.25), 0.75));
            assert_eq!(clip_time(&door, turn_length(&door)), 0.0);
        }

        #[test]
        fn held_at_a_time_every_clip_stops_there_no_further_than_its_end() {
            let clips = vec![
                ("door".to_string(), clip(1.0)),
                ("lid".to_string(), clip(0.4)),
            ];
            let shown = shown_clips(&clips, None);
            let t = times(&shown, 123.0, None, Some(0.6));
            assert_eq!(t.get("door"), Some(0.6));
            assert_eq!(t.get("lid"), Some(0.4));
            assert_eq!(t.turn, None);
            assert_eq!(
                times(&shown, 123.0, Some("lid"), Some(0.6)).turn.as_deref(),
                Some("lid")
            );
        }

        #[test]
        fn clips_take_their_turns_one_after_another_the_ambient_one_plays_throughout() {
            let clips = vec![
                ("door".to_string(), clip(1.0)),
                ("belt".to_string(), clip(0.5)),
                ("sway".to_string(), clip(2.0)),
            ];
            let m = json!({ "loops": { "run": "belt" }, "idle": "sway" });
            let shown = shown_clips(&clips, Some(&m));
            let cycle = cycle_length(&shown);
            assert!(close(
                cycle,
                turn_length(&shown[0]) + turn_length(&shown[1])
            ));
            let early = times(&shown, REST + 0.5, None, None);
            assert_eq!(early.turn.as_deref(), Some("door"));
            assert!(close(early.get("door").unwrap(), 0.5));
            assert!(close(early.get("sway").unwrap(), (REST + 0.5) % 2.0));
            assert_eq!(early.get("belt"), None);
            let later = times(&shown, turn_length(&shown[0]) + REST + 0.7, None, None);
            assert_eq!(later.turn.as_deref(), Some("belt"));
            assert!(close(later.get("belt").unwrap(), 0.2));
            // Solo: only that clip, the others (even the ambient one) still.
            let solo = times(&shown, REST + 0.5, Some("belt"), None);
            assert_eq!(
                solo.at.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
                vec!["belt"]
            );
        }
    }
}
