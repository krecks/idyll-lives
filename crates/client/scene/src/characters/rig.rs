//! A resident's animation state (`SimRig`, one per resident row) and its clip players, with the small helpers the
//! residents' code shares: a port of characters/rig.ts (S-03). The constructor (`SimRig::new`) is the initial record
//! `residents.ts` `build` makes.
//! Holds code ported from Babylon.js 9.30 (Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and
//! notice are in crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt).

use super::actions::StepIn;
use super::data::{BodyData, Clip};
use super::expressions::StageDirection;
use super::face::{Face, neutral};
use super::outfit::{OutfitParams, Wear};
use super::pose::Placement;
use super::seats::{LIE_BACK, LIE_CENTRE, PlacedObject, Sling};
use super::stride::{Stride, new_stride};
use crate::char_socials::EMBRACE;
use client_base::noise::{clamp, lerp, smooth};
use client_media::visemes::VisemeTrack;
use std::collections::HashMap;
use std::rc::Rc;

/// Rows in the pose texture: the town's residents, then its vendors and shopkeepers, as many as the snapshot layout
/// holds (`maxSims` + `maxStaff`: 768 + 256). Kept with the layout (`client_base::snapshot_layout`), which refuses one
/// that would not fit.
pub const MAX_CHARACTERS: usize = client_base::snapshot_layout::MAX_CHARACTERS as usize;

/// A Sim's pose (`sim.pose`) as an integer: standing, sitting, lying.
pub const POSE_STAND: i32 = 0;
pub const POSE_SIT: i32 = 1;
pub const POSE_LIE: i32 = 2;

/// How far the feet reach past the slot centre for a lying Sim: babies (much smaller) lie centred in the crib, on the mattress.
pub fn lie_centre(rig: &SimRig) -> f64 {
    // (A smaller body than its family's base body, a child's, lies with its head where a grown-up's would be, on the pillow.)
    (if rig.body.stage == "baby" {
        rig.body.height * 0.5
    } else {
        LIE_CENTRE - (rig.body.height / rig.size) * (1.0 - rig.size)
    }) * rig.scale
}
/// Their back's height above the feet line.
pub fn lie_back(rig: &SimRig) -> f64 {
    (if rig.body.stage == "baby" {
        LIE_BACK * 0.45
    } else {
        LIE_BACK * rig.size
    }) * rig.scale
}
/// How far in front of its middle a body's chest stands out (m, `EMBRACE`).
pub fn chest_depth(rig: &SimRig) -> f64 {
    EMBRACE.chest * rig.body.height * rig.scale * rig.build
}
/// How far (m) each of two stepping in to hug or kiss steps (`EMBRACE`), from the distance between them: until their
/// chests meet (`gap` m apart).
pub fn embrace_step(rig: &SimRig, partner: Option<&SimRig>, gap: f64) -> f64 {
    let Some(p) = partner else { return 0.0 };
    let d = (p.x - rig.x).hypot(p.z - rig.z);
    clamp(
        (d - chest_depth(rig) - chest_depth(p) - gap) / 2.0,
        0.0,
        EMBRACE.most,
    )
}
/// How far (m) the other's shoulders are below a hugger's (0 when level or higher, `EMBRACE`).
pub fn shoulder_drop(rig: &SimRig, partner: Option<&SimRig>) -> f64 {
    let Some(p) = partner else { return 0.0 };
    0f64.max((rig.body.height * rig.scale - p.body.height * p.scale) * EMBRACE.shoulder)
}

/// A place on the floor and a facing (world, the Sim's convention: `yaw` 0 faces +z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// The pose a player holds instead of sampling its clip (`freeze_player`).
#[derive(Clone, Debug)]
pub struct Frozen {
    pub q: Vec<f32>,
    pub p: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub clip: Option<Rc<Clip>>,
    pub key: String,
    pub time: f64,
    pub rate: f64,
    /// Play non-looping clips in a loop (object use).
    pub repeat: bool,
    /// Root placement relative to the Sim: height, forward offset, pitch (lying).
    pub root_y: f64,
    pub root_fwd: f64,
    pub root_pitch: f64,
    /// Placed in this frame (world: a point on the floor and a facing) instead of at the Sim: the bunk's ladder (`BUNK_LADDER`).
    pub frame: Option<Frame>,
    /// The pose it holds instead of sampling its clip (`freeze_player`): where a fade had got to when another clip cut it
    /// short. A fading-out player that stands still is what keeps an interrupted fade from jumping.
    pub frozen: Option<Frozen>,
}

pub fn player() -> Player {
    Player {
        clip: None,
        key: String::new(),
        time: 0.0,
        rate: 1.0,
        repeat: false,
        root_y: 0.0,
        root_fwd: 0.0,
        root_pitch: 0.0,
        frame: None,
        frozen: None,
    }
}

/// `to` takes `from`'s clip and root and drops the pose it held: it samples its clip again.
pub fn copy_player(from: &Player, to: &mut Player) {
    to.clip = from.clip.clone();
    // (Into the key's own room: no allocation once it has some.)
    to.key.clone_from(&from.key);
    to.time = from.time;
    to.rate = from.rate;
    to.repeat = from.repeat;
    to.root_y = from.root_y;
    to.root_fwd = from.root_fwd;
    to.root_pitch = from.root_pitch;
    to.frame = from.frame;
    to.frozen = None;
}
/// `to` stops sampling its clip and holds `q` / `p`, a pose the blend had reached, until it is copied into again.
pub fn freeze_player(to: &mut Player, q: &[f32], p: &[f32]) {
    to.frozen = Some(Frozen {
        q: q.to_vec(),
        p: p.to_vec(),
    });
}

/// Seconds floats a rig keeps for its bearing: the six of `Bearing`, then the weights of the posture, the arms and the head.
pub const BEARING_FLOATS: usize = 9;

#[derive(Clone)]
pub struct SimRig {
    pub id: i32,
    /// Who the row holds, in what body (see `build`: a rebuild keeps the rig only for the same).
    pub who: String,
    /// Height of the floor under them (upper storeys, part way up the stairs).
    pub floor_y: f64,
    pub body: Rc<BodyData>,
    pub scale: f64,
    /// Head size relative to the body (children's heads are bigger).
    pub head: f64,
    /// Its body's height as a share of its family's base body's (a child's body shaped for its stage: under 1).
    pub size: f64,
    /// How much they stoop (elders), 0..1.
    pub stoop: f64,
    /// Build (girth across the torso and limbs; 1 = as modelled).
    pub build: f64,
    pub seed: f64,
    pub visible: bool,
    /// Displayed position / yaw (smoothed).
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub speed: f64,
    pub last_pose: i32,
    /// Seconds in the current activity (for idle variations / sequences).
    pub act_time: f64,
    pub seq: i32,
    pub use_key: String,
    pub use_seq: Option<Vec<String>>,
    /// Current action tag ('' = none / unknown) and whether it came from the snapshot.
    pub tag: String,
    /// Def of the object in use ('' = none), for activity layers that depend on it, and the object.
    pub use_def: String,
    pub use_obj: Option<Rc<PlacedObject>>,
    /// The snapshot's id of the object in use (-1: none).
    pub use_id: i32,
    /// Lying in a hammock's sling (`inSling`), or None; the upper body's rise in it (rad).
    pub sling: Option<Sling>,
    pub sling_lift: f64,
    /// Sat against a tree in its shade (`Seat.shade`): the way they face, chosen as they sit down (NaN: not yet).
    pub shade_yaw: f64,
    /// Sitting (or last sat) on the floor (`floorSit`: `Floor`, `Ground`; '' on a seat): its own clips.
    pub floor_sat: String,
    /// Seated, the legs' turns that put the feet on the floor (`seatLegs`, `benchLegs`: each thigh's, calf's and foot's
    /// about x and the thigh's out to the side, left then right), faded out standing up.
    pub seat_turn: [f32; 8],
    pub tag_known: bool,
    pub cur: Player,
    pub prev: Player,
    /// Weight of `cur` (1 = fully faded in).
    pub w: f64,
    pub fade_rate: f64,
    /// Its feet over a start or a stop of a walk (`stride`): how the legs take part in the fade.
    pub stride: Stride,
    /// How far up (m) the walk's hip roll puts the body this frame, the standing leg's foot on the floor (`procedural`).
    pub hip_lift: f64,
    /// Upper-body layer (eating while seated, hugging).
    pub upper: Player,
    /// The upper clip `upper` is fading in from, and how far (`upper_w` is the layer's own weight).
    pub upper_prev: Player,
    pub upper_fade: f64,
    pub upper_w: f64,
    pub upper_target: f64,
    pub look_yaw: f64,
    pub look_pitch: f64,
    /// Extra forward step towards a partner (hugs, kisses); slid forward in a seat to put the feet up (`feet`).
    pub approach: f64,
    /// A step to the side (m, to the right of its facing) as it works at a station's tool (`stationReach`).
    pub aside: f64,
    /// Feet up on a footstool this frame (`footstoolFor`, `feetUp`): whether, and where the ankles go (m: height,
    /// forward of and to the right of the Sim's place) and how far forward the Sim slides in the seat for it.
    pub feet_up: bool,
    pub feet: [f32; 4],
    /// Body language (`body_language::bearing`): the bearing it has eased to, and how free the body is for it.
    pub bearing: [f32; BEARING_FLOATS],
    /// Turning on the spot (`turns`): the turn clip playing ('' none), its size (deg), the yaw it started from and the
    /// turn it makes (rad), and whether `choose` has started its clip.
    pub turn_key: String,
    pub turn_deg: i32,
    pub turn_from: f64,
    pub turn_by: f64,
    pub turn_started: bool,
    /// A cuddle (`CUDDLE`): seconds since it began (-1: not cuddling) and since laying the baby back down began (-1: not
    /// yet), game minutes so far, the pace of picking up / putting back, and the baby's row (-1: none).
    pub cuddle_t: f64,
    pub cuddle_out: f64,
    pub cuddle_min: f64,
    pub cuddle_rate: f64,
    pub cuddle_baby: i32,
    /// Its poses' weights (0..1): reaching into the crib, holding the baby; and how far the baby is out of the crib, in the arms.
    pub reach_w: f64,
    pub hold_w: f64,
    pub lift_w: f64,
    /// Feeding the baby from a bottle (what the use holds, `prop_item`): the right hand off their legs, the bottle at their mouth.
    pub feeding: bool,
    /// What they eat (content `items` id, '' none: the snapshot's `plate`): with cutlery, the bite is `eatFork`.
    pub plate: String,
    /// Where the feet step in towards the crib (m, along the facing).
    pub cuddle_step: f64,
    /// Carrying a baby (`CARRY`): seconds of lifting them out (-1: not carrying) and of putting them in (-1: not yet), at `carry_rate`.
    pub carry_t: f64,
    pub put_t: f64,
    pub carry_rate: f64,
    /// Changing the baby (`CHANGE`): as the cuddle's `cuddle_t`, `cuddle_out`, `cuddle_min`, `cuddle_rate`.
    pub change_t: f64,
    pub change_out: f64,
    pub change_min: f64,
    pub change_rate: f64,
    /// Where they turn to while lifting a baby out of the crib (NaN: as the sim faces them).
    pub face_x: f64,
    pub face_z: f64,
    /// Its clothes for each `Wear` (None: a ghost), and the ones written to its row (None: none yet).
    pub outfits: Option<HashMap<Wear, OutfitParams>>,
    pub worn: Option<OutfitParams>,
    /// Finger openness (see HANDS), smoothed.
    pub hands: f64,
    /// Seconds in the current step of a use sequence.
    pub step_time: f64,
    /// Emotion code (index + 1 into the content's emotions; 0 = none).
    pub emotion: i32,
    /// The social they're in (content `socials` id; '' when none or unknown), for its gestures (`GESTURES`).
    pub social_id: String,
    /// Bed while lying (for the blanket) and how far the blanket is pulled up (0..1).
    pub bed: Option<Rc<PlacedObject>>,
    pub bed_h: f64,
    /// How far forward of the slot it lies (`BEDS` `fwd`).
    pub bed_fwd: f64,
    /// Lying (or last lain) in the upper bunk (`BUNKS`): up and down its ladder (`BUNK_LADDER`).
    pub upper_bunk: bool,
    /// Where the newest snapshot has them (the drawn place, `x` and `z`, eases there): which bunk they are given.
    pub tx: f64,
    pub tz: f64,
    /// Lying along a bed lain on across (`BEDS` `across`), in its middle, from whichever slot.
    pub lie_across: bool,
    /// Getting out of bed: sim-core puts the Sim on the tile in front at once; the lying body (fading out) and the
    /// blanket stay where it lay (`lie_x`, `lie_z`: its slot, kept while lying) and the Sim stands up from the foot of the bed.
    pub from_bed: bool,
    pub lie_x: f64,
    pub lie_z: f64,
    /// Getting out of bed: the root the lying body fading out had there (forward of `lie_x`, `lie_z`).
    pub lie_fwd: f64,
    /// The way they lay (kept while lying), for turning out of bed to the side sim-core turned them (`outOfBed`).
    pub lie_yaw: f64,
    /// Getting into bed from its side: the way they sit on its edge first, facing out (NaN: from its foot, as
    /// `LIE_ENTRY`), and how far out from the slot the hips sit (m).
    pub side_yaw: f64,
    pub side_out: f64,
    /// Where they stood just before sitting or lying down (world), to tell the side they came from.
    pub from_x: f64,
    pub from_z: f64,
    /// Getting up from a seat: sim-core puts the Sim on the tile they came from at once; they rise where the seat is
    /// (`rise_x`, `rise_z`: the seated root as last drawn) and step to the tile while rising (`rising`).
    pub rising: bool,
    pub rise_x: f64,
    pub rise_z: f64,
    /// How far along that step the rise had got (0..1): one cut short goes the rest of the way after it, not in a frame.
    pub rise_k: f64,
    /// Far off, the time (s) since last posed in full (`Characters.update`: posed every few frames, carried along between).
    pub lag: f64,
    /// Rising off a built-in chair to a tile behind it: the corner beside the chair the step goes round (NaN: straight).
    pub rise_via_x: f64,
    pub rise_via_z: f64,
    /// Walking in (`WALK_IN`): sim-core moves a standing resident onto a seat, into a shower or up to the place it
    /// stands them at in one step; drawn, they walk there from where they were (`walk_x`, `walk_z`; round the corner
    /// `via_x`, `via_z` beside a built-in chair, NaN without), after `walk_wait` s standing (a shower's door opening),
    /// then turn to the way sim-core faces them (`walk_yaw`). `walk_t`: the seconds since it began (-1: not walking);
    /// `walk_s`: the metres walked of the way, `walk_l` its length when last drawn, `walk_ex`, `walk_ez` its end and
    /// `walk_px`, `walk_pz` where they were last drawn; `walk_turn`: the seconds turned there; `walk_down`: sitting
    /// down still to come once there.
    pub walk_t: f64,
    pub walk_s: f64,
    pub walk_l: f64,
    pub walk_x: f64,
    pub walk_z: f64,
    pub via_x: f64,
    pub via_z: f64,
    pub walk_ex: f64,
    pub walk_ez: f64,
    pub walk_px: f64,
    pub walk_pz: f64,
    pub walk_wait: f64,
    pub walk_yaw: f64,
    pub walk_turn: f64,
    pub walk_down: bool,
    /// Out of the shower in the towel (`wearFor`): the seconds since the use in it ended (-1: not), the towel kept while
    /// they step out (`walk_t`) and `TOWEL_OUT` s more without a step.
    pub toweled: f64,
    /// The shower they were last under (`toweled`), for its door as they step out (`startWalk`).
    pub shower: Option<Rc<PlacedObject>>,
    /// A hand out to the handle of the door or gate they're going through this frame, 0..1 (the renderer's `doorHand`:
    /// the leaf's swing is timed to it). 0 for anyone not walking.
    pub door_hand: f64,
    pub sit_x: f64,
    pub sit_z: f64,
    /// Using a thing from inside or up against it (`STEP_IN`): which and how (None: not), the seconds since the use
    /// began, and where they were last drawn (world); stepping back out to the tile in front after: the seconds since
    /// the use ended (-1: not stepping out).
    pub inside: Option<&'static StepIn>,
    pub in_t: f64,
    pub in_x: f64,
    pub in_y: f64,
    pub in_z: f64,
    /// Its lane (`lanes`), the way they face it (`stepFacing`), and the step in's sideways part to it (world).
    pub in_lane: f64,
    pub in_facing: f64,
    pub in_dx: f64,
    pub in_dz: f64,
    pub out_t: f64,
    /// Seconds after the use before stepping out (the entry's `out`).
    pub out_wait: f64,
    /// Over a rim on the way (`StepIn.over`): where it is (a share of the way out), how high, and the way's length
    /// (m); [0, 0, 1]: none.
    pub in_over: [f32; 3],
    /// Pulled up to a table (`TUCK`): how far the chair is in now (m), and which seat (-1: none).
    pub tuck: f64,
    pub tuck_seat: i32,
    /// The top still further off than the desk-hands clip reaches, pulled in as far as it goes (`sitHandsFar`).
    pub tuck_far: bool,
    /// The top lower over the seat than the desk-hands clip's hands (`LOW_TOP`, `sitHandsLow`): a kids' chair at a coffee table.
    pub tuck_low: bool,
    pub cover: f64,
    /// Current (smoothed) facial expression.
    pub face: Face,
    /// Blink: start time of the current blink and when the next one starts (s).
    pub blink_at: f64,
    pub next_blink: f64,
    /// Eye gaze (rad, head-relative, smoothed) and the current gaze target (0 none, 1 partner, 2 camera, 3 glance).
    pub eye_yaw: f64,
    pub eye_pitch: f64,
    pub gaze_mode: i32,
    pub gaze_until: f64,
    pub glance_yaw: f64,
    pub glance_pitch: f64,
    /// In a group conversation, someone listening in they glance at while speaking (head and eyes), instead of the one
    /// they talk with: the row's id.
    pub audience: Option<i32>,
    /// Stage directions for this frame (None in game).
    pub dir: Option<Rc<StageDirection>>,
    /// Resting-face warmth from mood (0..1).
    pub warmth: f64,
    /// Relaxed stance weight of the arms (smoothed 0..1).
    pub relax_arms: f64,
    /// Wears a skirt (the hands hang clear of it).
    pub skirt: bool,
    /// The face's morph weights (one per expression channel), settling towards the expression.
    pub face_state: Vec<f32>,
    /// What the resident's own face moves and sizes of its eyeballs (`identity::write_identity`; `pose::Placement.eyes`).
    pub eyes: [f32; 4],
    /// Face asymmetry: left / right side scales (~0.9..1.1, from the seed).
    pub face_l: f64,
    pub face_r: f64,
    /// Voice line being spoken (lip sync): its visemes, start (s, `performance.now` clock) and segment.
    pub speech: Option<VisemeTrack>,
    pub speech_start: f64,
    pub speech_seg: i32,
}

impl SimRig {
    /// The record `residents.ts` `build` makes for a new row (`expressions`: the morph set's expression channels, 0 without one).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: i32,
        who: String,
        body: Rc<BodyData>,
        scale: f64,
        head: f64,
        stoop: f64,
        build: f64,
        size: f64,
        expressions: usize,
    ) -> SimRig {
        use super::actions::HANDS;
        use client_base::noise::hash_int;
        let fid = f64::from(id);
        SimRig {
            id,
            who,
            floor_y: 0.0,
            body,
            scale,
            head,
            stoop,
            build,
            size,
            seed: hash_int(fid + 17.0),
            visible: false,
            x: 0.0,
            z: 0.0,
            yaw: 0.0,
            speed: 0.0,
            last_pose: -1,
            act_time: 0.0,
            seq: 0,
            use_key: String::new(),
            use_seq: None,
            tag: String::new(),
            use_def: String::new(),
            use_obj: None,
            use_id: -1,
            sling: None,
            sling_lift: 0.0,
            shade_yaw: f64::NAN,
            floor_sat: String::new(),
            seat_turn: [0.0; 8],
            tag_known: false,
            cur: player(),
            prev: player(),
            w: 1.0,
            fade_rate: 4.0,
            stride: new_stride(),
            hip_lift: 0.0,
            upper: player(),
            upper_prev: player(),
            upper_fade: 1.0,
            upper_w: 0.0,
            upper_target: 0.0,
            look_yaw: 0.0,
            look_pitch: 0.0,
            approach: 0.0,
            aside: 0.0,
            feet_up: false,
            feet: [0.0; 4],
            bearing: [0.0; BEARING_FLOATS],
            turn_key: String::new(),
            turn_deg: 0,
            turn_from: 0.0,
            turn_by: 0.0,
            turn_started: false,
            cuddle_t: -1.0,
            cuddle_out: -1.0,
            cuddle_min: 0.0,
            cuddle_rate: 1.0,
            cuddle_baby: -1,
            reach_w: 0.0,
            hold_w: 0.0,
            feeding: false,
            plate: String::new(),
            lift_w: 0.0,
            cuddle_step: 0.0,
            carry_t: -1.0,
            put_t: -1.0,
            carry_rate: 1.0,
            change_t: -1.0,
            change_out: -1.0,
            change_min: 0.0,
            change_rate: 1.0,
            face_x: f64::NAN,
            face_z: f64::NAN,
            outfits: None,
            worn: None,
            hands: HANDS.relaxed,
            step_time: 0.0,
            emotion: 0,
            social_id: String::new(),
            bed: None,
            bed_h: 0.0,
            bed_fwd: 0.0,
            upper_bunk: false,
            tx: 0.0,
            tz: 0.0,
            lie_across: false,
            from_bed: false,
            lie_x: 0.0,
            lie_z: 0.0,
            lie_fwd: 0.0,
            lie_yaw: 0.0,
            side_yaw: f64::NAN,
            side_out: 0.0,
            from_x: 0.0,
            from_z: 0.0,
            rising: false,
            rise_x: 0.0,
            rise_z: 0.0,
            rise_k: 1.0,
            lag: 0.0,
            rise_via_x: f64::NAN,
            rise_via_z: f64::NAN,
            walk_t: -1.0,
            walk_s: 0.0,
            walk_l: f64::INFINITY,
            walk_x: 0.0,
            walk_z: 0.0,
            via_x: f64::NAN,
            via_z: f64::NAN,
            walk_ex: 0.0,
            walk_ez: 0.0,
            walk_px: 0.0,
            walk_pz: 0.0,
            walk_wait: 0.0,
            walk_yaw: 0.0,
            walk_turn: 0.0,
            walk_down: false,
            toweled: -1.0,
            shower: None,
            door_hand: 0.0,
            sit_x: 0.0,
            sit_z: 0.0,
            inside: None,
            in_t: 0.0,
            in_x: 0.0,
            in_y: 0.0,
            in_z: 0.0,
            in_lane: 0.0,
            in_facing: 0.0,
            in_dx: 0.0,
            in_dz: 0.0,
            out_t: -1.0,
            out_wait: 0.0,
            in_over: [0.0, 0.0, 1.0],
            tuck: 0.0,
            tuck_seat: -1,
            tuck_far: false,
            tuck_low: false,
            cover: 0.0,
            face: neutral(),
            blink_at: -1.0,
            next_blink: 0.0,
            eye_yaw: 0.0,
            eye_pitch: 0.0,
            gaze_mode: 0,
            gaze_until: 0.0,
            glance_yaw: 0.0,
            glance_pitch: 0.0,
            audience: None,
            dir: None,
            warmth: 1.0,
            relax_arms: 0.0,
            skirt: false,
            face_state: vec![0.0; expressions],
            eyes: [0.0; 4],
            face_l: 1.0 + (hash_int(fid * 7.0 + 3.0) - 0.5) * 0.2,
            face_r: 1.0 + (hash_int(fid * 7.0 + 5.0) - 0.5) * 0.2,
            speech: None,
            speech_start: 0.0,
            speech_seg: 0,
        }
    }
}

/// Advances player `p` by `dt` seconds.
pub fn advance(p: &mut Player, dt: f64) {
    let Some(clip) = &p.clip else { return };
    if p.frozen.is_some() {
        return;
    }
    p.time += dt * p.rate;
    if clip.looped && p.time > clip.duration * 64.0 {
        p.time %= clip.duration;
    }
}
/// Head-top marker (speech bubbles, the selection marker, the creator's framing) above the crown (m, body scale).
pub const HEAD_MARGIN: f64 = 0.04;
/// The eyes' height below a Sim's head-top marker (m).
pub fn eyes_below_top(rig: &SimRig) -> f64 {
    let b = &rig.body;
    (b.eye_y.map_or(b.head_above * 0.7, |e| b.height - e) + HEAD_MARGIN) * rig.scale * rig.head
}
/// Mouth shapes for talk without a voice line (viseme indices: aa, E, O, I, U, PP, DD, SS, nn).
pub const BABBLE: [usize; 11] = [10, 11, 13, 12, 14, 1, 4, 7, 8, 10, 11];
/// Whose turn it is in a conversation: the starter (role 1) and the other Sim alternate; those listening in (role 3) only listen.
pub fn speaking(pair: i32, role: i32, time: f64) -> bool {
    if role == 0 || role == 3 {
        return false;
    }
    let turn = ((time + f64::from(pair % 5) * 0.53) / 2.8).floor();
    (turn % 2.0 == 0.0) == (role == 1)
}
/// A key `<a>:<b>` split at its first colon (`splitKey`; no colon: everything but the last character, then the whole
/// key from there, as `slice(0, -1)` and `slice(0)` do).
pub fn split_key(key: &str) -> (&str, &str) {
    match key.find(':') {
        Some(at) => (&key[..at], &key[at + 1..]),
        None => (&key[..key.len().saturating_sub(1)], key),
    }
}
/// (x, y, z) made 1 long.
pub fn unit(x: f64, y: f64, z: f64) -> [f32; 3] {
    let l = (x * x + y * y + z * z).sqrt();
    let l = if l == 0.0 { 1.0 } else { l };
    [(x / l) as f32, (y / l) as f32, (z / l) as f32]
}
/// Sets a frame (`Characters.placeFrame`): its x, y and z axes, then its origin.
#[allow(clippy::too_many_arguments)]
pub fn set_frame(
    f: &mut [f32],
    xx: f64,
    xy: f64,
    xz: f64,
    yx: f64,
    yy: f64,
    yz: f64,
    zx: f64,
    zy: f64,
    zz: f64,
    ox: f64,
    oy: f64,
    oz: f64,
) {
    for (i, v) in [xx, xy, xz, yx, yy, yz, zx, zy, zz, ox, oy, oz]
        .into_iter()
        .enumerate()
    {
        f[i] = v as f32;
    }
}
/// Getting into bed: sitting down on its edge (until the crossfade to lying), as `choose` plays it.
pub fn getting_in(rig: &SimRig) -> bool {
    let clip = &rig.cur.clip;
    (rig.last_pose == POSE_STAND && rig.cur.key != "sitDown")
        || (rig.cur.key == "sitDown"
            && clip
                .as_ref()
                .is_some_and(|c| rig.cur.time < c.duration - 0.35))
}
/// 0 before `from`, easing to 1 over `length` after it.
pub fn ramp(t: f64, from: f64, length: f64) -> f64 {
    smooth(clamp((t - from) / length, 0.0, 1.0))
}
pub fn wrap_angle(a: f64) -> f64 {
    let mut a = a % (std::f64::consts::PI * 2.0);
    if a > std::f64::consts::PI {
        a -= std::f64::consts::PI * 2.0;
    }
    if a < -std::f64::consts::PI {
        a += std::f64::consts::PI * 2.0;
    }
    a
}
pub fn lerp_angle(a: f64, b: f64, t: f64) -> f64 {
    a + wrap_angle(b - a) * t
}
pub fn clamp_height(h: Option<f64>) -> f64 {
    match h {
        Some(h) if h.is_finite() => h.max(0.85).min(1.15),
        _ => 1.0,
    }
}
/// Build (appearance `build`, slim 0.85 .. broad 1.2; missing in older saves: 1).
pub fn clamp_build(b: Option<f64>) -> f64 {
    match b {
        Some(b) if b.is_finite() => b.max(0.85).min(1.2),
        _ => 1.0,
    }
}
/// Puts `pl` `k` (0..1) of the way from (`ax`, `az`) to (`cx`, `cz`), round the corner (`bx`, `bz`) on the way (NaN: straight).
#[allow(clippy::too_many_arguments)]
pub fn along_way(pl: &mut Placement, ax: f64, az: f64, bx: f64, bz: f64, cx: f64, cz: f64, k: f64) {
    if bx.is_nan() {
        pl.x = lerp(ax, cx, k);
        pl.z = lerp(az, cz, k);
        return;
    }
    let a = (bx - ax).hypot(bz - az);
    let b = (cx - bx).hypot(cz - bz);
    let s = k * (a + b);
    if s <= a {
        let u = if a > 0.0 { s / a } else { 1.0 };
        pl.x = lerp(ax, bx, u);
        pl.z = lerp(az, bz, u);
    } else {
        let v = if b > 0.0 { (s - a) / b } else { 1.0 };
        pl.x = lerp(bx, cx, v);
        pl.z = lerp(bz, cz, v);
    }
}

// The ported matrix maths as the residents' code uses it, number for number (the same float32 matrices, the same
// order of operations), so residents stand where they did up to 0.3.2: a placement carried by a ride
// (`Characters.riding`) and a bone's height at rest (`bind_y`).

/// The 4x4 cofactors of the first row (the original's `determinant`, `InvertMatrixToArray`).
fn cofactors(m: &[f32]) -> [f64; 4] {
    let g = |i: usize| f64::from(m[i]);
    let (m10, m11, m12, m13) = (g(4), g(5), g(6), g(7));
    let (m20, m21, m22, m23) = (g(8), g(9), g(10), g(11));
    let (m30, m31, m32, m33) = (g(12), g(13), g(14), g(15));
    let det_22_33 = m22 * m33 - m32 * m23;
    let det_21_33 = m21 * m33 - m31 * m23;
    let det_21_32 = m21 * m32 - m31 * m22;
    let det_20_33 = m20 * m33 - m30 * m23;
    let det_20_32 = m20 * m32 - m22 * m30;
    let det_20_31 = m20 * m31 - m30 * m21;
    [
        m11 * det_22_33 - m12 * det_21_33 + m13 * det_21_32,
        -(m10 * det_22_33 - m12 * det_20_33 + m13 * det_20_32),
        m10 * det_21_33 - m11 * det_20_33 + m13 * det_20_31,
        -(m10 * det_21_32 - m11 * det_20_32 + m12 * det_20_31),
    ]
}

/// The rotation of `m` (the original's `Matrix.decompose` with no scaling node: the scale taken out, `y` negated when
/// mirrored) as a quaternion (x, y, z, w).
pub fn rotation_of(m: &[f32; 16]) -> [f64; 4] {
    let g = |i: usize| f64::from(m[i]);
    let mut sx = (g(0) * g(0) + g(1) * g(1) + g(2) * g(2)).sqrt();
    let mut sy = (g(4) * g(4) + g(5) * g(5) + g(6) * g(6)).sqrt();
    let mut sz = (g(8) * g(8) + g(9) * g(9) + g(10) * g(10)).sqrt();
    let c = cofactors(m);
    if g(0) * c[0] + g(1) * c[1] + g(2) * c[2] + g(3) * c[3] <= 0.0 {
        sy *= -1.0;
    }
    if sx == 0.0 || sy == 0.0 || sz == 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    sx = 1.0 / sx;
    sy = 1.0 / sy;
    sz = 1.0 / sz;
    // (Through a float32 matrix, as the original's `MathTmp.Matrix[0]`.)
    let mut r = [0f32; 16];
    r[0] = (g(0) * sx) as f32;
    r[1] = (g(1) * sx) as f32;
    r[2] = (g(2) * sx) as f32;
    r[4] = (g(4) * sy) as f32;
    r[5] = (g(5) * sy) as f32;
    r[6] = (g(6) * sy) as f32;
    r[8] = (g(8) * sz) as f32;
    r[9] = (g(9) * sz) as f32;
    r[10] = (g(10) * sz) as f32;
    // The rotation matrix's quaternion (the original's `Quaternion.FromRotationMatrixToRef`).
    let rr = |i: usize| f64::from(r[i]);
    let (m11, m12, m13) = (rr(0), rr(4), rr(8));
    let (m21, m22, m23) = (rr(1), rr(5), rr(9));
    let (m31, m32, m33) = (rr(2), rr(6), rr(10));
    let trace = m11 + m22 + m33;
    if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s]
    } else if m11 > m22 && m11 > m33 {
        let s = 2.0 * (1.0 + m11 - m22 - m33).sqrt();
        [0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s]
    } else if m22 > m33 {
        let s = 2.0 * (1.0 + m22 - m11 - m33).sqrt();
        [(m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s]
    } else {
        let s = 2.0 * (1.0 + m33 - m11 - m22).sqrt();
        [(m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s]
    }
}

/// The height of bone `b`'s joint at rest, from a body's inverse bind matrices (`m`, 16 floats a bone): the inverse's
/// translation y, as the original's `Matrix.FromArray(m, b * 16).invert().m[13]` (float32).
pub fn bind_y(m: &[f32], b: usize) -> f64 {
    let o = b * 16;
    let a: Vec<f32> = m[o..o + 16].to_vec();
    let c = cofactors(&a);
    let g = |i: usize| f64::from(a[i]);
    let det = g(0) * c[0] + g(1) * c[1] + g(2) * c[2] + g(3) * c[3];
    // (Not invertible: the matrix is kept as it was, as the original's `invert` does.)
    if det == 0.0 {
        return g(13);
    }
    // The original's `cofact_13` of `InvertMatrixToArray`.
    let (m20, m21, m22) = (g(8), g(9), g(10));
    let (m30, m31, m32) = (g(12), g(13), g(14));
    let det_21_32 = m21 * m32 - m31 * m22;
    let det_20_32 = m20 * m32 - m22 * m30;
    let det_20_31 = m20 * m31 - m30 * m21;
    let cofact13 = g(0) * det_21_32 - g(1) * det_20_32 + g(2) * det_20_31;
    f64::from((cofact13 * (1.0 / det)) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};

    /// The ported matrix maths and the small helpers against the TS's (tests/golden/make_misc.ts `rig`).
    #[test]
    fn rig_helpers_equal_the_ts() {
        let g = &misc()["rig"];
        let mats: [[f32; 16]; 6] = [
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 4.0, 5.0, 1.0,
            ],
            [
                0.8, 0.6, 0.0, 0.0, -0.6, 0.8, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
            [
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0,
            ],
            [
                -2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
            [
                0.36, 0.48, -0.8, 0.0, -0.8, 0.6, 0.0, 0.0, 0.48, 0.64, 0.6, 0.0, 0.0, 0.0, 0.0,
                1.0,
            ],
            [
                0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        ];
        for (i, m) in mats.iter().enumerate() {
            let q = rotation_of(m);
            for k in 0..4 {
                assert!(
                    (q[k] - g["rotations"][i][k].as_f64().unwrap()).abs() < 1e-12,
                    "rotation {i}[{k}]"
                );
            }
        }
        let set = set_with_child();
        for (i, bn) in ["male", "female", "male.child"].iter().enumerate() {
            let body = set.bodies.get(bn).unwrap();
            for b in 0..set.bones.len() {
                let y = bind_y(&body.inverse_bind, b);
                assert!(
                    (y - g["bindY"][i][b].as_f64().unwrap()).abs() < 1e-12,
                    "bindY {bn} {b}: {y}"
                );
            }
        }
        for (i, (p, r, t)) in [
            (0, 1, 3.0),
            (3, 1, 4.5),
            (3, 2, 4.5),
            (7, 2, 100.0),
            (2, 3, 5.0),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(
                speaking(*p, *r, *t),
                g["speaking"][i].as_bool().unwrap(),
                "speaking {i}"
            );
        }
        for (i, a) in [0.0, 4.0, -4.0, 7.0, 10.0, -10.0, 3.2].iter().enumerate() {
            assert!(
                (wrap_angle(*a) - g["wrap"][i].as_f64().unwrap()).abs() < 1e-12,
                "wrap {a}"
            );
        }
        for (i, k) in ["a:b", "abc:d:e", "noColon"].iter().enumerate() {
            let (a, b) = split_key(k);
            assert_eq!(
                (a, b),
                (
                    g["split"][i][0].as_str().unwrap(),
                    g["split"][i][1].as_str().unwrap()
                ),
                "split {k}"
            );
        }
        for (i, h) in [None, Some(0.5), Some(1.3), Some(f64::NAN)]
            .iter()
            .enumerate()
        {
            assert_eq!(
                clamp_height(*h),
                g["heights"][i][0].as_f64().unwrap(),
                "height {i}"
            );
            assert_eq!(
                clamp_build(*h),
                g["heights"][i][1].as_f64().unwrap(),
                "build {i}"
            );
        }
    }
}
