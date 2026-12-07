//! What a resident does this frame and how it plays (residents.ts `choose` and the walking-in, stepping-in, fading
//! and tucking-in helpers it uses).

use super::frame::{LIE, SIT, STAND, sample_player};
use super::*;
use crate::char_socials::{EMBRACE, REFUSED, anim};
use crate::characters::actions::{
    self as A, BABY_LIE_ASLEEP, BABY_LIE_AWAKE, BABY_LIE_FADE, BUNK_LADDER, CROUCH_ONLY,
    DEFAULT_FADE, GAIT_MAX_RATE, GEARS, HANDS, IDLE_ONLY, LANE_SYNC, LOOP_STEP, PUSH_ONLY,
    STEP_IN_SPEED, STEP_OUT_S, STEP_OVER, STRUM, STRUM_SHORT, StepBy, StepIn, WALK_IN, bite_of,
    eat_clip, hugged, is_gait, is_lying, step_in_for,
};
use crate::characters::pose::{Placement, blend_into, reset_additive};
use crate::characters::rig::{
    Frame, Player, copy_player, embrace_step, freeze_player, lie_back, lie_centre, speaking,
    wrap_angle,
};
use crate::characters::seats::{self as S, CLIP_HEIGHT, LIE_ENTRY, SIDE_IN, TUCK, floor_sit};
use crate::characters::stride::{
    STRIDE, ankles, gait_phase, leg_bake, leg_pin, leg_weight, stride_start, stride_stop,
};
use crate::characters::turns::{TURN_FADE, is_turn, turn_done};
use client_base::noise::{clamp, hash_int, lerp, smooth};

/// A use's sequence of clips, wherever it comes from (the TS's `readonly string[]`).
#[derive(Clone)]
pub(crate) enum Seq {
    Static(&'static [&'static str]),
    List(&'static [String]),
    Shared(Rc<Vec<String>>),
    Act(Rc<ActionAnim>),
}
impl Seq {
    pub(crate) fn len(&self) -> usize {
        match self {
            Seq::Static(s) => s.len(),
            Seq::List(s) => s.len(),
            Seq::Shared(s) => s.len(),
            Seq::Act(a) => a.stand.as_ref().map_or(0, Vec::len),
        }
    }
    pub(crate) fn get(&self, i: usize) -> &str {
        match self {
            Seq::Static(s) => s[i],
            Seq::List(s) => &s[i],
            Seq::Shared(s) => &s[i],
            Seq::Act(a) => &a.stand.as_ref().unwrap()[i],
        }
    }
    fn to_vec(&self) -> Vec<String> {
        (0..self.len()).map(|i| self.get(i).to_string()).collect()
    }
}

/// `s` into `buf`, reusing its room.
#[inline]
pub(crate) fn put(buf: &mut String, s: &str) {
    buf.clear();
    buf.push_str(s);
}

/// The first of `sizes` (tallest first, `(clip, min)`) the resident is as tall as, else the last.
pub(crate) fn sized<'a>(rig: &SimRig, sizes: &'a [(String, f64)]) -> &'a str {
    let h = rig.body.height * rig.scale;
    sizes
        .iter()
        .find(|(_, min)| h >= *min)
        .or(sizes.last())
        .map_or("idle", |(c, _)| c.as_str())
}
fn sized_of<'a, F>(
    rig: &SimRig,
    sizes: &'a [crate::characters::clips::street::Size<F>],
) -> &'a str {
    let h = rig.body.height * rig.scale;
    sizes
        .iter()
        .find(|s| h >= s.min)
        .or(sizes.last())
        .map_or("idle", |s| s.clip.as_str())
}

/// The fade of `rig`'s two players at its `w`: `b` (the incoming pose) blended into `a` (the outgoing one) in place,
/// every bone by the eased `w`, but over a start or a stop of a walk the legs by their own (`leg_weight`).
pub(crate) fn fade_into(
    weights: &mut Vec<f32>,
    b_: &Bones,
    rig: &SimRig,
    a: &mut [f32],
    a_pelvis: &mut [f32; 3],
    b: &[f32],
    b_pelvis: &[f32; 3],
) {
    let w = smooth(rig.w);
    if rig.stride.kind == 0 {
        blend_into(a, a_pelvis, b, b_pelvis, w, None);
        return;
    }
    if weights.len() != a.len() / 4 {
        *weights = vec![0.0; a.len() / 4];
    }
    weights.fill(w as f32);
    let (l, r) = (
        leg_weight(&rig.stride, 0, rig.w) as f32,
        leg_weight(&rig.stride, 1, rig.w) as f32,
    );
    for bone in [b_.thigh_l, b_.calf_l, b_.foot_l, b_.ball_l] {
        weights[bone] = l;
    }
    for bone in [b_.thigh_r, b_.calf_r, b_.foot_r, b_.ball_r] {
        weights[bone] = r;
    }
    blend_into(a, a_pelvis, b, b_pelvis, 1.0, Some(weights));
    // (`blend_into` leaves the pelvis' place alone under a mask.)
    for k in 0..3 {
        a_pelvis[k] =
            (f64::from(a_pelvis[k]) + (f64::from(b_pelvis[k]) - f64::from(a_pelvis[k])) * w) as f32;
    }
}

impl<V: ResidentView> Characters<V> {
    /// Picks the clip for this frame and starts a crossfade when it changes. `use_obj` / `tag` come from the snapshot
    /// (None with older layouts: the object is guessed from the position).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn choose(
        &mut self,
        set: &mut CharacterSet,
        rig: &mut SimRig,
        i: usize,
        pose: f64,
        moving: bool,
        social: i32,
        role: i32,
        outcome: i32,
        partner: Option<usize>,
        time: f64,
        step: f64,
        use_obj: Option<Option<&Rc<PlacedObject>>>,
        tag: &str,
        carry: &str,
        dt: f64,
        fresh: bool,
    ) {
        self.chosen += 1;
        let partner_id = partner
            .and_then(|p| self.sims.get(p))
            .and_then(|r| r.as_ref())
            .map(|r| r.id);
        let pair = partner_id.map_or(i as i32, |p| (i as i32).min(p));
        let known = use_obj.is_some();
        let use_obj = use_obj.flatten();
        let height = rig.body.height * rig.scale;
        let seated = pose == SIT;
        let carried = !carry.is_empty();
        let how = use_obj.map_or("", |o| o.how(tag));
        let act = self
            .actions
            .get(tag, how, height, &rig.plate, seated, carried);
        put(&mut rig.tag, tag);
        rig.tag_known = known;
        rig.feet_up = false;
        rig.act_time += step;
        rig.step_time += step;
        let mut key = String::with_capacity(0);
        std::mem::swap(&mut key, &mut self.key_buf);
        put(&mut key, "idle");
        let mut root_y = 0.0;
        let mut root_fwd = 0.0;
        let mut pitch = 0.0;
        let mut repeat = false;
        let mut fade = DEFAULT_FADE;
        let mut upper = std::mem::take(&mut self.upper_buf);
        upper.clear();
        let mut rate = 1.0;
        let mut hands = act.as_ref().and_then(|a| a.hands).unwrap_or(HANDS.relaxed);
        // Step towards a partner (hugs, kisses, fights): eased towards `reach` at `reach_rate`.
        let mut reach = 0.0;
        let mut reach_rate = 4.0;
        let mut aside = 0.0;
        // Using a thing from inside or up against it this frame (`step_in`).
        let mut inside = false;
        // Placed in a frame of its own this frame (the bunk's ladder).
        let mut frame: Option<Frame> = None;

        if let Some(f) = &self.force {
            put(&mut key, f);
        } else if let Some(m) = self.mounting {
            // On a bike, sat on its saddle, the feet on the pedals; on an e-scooter, stood on its deck; the hands on the grips.
            rig.use_obj = None;
            rig.use_def.clear();
            hands = HANDS.grip;
            fade = crate::char_vehicles::MOUNT_SECONDS;
            if m.kind == crate::char_vehicles::MountKind::Bike {
                let sp = self
                    .sit_pelvis
                    .get(&rig.body.name)
                    .copied()
                    .unwrap_or_default();
                let sizes = if m.clip.name() == "rideBikeChild" {
                    &*crate::characters::clips::rides::RIDE_BIKE_CHILD
                } else {
                    &*crate::characters::clips::rides::RIDE_BIKE
                };
                put(&mut key, sized_of(rig, sizes));
                root_y = m.seat.1 - sp.y * rig.scale;
                root_fwd = -sp.z * rig.scale;
            } else {
                put(
                    &mut key,
                    sized_of(rig, &crate::characters::clips::rides::RIDE_SCOOTER),
                );
                root_y = m.seat.1;
            }
        } else if pose == LIE {
            let obj = (if known { use_obj.cloned() } else { None })
                .or_else(|| self.object_at(rig.x, rig.z));
            let bed = obj
                .as_ref()
                .and_then(|o| S::beds().get(&o.def))
                .unwrap_or(S::default_bed());
            rig.bed = obj.clone();
            // A bunk's second sleeper is on top (by where the snapshot puts them).
            let bunk = obj.as_ref().and_then(|o| S::bunks().get(&o.def));
            let right = |x: f64, z: f64| match &obj {
                Some(o) => {
                    (x - o.cx) * ((f64::from(o.rot) * std::f64::consts::PI) / 2.0).cos()
                        - (z - o.cz) * ((f64::from(o.rot) * std::f64::consts::PI) / 2.0).sin()
                }
                None => 0.0,
            };
            let across = right(rig.x, rig.z);
            rig.upper_bunk = bunk.is_some() && right(rig.tx, rig.tz) > 0.0;
            rig.bed_h = bunk.map_or(bed.h, |b| b[if rig.upper_bunk { 1 } else { 0 }])
                + obj.as_ref().map_or(0.0, |o| o.lift);
            let climb: &str = if rig.upper_bunk && obj.is_some() {
                sized(rig, &self.bunk_up)
            } else {
                ""
            };
            rig.bed_fwd = bed.fwd.unwrap_or(0.0) - if rig.lie_across { across } else { 0.0 };
            put(
                &mut rig.use_def,
                obj.as_ref().map_or("", |o| o.def.as_str()),
            );
            rig.use_obj = obj.clone();
            let last = f64::from(rig.last_pose);
            let dur = rig.cur.clip.as_ref().map_or(0.0, |c| c.duration);
            if !climb.is_empty()
                && ((last == STAND && rig.cur.key != climb)
                    || (rig.cur.key == climb && rig.cur.time < dur - 0.1))
            {
                // Into the upper bunk: up its ladder from the tile in front, lain down at the end.
                put(&mut key, climb);
                let o = obj.as_ref().unwrap();
                root_y = o.lift;
                fade = BUNK_LADDER.fade;
                frame = Some(bed_frame(o));
                if rig.cur.key != climb {
                    rig.act_time = 0.0;
                }
            } else if (last == STAND && rig.cur.key != "sitDown")
                || (rig.cur.key == "sitDown" && rig.cur.time < dur - 0.35)
            {
                // Getting in: sit down on the edge first; the crossfade to lying then leans the Sim back.
                let sp = self
                    .sit_pelvis
                    .get(&rig.body.name)
                    .copied()
                    .unwrap_or_default();
                put(&mut key, "sitDown");
                root_y = rig.bed_h - sp.y * rig.scale;
                root_fwd = (if rig.side_yaw.is_nan() {
                    LIE_ENTRY * rig.scale + rig.bed_fwd
                } else {
                    0.0
                }) - sp.z * rig.scale;
                fade = 0.35;
                if rig.cur.key != "sitDown" {
                    rig.act_time = 0.0;
                }
            } else if rig.body.stage == "baby" {
                // A baby: on the back in the middle of the crib, curled up asleep or kicking awake.
                put(
                    &mut key,
                    if !known || tag == "sleep" || tag == "nap" {
                        BABY_LIE_ASLEEP
                    } else {
                        BABY_LIE_AWAKE
                    },
                );
                root_y = rig.bed_h + lie_back(rig);
                root_fwd = lie_centre(rig);
                pitch = -std::f64::consts::PI / 2.0;
                fade = if is_lying(&rig.cur.key) {
                    BABY_LIE_FADE
                } else {
                    0.45
                };
                rig.lie_x = rig.x;
                rig.lie_z = rig.z;
            } else {
                // On the back, head towards the head of the bed: the `lie` clip turned flat and slowed down.
                let def = obj.as_ref().map_or("", |o| o.def.as_str());
                put(
                    &mut key,
                    if S::CURLED_BEDS.contains(&def) {
                        "lieCurl"
                    } else if S::SIDE_BEDS.contains(&def) {
                        "lieSide"
                    } else {
                        "lie"
                    },
                );
                root_y = rig.bed_h + lie_back(rig);
                root_fwd = lie_centre(rig) + rig.bed_fwd;
                pitch = -std::f64::consts::PI / 2.0;
                rate = 0.3;
                // In a hammock: down in the sling's dip, the head up on the pillow (`in_sling`).
                let at = match &bed.sling {
                    Some(sl) => {
                        self.in_sling(rig, sl, obj.as_ref().map_or(0.0, |o| o.lift), root_fwd)
                    }
                    None => None,
                };
                rig.sling = if at.is_some() { bed.sling } else { None };
                if let Some([y, f]) = at {
                    root_y = f64::from(y);
                    root_fwd = f64::from(f);
                }
                fade = if rig.cur.key == "sitDown" {
                    0.9
                } else if rig.cur.key.starts_with("bunkUp") {
                    BUNK_LADDER.lie
                } else {
                    0.45
                };
                rig.lie_x = rig.x;
                rig.lie_z = rig.z;
                rig.lie_yaw = rig.yaw;
            }
            hands = if tag == "lift" {
                HANDS.grip
            } else {
                HANDS.open
            };
        } else if pose == SIT {
            let obj = if known {
                self.seat_under(rig, use_obj)
            } else {
                self.object_at(rig.x, rig.z)
            };
            // (Sat in a car, getting in or out: its seat, lower than a chair's.)
            let car_seat = if obj.is_none() {
                self.car_seat_at.as_ref().and_then(|c| c(rig.x, rig.z))
            } else {
                None
            };
            let seat = obj
                .as_ref()
                .map(|o| o.seat.clone())
                .or(car_seat)
                .unwrap_or_else(|| S::default_seat().clone());
            let floor = floor_sit(seat.h - obj.as_ref().map_or(0.0, |o| o.lift));
            put(&mut rig.floor_sat, floor);
            let sp = if floor.is_empty() {
                self.sit_pelvis.get(&rig.body.name).copied()
            } else {
                self.floor_pelvis
                    .get(&rig.body.name)
                    .and_then(|m| m.get(floor))
                    .copied()
            }
            .unwrap_or_default();
            root_y = seat.h - sp.y * rig.scale;
            root_fwd = (if seat.back { -seat.fwd } else { seat.fwd }) - sp.z * rig.scale
                + if floor.is_empty() {
                    self.perch(rig, &seat, sp)
                } else {
                    0.0
                };
            fade = 0.35;
            put(
                &mut rig.use_def,
                obj.as_ref().map_or("", |o| o.def.as_str()),
            );
            rig.use_obj = obj.clone();
            let ride = if known {
                obj.as_ref().and_then(|o| self.ride_of_def(&o.def))
            } else {
                None
            };
            // (The seat's manner, `how`: sat at, not the thing used from it.)
            let sit_act = self.actions.get(
                tag,
                obj.as_ref().map_or("", |o| o.how(tag)),
                height,
                &rig.plate,
                seated,
                carried,
            );
            if social != 0 {
                put(
                    &mut key,
                    if speaking(pair, role, time) {
                        "sitTalk"
                    } else {
                        "sit"
                    },
                );
            } else if let Some(ride) = &ride {
                // Astride a ride, the hands on its grips.
                put(&mut key, sized(rig, &ride.sizes));
                hands = HANDS.grip;
            } else if let Some(s) = sit_act
                .as_ref()
                .and_then(|a| a.sit.as_deref())
                .filter(|s| !s.is_empty())
            {
                put(&mut key, s);
            } else if !known && obj.as_ref().is_some_and(|o| A::sit_hands(&o.def)) {
                put(&mut key, "sitHands");
            } else {
                put(&mut key, "sit");
            }
            if !floor.is_empty() {
                put(&mut key, &self.sit_clips(floor).sit);
            }
            let down: &str = &self.sit_clips(floor).down;
            let dur = rig.cur.clip.as_ref().map_or(0.0, |c| c.duration);
            // (Walked in to the seat first, `WALK_IN`: sitting down once there.)
            if (f64::from(rig.last_pose) == STAND || rig.walk_down) && rig.cur.key != down {
                put(&mut key, down);
                rig.act_time = 0.0;
            } else if rig.cur.key == down && rig.cur.time < dur - 0.3 {
                put(&mut key, down);
            }
            root_fwd += self.tuck_in(rig, obj.as_deref(), &seat, key != down, step, fresh);
            // (At a low top, a kids' chair at a coffee table: bent over it, the size for their height.)
            if key == "sitHands" && rig.tuck_low {
                put(
                    &mut key,
                    sized_of(rig, &crate::characters::clips::low::SIT_LOW),
                );
            } else if key == "sitHands" && rig.tuck_far {
                put(&mut key, "sitHandsFar");
            }
            // Feet up on a footstool in front, slid forward in the seat as far as that takes.
            if social == 0
                && key != down
                && !seat.legs_out
                && seat.pedals.is_none()
                && self.footstool_for(rig, &key, root_y, root_fwd)
            {
                reach = f64::from(rig.feet[3]);
                reach_rate = 1.5;
            }
            if social == 0 {
                let up: Option<&str> = if known {
                    sit_act
                        .as_ref()
                        .and_then(|a| a.upper.as_deref())
                        .filter(|s| !s.is_empty())
                } else if obj.as_ref().is_some_and(|o| o.def == "diningTable") {
                    Some("eat")
                } else {
                    None
                };
                // Eating / drinking now and then (between sips the cup held: `between`); holding a book or phone throughout.
                if up == Some("eat") || up == Some("drink") {
                    let bite = if up == Some("eat") {
                        eat_clip(&rig.plate, carried)
                    } else {
                        up.unwrap()
                    };
                    if ((rig.act_time + rig.seed * 9.0) / 4.0).floor() % 3.0 == 0.0 {
                        put(&mut upper, bite);
                    } else if known {
                        put(
                            &mut upper,
                            if bite == "drink" {
                                "holdCup"
                            } else {
                                act.as_ref().and_then(|a| a.between).unwrap_or("")
                            },
                        );
                    }
                } else if let Some(up) = up {
                    put(&mut upper, up);
                }
            }
        } else if moving {
            // Walking, the cycle matched to the ground speed; faster than the walk can step, jogging, then running.
            let now = GEARS
                .iter()
                .position(|g| *g == rig.cur.key)
                .map_or(-1, |p| p as i32);
            let speed_of = |k: &str| set.clips.get(k).map(|c| c.speed);
            let (gear, r) = crate::characters::gait::gait_for(
                rig.speed,
                rig.body.pelvis_scale * rig.scale,
                now,
                &speed_of,
            );
            put(&mut key, GEARS[gear]);
            rate = r;
            fade = if is_gait(&rig.cur.key) { 0.3 } else { 0.2 };
            hands = HANDS.relaxed;
            rig.use_obj = None;
        } else if social != 0 {
            let me = speaking(pair, role, time);
            hands = HANDS.relaxed;
            // Done with the thing they used: its prop isn't in their hands while they talk.
            rig.use_obj = None;
            match social as u32 {
                anim::TALK | anim::LAUGH | anim::FLIRT | anim::ARGUE => {
                    let g = self.gestures_of(social as u32, &rig.social_id);
                    let nod = hash_int((time / 3.0).floor() + i as f64) < 0.4;
                    let listen = g.listen.unwrap_or(if outcome == 1 && nod {
                        "yes"
                    } else if outcome == 2 && nod {
                        "no"
                    } else {
                        "idle"
                    });
                    let k: &str = if role == 1 {
                        if let (2, Some(flop)) = (outcome, g.flop) {
                            flop
                        } else if me {
                            g.speak.unwrap_or("talk")
                        } else if outcome == 1 && g.good == Some("laugh") {
                            "laugh"
                        } else {
                            listen
                        }
                    } else if let (2, Some(bad)) = (outcome, g.bad) {
                        bad
                    } else if let Some(good) =
                        g.good.filter(|&gd| outcome == 1 && (!me || gd == "laugh"))
                    {
                        good
                    } else if me {
                        g.answer.unwrap_or("talk")
                    } else {
                        listen
                    };
                    put(&mut key, k);
                    if social as u32 == anim::ARGUE && (key == "talk" || key == "no") {
                        rate = 1.25;
                    }
                }
                anim::FIGHT => {
                    // The attacker steps in with each punch, the defender gives ground as it lands.
                    let beat = (time * 1.1) % 1.0;
                    let lunge = (beat * std::f64::consts::PI).sin();
                    reach = if role == 1 {
                        0.04 + 0.1 * lunge
                    } else {
                        -0.03 - 0.09 * lunge
                    };
                    reach_rate = 8.0;
                    put(
                        &mut key,
                        if role == 1 {
                            if (time * 1.1).floor() % 2.0 != 0.0 {
                                "punchCross"
                            } else {
                                "punchJab"
                            }
                        } else {
                            "hit"
                        },
                    );
                    repeat = true;
                    hands = HANDS.grip;
                }
                anim::HUG | anim::KISS => {
                    if outcome == 2 {
                        // Refused: leaning away, a hand up, a step back; the one who asked crestfallen.
                        put(&mut key, if role == 1 { "rebuffed" } else { "refuse" });
                        reach = if role == 1 { 0.0 } else { -REFUSED.back };
                        reach_rate = 3.0;
                    } else {
                        // Arms around each other (`procedural`), stepped in until the chests meet.
                        put(&mut key, "idle");
                        let p = partner
                            .and_then(|p| self.sims.get(p))
                            .and_then(|r| r.as_deref());
                        reach = embrace_step(
                            rig,
                            p,
                            if social as u32 == anim::HUG {
                                0.0
                            } else {
                                EMBRACE.kiss
                            },
                        );
                        reach_rate = 6.0;
                    }
                }
                anim::WAVE => {
                    put(&mut key, "wave");
                    repeat = true;
                }
                _ => put(&mut key, if me { "talk" } else { "idle" }),
            }
            if social as u32 != anim::TALK && social as u32 != anim::FIGHT {
                rig.act_time = 0.0;
            }
        } else {
            // Standing object use: the action's clip sequence (or, without action data, the object in front).
            let obj = if known {
                use_obj.cloned()
            } else {
                self.object_in_front(rig)
            };
            put(
                &mut rig.use_def,
                obj.as_ref().map_or("", |o| o.def.as_str()),
            );
            rig.use_obj = obj.clone();
            // Used from inside or up against it (`STEP_IN`): the clip for their height.
            let entry = if known {
                obj.as_ref().and_then(|o| step_in_for(&o.def, tag))
            } else {
                None
            };
            let into = match (entry, &obj) {
                (Some(e), Some(o))
                    if rig.inside.is_some_and(|r| std::ptr::eq(r, e))
                        || !self.free_lane(rig, e, o).is_nan() =>
                {
                    Some(e)
                }
                _ => None,
            };
            let fitted = match (into, &obj) {
                (Some(e), Some(o)) => Some(self.step_seq(rig, e, o)),
                _ => None,
            };
            let seq: Option<Seq> = if let Some(f) = fitted.filter(|f| f.len() > 0) {
                Some(f)
            } else if known {
                match &obj {
                    Some(o) if hugged(&o.def).is_some() => Some(Seq::Static(&CROUCH_ONLY)),
                    Some(o)
                        if o.held.as_ref().is_some_and(|h| {
                            h.grip == client_base::content_types_a::Grip::Guitar
                        }) =>
                    {
                        Some(Seq::Static(if self.guitar_reach(rig) < 0.5 {
                            &STRUM_SHORT
                        } else {
                            &STRUM
                        }))
                    }
                    Some(o) if self.gripped_of(&o.def).is_some() => {
                        let sizes = self.gripped_of(&o.def).unwrap();
                        Some(self.gripped(rig, &sizes))
                    }
                    Some(o)
                        if o.stand.is_some_and(|s| s.motion.is_some())
                            || o.held.as_ref().is_some_and(|h| {
                                h.grip == client_base::content_types_a::Grip::Pair
                            }) =>
                    {
                        Some(Seq::Static(&IDLE_ONLY))
                    }
                    Some(o)
                        if o.held.as_ref().is_some_and(|h| {
                            h.grip == client_base::content_types_a::Grip::Pole
                        }) =>
                    {
                        Some(Seq::Static(&PUSH_ONLY))
                    }
                    _ => act
                        .as_ref()
                        .filter(|a| a.stand.is_some())
                        .map(|a| Seq::Act(a.clone())),
                }
            } else {
                obj.as_ref()
                    .and_then(|o| A::use_seq(&o.def))
                    .map(Seq::Static)
            };
            let def = obj.as_ref().map_or("", |o| o.def.as_str());
            if let Some(seq) = seq.filter(|s| s.len() > 0) {
                // (`${tag}:${def}`, compared without building it.)
                let same = rig.use_key.len() == tag.len() + 1 + def.len()
                    && rig.use_key.starts_with(tag)
                    && rig.use_key[tag.len()..].starts_with(':')
                    && rig.use_key.ends_with(def);
                if !same {
                    rig.use_key.clear();
                    rig.use_key.push_str(tag);
                    rig.use_key.push(':');
                    rig.use_key.push_str(def);
                    rig.use_seq = Some(seq.to_vec());
                    rig.seq = 0;
                    rig.act_time = 0.0;
                    rig.step_time = 0.0;
                }
                put(&mut key, seq.get(rig.seq as usize % seq.len()));
                // (Eating standing with cutlery or a bite in the hand, the plate on the left palm.)
                if tag == "eat" && bite_of(&rig.plate, carried).is_some() {
                    let bite = eat_clip(&rig.plate, carried);
                    if key == "eat" {
                        put(&mut key, bite);
                    } else if key == "idle" {
                        put(
                            &mut key,
                            if bite == "drink" {
                                "holdCup"
                            } else {
                                "holdPlate"
                            },
                        );
                    }
                }
                repeat = true;
                if tag == "cuddle" {
                    // Up to the crib's rail to pick the baby up, back from it holding them (`cuddles`).
                    reach = rig.cuddle_step;
                    reach_rate = 6.0;
                } else if into.is_some() {
                    // (`step_in`, below.)
                } else if let Some(back) = obj.as_ref().and_then(|o| A::stand_back(&o.def)) {
                    // Back from the door it opens (or in to a small thing), eased like the hug's approach.
                    reach = -back;
                } else if let Some(h) = obj.as_ref().and_then(|o| hugged(&o.def)) {
                    reach = h.reach;
                } else if let Some(o) = obj.as_ref().filter(|_| A::station_prop(tag).is_some()) {
                    // Working at a station's tool: up to it and across to it.
                    (reach, aside) = self.station_reach(rig, o, tag);
                }
                // (Holding its grips: `GRIPPED`.)
                if obj
                    .as_ref()
                    .is_some_and(|o| self.gripped_of(&o.def).is_some())
                {
                    hands = HANDS.grip;
                }
                if let Some(o) = &obj
                    && let Some(on) = o.stand
                    && tag != "cuddle"
                {
                    // Up on the equipment: forward to its middle, on what they stand on.
                    root_fwd = (o.cx - rig.x).hypot(o.cz - rig.z);
                    root_y = on.h;
                    match on.motion {
                        Some(client_base::content_types_a::StandMotion::Bounce) => {
                            let b = (((rig.act_time * 1.6) % 1.0) * std::f64::consts::PI).sin();
                            root_y += (b * 0.75 - 0.3).max(0.0) * 0.55;
                        }
                        Some(client_base::content_types_a::StandMotion::Buzz) => {
                            root_y += (rig.act_time * 90.0).sin() * 0.004
                        }
                        None => {}
                    }
                }
                if let (Some(e), Some(o)) = (into, &obj) {
                    let (f, y, kk, r) = self.step_in(set, rig, o, e, &key, step, dt);
                    root_fwd = f;
                    root_y = y;
                    if kk != KEY {
                        put(&mut key, kk);
                    }
                    rate = r;
                    inside = true;
                }
            } else {
                rig.use_key.clear();
                rig.use_seq = None;
                // Idle with occasional variations.
                let phase = ((rig.act_time + rig.seed * 20.0) / 9.0).floor();
                let r = hash_int(phase * 7.0 + i as f64);
                put(
                    &mut key,
                    if rig.act_time < 6.0 {
                        "idle"
                    } else if r < 0.18 {
                        "foldArms"
                    } else {
                        "idle"
                    },
                );
                if tag.is_empty() || tag == "idle" {
                    hands = HANDS.rest;
                }
            }
        }
        if !inside && rig.inside.is_some() {
            step_out(rig, fresh);
        }
        // Turning on the spot: its clip on the legs and body until it has played, then what they do.
        if !rig.turn_key.is_empty() && turn_done(rig) {
            rig.turn_key.clear();
        }
        if !rig.turn_key.is_empty() {
            key.clear();
            key.push_str(&rig.turn_key);
            fade = TURN_FADE;
            rate = 1.0;
            repeat = false;
            reach = rig.approach;
        }
        rig.approach += (reach - rig.approach) * (step * reach_rate).min(1.0);
        rig.aside += (aside - rig.aside) * (step * reach_rate).min(1.0);
        let dir = rig.dir.clone();
        if let Some(c) = dir.as_ref().and_then(|d| d.clip.as_deref()) {
            put(&mut key, c);
            repeat = false;
            fade = 0.3;
            rate = 1.0;
            upper.clear();
        }
        if let Some(h) = dir.as_ref().and_then(|d| d.hands) {
            hands = h;
        }
        // (From the floor, its own clip.)
        let rising_key = self.is_rising(&rig.cur.key) && rig.cur.key.starts_with("standUp");
        let mut up_s = std::mem::take(&mut self.up_buf);
        if f64::from(rig.last_pose) == SIT {
            put(&mut up_s, &self.sit_clips(&rig.floor_sat).up);
        } else if rising_key {
            put(&mut up_s, &rig.cur.key);
        } else {
            put(&mut up_s, "standUp");
        }
        let up: &str = &up_s;
        // Up from the upper bunk: down its ladder to the tile in front.
        let down: &str =
            if rig.upper_bunk && rig.bed.is_some() && pose == STAND && self.force.is_none() {
                sized(rig, &self.bunk_down)
            } else {
                ""
            };
        let dur = rig.cur.clip.as_ref().map_or(0.0, |c| c.duration);
        let climb_down = !down.is_empty()
            && !moving
            && (f64::from(rig.last_pose) == LIE
                || (rig.cur.key == down && rig.cur.time < dur - 0.25));
        if climb_down {
            if rig.cur.key != down {
                rig.act_time = 0.0;
            }
            put(&mut key, down);
            let bed = rig.bed.clone().unwrap();
            root_y = bed.lift;
            root_fwd = 0.0;
            fade = BUNK_LADDER.lie;
            repeat = false;
            upper.clear();
            frame = Some(bed_frame(&bed));
        } else if !down.is_empty() {
            rig.upper_bunk = false;
        }
        // (Getting up out of bed this frame: `lie_fwd`.)
        let mut out_of_bed = false;
        let last = f64::from(rig.last_pose);
        if climb_down {
            // (Not standing up as from another bed.)
        } else if !moving
            && pose == STAND
            && (last == SIT || last == LIE)
            && rig.cur.key != up
            && self.force.is_none()
        {
            // Rising from a seat (or sitting up out of bed: the crossfade from lying leans the Sim up).
            put(&mut key, up);
            rig.from_bed = last == LIE && rig.bed.is_some();
            out_of_bed = rig.from_bed;
            if rig.from_bed {
                fade = 0.9;
            }
            // (Off a seat: rising where it is, then stepping off to the tile.)
            rig.rising = last == SIT;
            (rig.rise_x, rig.rise_z) = (rig.sit_x, rig.sit_z);
            let via = match &rig.use_obj {
                Some(u) if rig.rising && u.built_in => {
                    corner_of(u, rig.sit_x, rig.sit_z, rig.yaw, rig.tx, rig.tz)
                }
                _ => (f64::NAN, f64::NAN),
            };
            (rig.rise_via_x, rig.rise_via_z) = via;
        } else if rig.cur.key == up
            && !moving
            && pose == STAND
            && rig.cur.time < dur - 0.25
            && !fresh
        {
            put(&mut key, up);
        }
        if key != "standUp" {
            rig.from_bed = false;
        }
        if key != up {
            rig.rising = false;
        }
        if pose != SIT {
            root_fwd += tuck_out(rig, &key, step);
        }
        // Carrying something while walking or standing about, and while turning to what they'll use it at.
        let turning = !moving && is_turn(&key);
        let dir_clip = dir.as_ref().is_some_and(|d| d.clip.is_some());
        if !carry.is_empty()
            && pose == STAND
            && upper.is_empty()
            && !dir_clip
            && self.mounting.is_none()
            && key != up
            && (moving || rig.use_seq.is_none() || turning)
            && social as u32 != anim::HUG
            && social as u32 != anim::FIGHT
        {
            put(
                &mut upper,
                if turning && tag == "serve" {
                    "setDown"
                } else {
                    carry
                },
            );
            hands = HANDS.hold;
            if key == "foldArms" {
                put(&mut key, "idle");
            }
        } else if turning
            && tag == "serve"
            && carry.is_empty()
            && pose == STAND
            && upper.is_empty()
            && !dir_clip
        {
            put(&mut upper, "setDown");
        }
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        if rig.from_bed
            && let Some(bed) = rig.bed.clone()
        {
            // Sitting on the foot of the bed, then stepping forward onto the Sim's tile while rising.
            let half =
                (fx.abs() * (bed.max_x - bed.min_x) + fz.abs() * (bed.max_z - bed.min_z)) / 2.0;
            let edge = (bed.cx - rig.x) * fx + (bed.cz - rig.z) * fz + half - 0.22 * rig.scale;
            let t = if rig.cur.key == "standUp" {
                rig.cur.time / rig.cur.clip.as_ref().map_or(1.0, |c| c.duration)
            } else {
                0.0
            };
            root_fwd = edge * (1.0 - smooth(clamp((t - 0.3) / 0.6, 0.0, 1.0)));
        }
        // Walking in (`WALK_IN`): standing while a door opens, walking, then standing while turned to face the right way.
        if rig.walk_t >= 0.0 {
            let walking = rig.walk_t >= rig.walk_wait && rig.walk_s < rig.walk_l;
            put(&mut key, if walking { "walk" } else { "idle" });
            rate = if walking {
                WALK_IN.pace * if dt > 0.0 { step / dt } else { 1.0 }
            } else {
                1.0
            };
            repeat = false;
            fade = 0.25;
            root_y = 0.0;
            pitch = 0.0;
            upper.clear();
            hands = HANDS.relaxed;
        } else if rig.walk_down && rig.cur.key.starts_with("sitDown") {
            rig.walk_down = false;
        }
        // (A little quicker at slow game speeds than the animation; still while paused.)
        rig.hands += (hands - rig.hands) * (1.0 - (-(step * 5.0 + dt * 1.2)).exp());

        // Sequenced object use: the next clip when a one-shot ends, or after LOOP_STEP for loops.
        let done = rig.cur.clip.as_ref().is_some_and(|c| {
            if c.looped {
                rig.step_time >= LOOP_STEP.max(c.duration)
            } else {
                rig.cur.time >= c.duration - 0.2
            }
        });
        let cur_loop = rig.cur.clip.as_ref().is_some_and(|c| c.looped);
        if rig.cur.key == key && repeat && rig.use_seq.is_some() && done {
            rig.seq += 1;
            rig.step_time = 0.0;
            let seq = rig.use_seq.as_ref().unwrap();
            let next = seq[rig.seq as usize % seq.len()].clone();
            put(&mut key, &next);
            // The same one-shot again restarts it (crossfaded); a loop simply continues.
            if key != rig.cur.key || !cur_loop {
                self.start(set, rig, &key, 0.3, rate, repeat, root_y, root_fwd, pitch);
            }
        } else if rig.cur.key == key && repeat && done && !cur_loop {
            // Repeated one-shots (fights).
            self.start(set, rig, &key, 0.3, rate, repeat, root_y, root_fwd, pitch);
        } else if rig.cur.key != key || (key == rig.turn_key && !rig.turn_started) {
            // (A new turn starts its clip afresh, even over the end of the same one.)
            rig.step_time = 0.0;
            self.start(set, rig, &key, fade, rate, repeat, root_y, root_fwd, pitch);
        } else {
            rig.cur.rate = rate;
            rig.cur.root_y = root_y;
            rig.cur.root_fwd = root_fwd;
            rig.cur.root_pitch = pitch;
        }
        rig.cur.frame = frame;
        if key == rig.turn_key {
            rig.turn_started = true;
        }
        // A ride in time with its loop (`RIDES` `sync`: the swing's pumping legs).
        if pose == SIT
            && key == rig.cur.key
            && rig.use_id >= 0
            && match self.rides.get(rig.use_def.as_str()) {
                Some(r) => r.as_ref().is_some_and(|r| r.sync),
                None => {
                    let d = rig.use_def.clone();
                    self.ride_of_def(&d).is_some_and(|r| r.sync)
                }
            }
            && let Some(phase) = self.loop_of.as_ref().and_then(|l| l(f64::from(rig.use_id)))
        {
            rig.cur.time = phase * rig.cur.clip.as_ref().map_or(0.0, |c| c.duration);
        }
        // (Down the bunk's ladder from lying: the lying body fading out lies where it lay, in the bed's frame.)
        if frame.is_some() && is_lying(&rig.prev.key) && f64::from(rig.last_pose) == LIE {
            rig.prev.frame = frame;
        }
        // The lying body fading out lies where it lay as the Sim moves off the bed.
        if rig.from_bed && is_lying(&rig.prev.key) {
            if out_of_bed {
                rig.lie_fwd = rig.prev.root_fwd;
            }
            rig.prev.root_fwd = (rig.lie_x - rig.x) * fx + (rig.lie_z - rig.z) * fz + rig.lie_fwd;
        }

        // Upper-body layer.
        if !upper.is_empty() {
            if rig.upper.key != upper {
                // The clip it replaces keeps playing under the new one, faded out as `upper_fade` rises.
                if rig.upper_fade < 1.0 && rig.upper_prev.clip.is_some() && rig.upper.clip.is_some()
                {
                    let w = smooth(rig.upper_fade);
                    self.hold(set, &mut rig.upper_prev, &rig.upper, w);
                } else {
                    copy_player(&rig.upper, &mut rig.upper_prev);
                }
                rig.upper_fade = 0.0;
                put(&mut rig.upper.key, &upper);
                rig.upper.clip = Some(clip_of(set, &upper));
                rig.upper.time = 0.0;
                rig.upper.rate = 1.0;
            }
            rig.upper_target = 1.0;
        } else {
            rig.upper_target = 0.0;
        }

        if fresh {
            copy_player(&rig.cur, &mut rig.prev);
            rig.w = 1.0;
            rig.upper_fade = 1.0;
            rig.upper_w = rig.upper_target;
            rig.approach = reach;
            rig.aside = aside;
            rig.hands = hands;
        }
        self.key_buf = key;
        self.upper_buf = upper;
        self.up_buf = up_s;
    }

    /// Gestures of a social (`MergedGestures`), kept per (animation, social) without building a key each frame.
    fn gestures_of(&mut self, anim_: u32, social: &str) -> crate::char_socials::Gesture {
        let by = self.gestures.entry(anim_).or_default();
        if let Some(g) = by.get(social) {
            return *g;
        }
        let g = crate::char_socials::MergedGestures::new().gestures_of(anim_, social);
        by.insert(social.to_string(), g);
        g
    }

    /// The ride on an object (`RIDES`), kept by def.
    pub(crate) fn ride_of_def(&mut self, def: &str) -> Option<Rc<A::Ride>> {
        if let Some(r) = self.rides.get(def) {
            return r.clone();
        }
        let r = A::ride(def).map(Rc::new);
        self.rides.insert(def.to_string(), r.clone());
        r
    }
    /// The grips' clips of a thing stood on (`GRIPPED`), kept by def.
    pub(crate) fn gripped_of(&mut self, def: &str) -> Option<Rc<Vec<(String, f64)>>> {
        if let Some(r) = self.grips.get(def) {
            return r.clone();
        }
        let r = A::gripped(def).map(Rc::new);
        self.grips.insert(def.to_string(), r.clone());
        r
    }

    /// Lying down on `bed` at its slot (`sx`, `sz`): from its side, the way they face sitting on its edge first,
    /// facing out (`side_out`: how far out from the slot their hips go); NaN from its foot.
    pub(crate) fn side_in(
        &self,
        rig: &mut SimRig,
        bed: Option<&PlacedObject>,
        sx: f64,
        sz: f64,
    ) -> f64 {
        let Some(bed) = bed else { return f64::NAN };
        let def = S::beds().get(&bed.def);
        if def.is_some_and(|d| d.across || d.sling.is_some()) || rig.body.stage == "baby" {
            return f64::NAN;
        }
        let f = (f64::from(bed.rot) * std::f64::consts::PI) / 2.0;
        let across = |x: f64, z: f64| (x - bed.cx) * f.cos() - (z - bed.cz) * f.sin();
        if S::bunks().contains_key(&bed.def) && across(sx, sz) > 0.0 {
            return f64::NAN;
        }
        let (ax, az) = (rig.from_x - sx, rig.from_z - sz);
        let side = ax * f.cos() - az * f.sin();
        let along = ax * f.sin() + az * f.cos();
        if side.abs() <= along.abs() {
            return f64::NAN;
        }
        let s = if side == 0.0 { 0.0 } else { side.signum() };
        let half = (f.cos().abs() * (bed.max_x - bed.min_x)
            + f.sin().abs() * (bed.max_z - bed.min_z))
            / 2.0;
        rig.side_out = 0.1f64.max(half - s * across(sx, sz) - SIDE_IN * rig.scale);
        wrap_angle(f + (s * std::f64::consts::PI) / 2.0)
    }

    /// Holding the grips of a thing stood on: its clip for the resident's height, as a sequence of one.
    fn gripped(&mut self, rig: &SimRig, sizes: &[(String, f64)]) -> Seq {
        let clip = sized(rig, sizes);
        self.lane_one(clip)
    }

    /// The sequence of one clip (`LANE_SEQ`), kept by clip.
    fn lane_one(&mut self, clip: &str) -> Seq {
        if let Some(s) = self.lane_seq.get(clip) {
            return Seq::Shared(s.clone());
        }
        let s = Rc::new(vec![clip.to_string()]);
        self.lane_seq.insert(clip.to_string(), s.clone());
        Seq::Shared(s)
    }

    /// Where the blend of the two players is placed: at the Sim, or between it and a frame of their own.
    pub(crate) fn framed(&self, rig: &SimRig, w: f64) -> Frame {
        let me = Frame {
            x: rig.x,
            z: rig.z,
            yaw: rig.yaw,
        };
        let a = rig.prev.frame.unwrap_or(me);
        let b = rig.cur.frame.unwrap_or(me);
        Frame {
            x: lerp(a.x, b.x, w),
            z: lerp(a.z, b.z, w),
            yaw: a.yaw + wrap_angle(b.yaw - a.yaw) * w,
        }
    }

    /// Whether the step sim-core just had a standing resident take in one tick (to `gx`, `gz`) is walked (`WALK_IN`).
    pub(crate) fn walks_in(
        &self,
        rig: &SimRig,
        i: usize,
        pose: f64,
        use_obj: Option<&Rc<PlacedObject>>,
        gx: f64,
        gz: f64,
    ) -> bool {
        if rig.body.stage == "baby"
            || self.held_by[i] >= 0
            || rig.dir.is_some()
            || rig.inside.is_some()
            || rig.out_t >= 0.0
            || rig.rising
            || rig.from_bed
            || rig.cur.key.starts_with("bunk")
        {
            return false;
        }
        let last = f64::from(rig.last_pose);
        if pose == STAND {
            return last == STAND && !self.is_rising(&rig.cur.key);
        }
        // (Sat down a moment ago: the snapshot's glide onto the seat had only just begun.)
        if pose != SIT
            || !(last == STAND || (rig.cur.key.starts_with("sitDown") && rig.cur.time < 0.3))
        {
            return false;
        }
        let obj = self.object_at(gx, gz).or_else(|| use_obj.cloned());
        let seat = obj.as_ref().map(|o| &o.seat);
        !seat.is_some_and(|s| s.along.is_some_and(|a| a != 0) || s.legs_out || s.pedals.is_some())
            && !A::STRADDLED.contains(&obj.as_ref().map_or("", |o| o.def.as_str()))
    }

    /// Starts walking in (`walks_in`) from where they are drawn to `gx`, `gz`.
    pub(crate) fn start_walk(
        &self,
        rig: &mut SimRig,
        pose: f64,
        use_obj: Option<&Rc<PlacedObject>>,
        gx: f64,
        gz: f64,
        yaw: f64,
    ) {
        rig.walk_t = 0.0;
        rig.walk_s = 0.0;
        rig.walk_l = f64::INFINITY;
        rig.walk_turn = 0.0;
        rig.walk_yaw = yaw;
        (rig.walk_x, rig.walk_z) = (rig.x, rig.z);
        (rig.walk_px, rig.walk_pz) = (rig.x, rig.z);
        (rig.walk_ex, rig.walk_ez) = (gx, gz);
        rig.walk_down = pose == SIT;
        // (Into a shower with a door, or out of it as the use ends: once it has slid open.)
        let shower = if pose != STAND {
            None
        } else if let Some(u) = use_obj {
            Some(u.clone())
        } else if rig.toweled >= 0.0 && rig.shower.is_some() {
            rig.shower.clone()
        } else {
            rig.use_obj.clone()
        };
        let door = shower.as_ref().and_then(|s| A::walk_wait(&s.def));
        rig.walk_wait = match &door {
            None => 0.0,
            Some(d) => {
                if use_obj.is_some() {
                    d.in_
                } else {
                    d.out
                }
            }
        };
        let seat = if pose == SIT {
            self.object_at(gx, gz).or_else(|| use_obj.cloned())
        } else {
            None
        };
        (rig.via_x, rig.via_z) = match &seat {
            Some(s) if s.built_in => corner_of(s, gx, gz, yaw, rig.x, rig.z),
            _ => (f64::NAN, f64::NAN),
        };
        if let (Some(door), Some(shower)) = (door, shower) {
            // (Through its doorway, in and out.)
            let f = (f64::from(shower.rot) * std::f64::consts::PI) / 2.0;
            let [right, ahead] = door.door;
            (rig.via_x, rig.via_z) = (
                shower.cx + f.cos() * right + f.sin() * ahead,
                shower.cz - f.sin() * right + f.cos() * ahead,
            );
        }
    }

    /// The way a resident walking in faces now: along the way (to its corner, then its end), NaN once there.
    pub(crate) fn walk_ahead(&self, rig: &SimRig) -> f64 {
        if rig.walk_s >= rig.walk_l {
            return f64::NAN;
        }
        let corner = !rig.via_x.is_nan()
            && rig.walk_s < (rig.via_x - rig.walk_x).hypot(rig.via_z - rig.walk_z);
        let (x, z) = if corner {
            (rig.via_x, rig.via_z)
        } else {
            (rig.walk_ex, rig.walk_ez)
        };
        let (dx, dz) = (x - rig.walk_px, z - rig.walk_pz);
        if dx.hypot(dz) > 0.05 {
            dx.atan2(dz)
        } else {
            f64::NAN
        }
    }

    /// Walking in: drawn where they stand while waiting, along the way to (`ex`, `ez`) while walking, there while
    /// turning to face that way; then done.
    pub(crate) fn walk_place(
        &self,
        set: &CharacterSet,
        rig: &mut SimRig,
        pl: &mut Placement,
        ex: f64,
        ez: f64,
        step: f64,
    ) {
        rig.walk_t += step;
        (rig.walk_ex, rig.walk_ez) = (ex, ez);
        let via = !rig.via_x.is_nan();
        let first = if via {
            (rig.via_x - rig.walk_x).hypot(rig.via_z - rig.walk_z)
        } else {
            0.0
        };
        rig.walk_l = if via {
            first + (ex - rig.via_x).hypot(ez - rig.via_z)
        } else {
            (ex - rig.walk_x).hypot(ez - rig.walk_z)
        };
        if rig.walk_t >= rig.walk_wait && rig.walk_s < rig.walk_l {
            let speed = set
                .clips
                .get("walk")
                .or_else(|| set.clips.get("idle"))
                .map_or(0.0, |c| c.speed);
            rig.walk_s = rig
                .walk_l
                .min(rig.walk_s + step * WALK_IN.pace * speed * rig.body.pelvis_scale * rig.scale);
        } else if rig.walk_s >= rig.walk_l {
            rig.walk_turn += step;
            if rig.walk_turn >= WALK_IN.turn || wrap_angle(rig.walk_yaw - rig.yaw).abs() < 0.05 {
                rig.walk_t = -1.0;
            }
        }
        crate::characters::rig::along_way(
            pl,
            rig.walk_x,
            rig.walk_z,
            rig.via_x,
            rig.via_z,
            ex,
            ez,
            if rig.walk_l > 0.0 {
                rig.walk_s / rig.walk_l
            } else {
                1.0
            },
        );
        (rig.walk_px, rig.walk_pz) = (pl.x, pl.z);
    }

    /// The size of `STEP_IN` entry `into` for this resident's height.
    fn step_fit(&self, rig: &SimRig, into: &'static StepIn) -> &'static StepBy {
        let h = rig.body.height * rig.scale;
        into.by
            .iter()
            .find(|b| h >= b.min)
            .or(into.by.last())
            .unwrap()
    }

    /// The way `rig` faces using `obj` up against it: its front, or (`sides`) the side of it they stand on.
    pub(crate) fn step_facing(&self, rig: &SimRig, obj: &PlacedObject, into: &StepIn) -> f64 {
        let f = (f64::from(obj.rot) * std::f64::consts::PI) / 2.0;
        if into.sides && (rig.x - obj.cx) * f.sin() + (rig.z - obj.cz) * f.cos() < 0.0 {
            wrap_angle(f + std::f64::consts::PI)
        } else {
            f
        }
    }

    /// The lane of `into`'s nearest where sim-core stood them that no one else using the same thing from that side has
    /// taken; NaN with every one taken, its middle without lanes.
    fn free_lane(&mut self, rig: &SimRig, into: &'static StepIn, obj: &PlacedObject) -> f64 {
        let Some(lanes) = &into.lanes else { return 0.0 };
        let f = self.step_facing(rig, obj, into);
        self.lanes_taken.clear();
        for r in self.sims.iter().flatten() {
            if r.id != rig.id
                && r.inside.is_some_and(|x| std::ptr::eq(x, into))
                && r.use_id == rig.use_id
                && wrap_angle(r.in_facing - f).abs() < 0.1
            {
                self.lanes_taken.push(r.in_lane);
            }
        }
        let across = (rig.x - obj.cx) * f.cos() - (rig.z - obj.cz) * f.sin();
        let mut best = f64::NAN;
        for &x in lanes {
            if !self.lanes_taken.contains(&x) && !((x - across).abs() >= (best - across).abs()) {
                best = x;
            }
        }
        best
    }

    /// The clips played using `into`: its sequence for the resident's height, or (`per_lane`) the one for their lane.
    fn step_seq(&mut self, rig: &SimRig, into: &'static StepIn, obj: &PlacedObject) -> Seq {
        let seq = &self.step_fit(rig, into).clips;
        let (true, Some(lanes)) = (into.per_lane, &into.lanes) else {
            return Seq::List(seq);
        };
        let lane = if rig.inside.is_some_and(|x| std::ptr::eq(x, into)) {
            rig.in_lane
        } else {
            self.free_lane(rig, into, obj)
        };
        let at = lanes.iter().position(|&l| l == lane).unwrap_or(0);
        self.lane_one(&seq[at % seq.len()])
    }

    /// Using a thing from inside or up against it (`STEP_IN`) from the tile in front: the root's forward offset and
    /// height, the clip and its rate.
    #[allow(clippy::too_many_arguments)]
    fn step_in(
        &mut self,
        set: &CharacterSet,
        rig: &mut SimRig,
        obj: &PlacedObject,
        into: &'static StepIn,
        key: &str,
        step: f64,
        dt: f64,
    ) -> (f64, f64, &'static str, f64) {
        if !rig.inside.is_some_and(|x| std::ptr::eq(x, into)) {
            rig.inside = Some(into);
            rig.in_t = 0.0;
            rig.out_t = -1.0;
            rig.in_facing = self.step_facing(rig, obj, into);
            rig.in_lane = self.free_lane(rig, into, obj);
        } else {
            rig.in_t += step;
        }
        let at = self.step_fit(rig, into).at;
        let f = rig.in_facing;
        let ahead = (rig.x - obj.cx) * f.sin() + (rig.z - obj.cz) * f.cos();
        let back = into.back.unwrap_or(0.0);
        let dist = ahead - at.to + back;
        let across = if into.lanes.is_some() {
            rig.in_lane - ((rig.x - obj.cx) * f.cos() - (rig.z - obj.cz) * f.sin())
        } else {
            0.0
        };
        let way = dist.hypot(across);
        let span = 0.3f64.max(way / STEP_IN_SPEED);
        let k = smooth(clamp(
            (rig.in_t - into.wait.unwrap_or(0.0)) / span,
            0.0,
            1.0,
        ));
        let fwd = -back * smooth(clamp(rig.in_t / 0.4, 0.0, 1.0)) + dist * k;
        let mut y = at.up.unwrap_or(0.0) * smooth(clamp((k - 0.35) / 0.3, 0.0, 1.0));
        if let Some(over) = into.over {
            y += over.h
                * smooth(clamp(
                    1.0 - (ahead - fwd - over.at).abs() / STEP_OVER,
                    0.0,
                    1.0,
                ));
            rig.in_over = [
                ((over.at - at.to) / 0.01f64.max(ahead - at.to)) as f32,
                over.h as f32,
                0.01f64.max(ahead - at.to) as f32,
            ];
        } else {
            rig.in_over = [0.0, 0.0, 1.0];
        }
        rig.in_dx = f.cos() * across * k;
        rig.in_dz = -f.sin() * across * k;
        // The key returned is the caller's (`put` copies it); `KEY` marks "as given".
        if k <= 0.0 {
            let waits = into.wait.is_some_and(|w| w != 0.0) || into.per_lane;
            return (fwd, y, if waits { "idle" } else { KEY }, 1.0);
        }
        if k >= 1.0 || way < 0.05 {
            if rig.cur.key == key || self.in_turn(rig, into) {
                return (fwd, y, KEY, 1.0);
            }
            rig.step_time = 0.0;
            return (fwd, y, "idle", 1.0);
        }
        let legs = rig.body.pelvis_scale * rig.scale;
        let speed = set.clips.get("walk").map_or(0.0, |c| c.speed);
        let rate = if dt > 0.0 {
            ((way / span) * (step / dt)) / (speed * legs)
        } else {
            1.0
        };
        (
            fwd,
            y,
            "walk",
            clamp(rate, 0.35, GAIT_MAX_RATE) * if dist < -across.abs() { -1.0 } else { 1.0 },
        )
    }

    /// Whether `rig`, stepped in to `into`, may start its round (`StepIn.per_lane`): not while another's round is past
    /// `LANE_SYNC` s into it.
    fn in_turn(&self, rig: &SimRig, into: &'static StepIn) -> bool {
        if !into.per_lane {
            return true;
        }
        for r in self.sims.iter().flatten() {
            if r.id == rig.id
                || !r.inside.is_some_and(|x| std::ptr::eq(x, into))
                || r.use_id != rig.use_id
                || wrap_angle(r.in_facing - rig.in_facing).abs() > 0.1
                || !self.lane_seq.contains_key(&r.cur.key)
            {
                continue;
            }
            let Some(c) = &r.cur.clip else { continue };
            if r.cur.time % c.duration > LANE_SYNC {
                return false;
            }
        }
        true
    }

    /// Where a resident using a thing from inside is drawn, and stepping out: from there to where they are now.
    pub(crate) fn step_place(&self, rig: &mut SimRig, pl: &mut Placement, step: f64) {
        if rig.inside.is_some() {
            pl.x += rig.in_dx;
            pl.z += rig.in_dz;
            (rig.in_x, rig.in_y, rig.in_z) = (pl.x, pl.y, pl.z);
            return;
        }
        if rig.out_t < 0.0 {
            return;
        }
        let k = smooth(clamp((rig.out_t - rig.out_wait) / STEP_OUT_S, 0.0, 1.0));
        let [rim, high, way] = rig.in_over.map(f64::from);
        pl.x = lerp(rig.in_x, pl.x, k);
        pl.y = lerp(rig.in_y, pl.y, k)
            + high * smooth(clamp(1.0 - ((k - rim).abs() * way) / STEP_OVER, 0.0, 1.0));
        pl.z = lerp(rig.in_z, pl.z, k);
        rig.out_t = if k < 1.0 { rig.out_t + step } else { -1.0 };
    }

    /// Standing free this frame, so that a wide turn can step round (`turn_on_spot`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stands_free(
        &self,
        rig: &SimRig,
        i: usize,
        pose: f64,
        moving: bool,
        social: i32,
        use_obj: Option<&Rc<PlacedObject>>,
        appeared: bool,
    ) -> bool {
        if pose != STAND
            || moving
            || appeared
            || self.force.is_some()
            || self.mounting.is_some()
            || rig.body.stage == "baby"
            || self.held_by[i] >= 0
        {
            return false;
        }
        if rig.walk_t >= 0.0
            || rig.inside.is_some()
            || rig.out_t >= 0.0
            || use_obj.is_some_and(|u| u.stand.is_some())
            || rig.rising
            || rig.from_bed
            || rig.rise_k < 1.0
        {
            return false;
        }
        if rig.cuddle_t >= 0.0 || rig.lift_w > 0.0 || !rig.face_x.is_nan() {
            return false;
        }
        let s = social as u32;
        if s == anim::HUG || s == anim::KISS || s == anim::FIGHT {
            return false;
        }
        if f64::from(rig.last_pose) != STAND
            || self.is_rising(&rig.cur.key)
            || rig.cur.key.starts_with("bunk")
        {
            return false;
        }
        true
    }

    /// Seated on a chair that faces a table (`tables`): how far it is pulled in now (m), easing in once they are
    /// `settled`, at once when drawn afresh (`TUCK`).
    pub(crate) fn tuck_in(
        &self,
        rig: &mut SimRig,
        obj: Option<&PlacedObject>,
        seat: &S::Seat,
        settled: bool,
        step: f64,
        fresh: bool,
    ) -> f64 {
        let id = obj.and_then(|o| self.seat_ids.get(&(o as *const PlacedObject)).copied());
        let room = id.and_then(|id| self.tables.get(&id));
        if id.map_or(-1, |v| v as i32) != rig.tuck_seat {
            rig.tuck = 0.0;
        }
        rig.tuck_seat = id.map_or(-1, |v| v as i32);
        let mut goal = 0.0;
        rig.tuck_far = false;
        rig.tuck_low = false;
        if let (Some(obj), Some(room)) = (obj, room)
            && settled
            && !seat.back
            && room.top > seat.h
            && room.top - seat.h <= TUCK.rise
        {
            use crate::objects::{furthest_ahead, nearest_ahead};
            let s = (rig.body.height * rig.scale) / CLIP_HEIGHT;
            rig.tuck_low = room.top - seat.h < crate::characters::clips::low::LOW_TOP * s;
            let yaw = (f64::from(obj.rot) * std::f64::consts::PI) / 2.0;
            let (dx, dz) = (rig.x - obj.cx, rig.z - obj.cz);
            let right = dx * yaw.cos() - dz * yaw.sin();
            let hips = dx * yaw.sin() + dz * yaw.cos() + seat.fwd;
            let edge = nearest_ahead(room, right, 0.12 * s, room.top - 0.04, room.top + 0.01);
            let middle = (edge
                + furthest_ahead(room, right, 0.12 * s, room.top - 0.04, room.top + 0.01))
                / 2.0;
            let knees = nearest_ahead(
                room,
                right,
                0.16 * s,
                TUCK.toe_up,
                seat.h + TUCK.knee_up * s,
            );
            let toes = nearest_ahead(room, right, 0.16 * s, 0.0, TUCK.toe_up);
            let most = (edge - TUCK.edge * s)
                .min(knees.min(middle) - TUCK.knees * s - TUCK.clear)
                .min(toes - TUCK.toes * s - TUCK.clear)
                - hips;
            if edge.is_finite() {
                goal = clamp(most, 0.0, TUCK.max);
            }
            rig.tuck_far = edge.is_finite() && edge - hips - goal > TUCK.far * s;
        }
        rig.tuck = if fresh {
            goal
        } else {
            rig.tuck + (goal - rig.tuck) * (step * TUCK.rate).min(1.0)
        };
        rig.tuck
    }

    pub(crate) fn start(
        &mut self,
        set: &mut CharacterSet,
        rig: &mut SimRig,
        key: &str,
        fade: f64,
        rate: f64,
        repeat: bool,
        root_y: f64,
        root_fwd: f64,
        pitch: f64,
    ) {
        let mut fade = fade;
        let clip = clip_of(set, key);
        if rig.w < 1.0 && rig.prev.clip.is_some() {
            // A fade cut short: the fading-out player holds the pose the blend had reached and fades out of that.
            let w = smooth(rig.w);
            let held_y = lerp(rig.prev.root_y, rig.cur.root_y, w);
            let held_fwd = lerp(rig.prev.root_fwd, rig.cur.root_fwd, w);
            let held_pitch = lerp(rig.prev.root_pitch, rig.cur.root_pitch, w);
            let at = if rig.prev.frame.is_some() || rig.cur.frame.is_some() {
                Some(self.framed(rig, w))
            } else {
                None
            };
            self.hold_fade(set, rig);
            rig.prev.root_y = held_y;
            rig.prev.root_fwd = held_fwd;
            rig.prev.root_pitch = held_pitch;
            if at.is_some() {
                rig.prev.frame = at;
            }
        } else {
            copy_player(&rig.cur, &mut rig.prev);
        }
        let same_loop = rig.cur.key == key && clip.looped;
        // Walking into a jog and back: in step.
        let in_step = match &rig.cur.clip {
            Some(c) if is_gait(key) && is_gait(&rig.cur.key) => {
                ((rig.cur.time / c.duration) % 1.0) * clip.duration
            }
            _ => -1.0,
        };
        // Into a gait from standing, and out of one (`stride`): the feet where they are put.
        let stepping = rig.stride.kind != 0 && rig.w < 1.0;
        let set_off = is_gait(key) && !is_gait(&rig.cur.key) && rig.cur.clip.is_some();
        let halt = (is_gait(&rig.cur.key) || stepping) && !is_gait(key);
        rig.stride.kind = 0;
        rig.cur.clip = Some(clip.clone());
        put(&mut rig.cur.key, key);
        rig.cur.time = if same_loop {
            rig.cur.time
        } else if in_step >= 0.0 {
            in_step
        } else if key == "idle" || key == "sit" || key == BABY_LIE_ASLEEP || key == BABY_LIE_AWAKE {
            (rig.seed * 7.0) % clip.duration
        } else {
            0.0
        };
        rig.cur.rate = rate;
        rig.cur.repeat = repeat;
        rig.cur.root_y = root_y;
        rig.cur.root_fwd = root_fwd;
        rig.cur.root_pitch = pitch;
        let body = rig.body.clone();
        if rig.prev.clip.is_none() {
            copy_player(&rig.cur, &mut rig.prev);
        } else if set_off && body.stage != "baby" {
            // The gait takes the feet up where the pose before it has them, the legs first.
            sample_player(set, &rig.prev, &mut self.q_b, &mut self.p_b);
            ankles(set, &body, &self.q_b, &self.p_b, &mut self.feet_a);
            let mut on = [0f32; 2];
            let phase = gait_phase(
                &mut self.stride_cache,
                set,
                &body,
                &clip,
                &self.feet_a,
                &mut on,
            );
            self.feet_b[0] = on[0];
            self.feet_b[1] = on[1];
            rig.cur.time = ((phase + STRIDE.lead + 1.0) % 1.0) * clip.duration;
            // (Shorter on shorter legs, whose first step is sooner over.)
            fade *= clamp(body.pelvis_scale * rig.scale, 0.5, 1.0);
            stride_start(&mut rig.stride, on[0] as usize, f64::from(on[1]), fade);
        } else if halt && body.stage != "baby" {
            // The gait stops with the body, and the feet step to where the new pose has them one at a time.
            sample_player(set, &rig.prev, &mut self.q_b, &mut self.p_b);
            sample_player(set, &rig.cur, &mut self.q_c, &mut self.p_c);
            ankles(set, &body, &self.q_b, &self.p_b, &mut self.feet_a);
            ankles(set, &body, &self.q_c, &self.p_c, &mut self.feet_b);
            let b = &body.rest_t;
            let len = |j: usize| {
                (0..3)
                    .map(|c| f64::from(b[j * 3 + c]).powi(2))
                    .sum::<f64>()
                    .sqrt()
            };
            let legs = len(self.b.calf_l) + len(self.b.foot_l);
            fade = stride_stop(
                &mut rig.stride,
                &mut self.stride_cache,
                set,
                &body,
                &self.feet_a,
                &self.feet_b,
                legs,
                fade,
            );
            if rig.stride.kind != 0 {
                rig.prev.rate = 0.0;
            }
        }
        rig.w = 0.0;
        rig.fade_rate = 1.0 / 0.05f64.max(fade);
    }

    /// `rig`'s `prev` takes over from its `cur` holding the pose their fade had reached (`fade_into`).
    fn hold_fade(&mut self, set: &CharacterSet, rig: &mut SimRig) {
        sample_player(set, &rig.prev, &mut self.q_b, &mut self.p_b);
        sample_player(set, &rig.cur, &mut self.q_c, &mut self.p_c);
        fade_into(
            &mut self.fade_weights,
            &self.b,
            rig,
            &mut self.q_b,
            &mut self.p_b,
            &self.q_c,
            &self.p_c,
        );
        // (Over a start or a stop the legs are put where the feet stand and step, `leg_pin`: held as drawn.)
        if rig.stride.kind != 0 && rig.stride.held {
            reset_additive(&mut self.pin_add);
            let place = rig.stride.place;
            let body = rig.body.clone();
            let w = rig.w;
            leg_pin(
                set,
                &body,
                &mut rig.stride,
                w,
                &self.q_b,
                &self.p_b,
                &self.q_c,
                &self.p_c,
                &mut self.pin_add,
                &place,
            );
            leg_bake(set, &mut self.q_b, &mut self.pin_add);
        }
        copy_player(&rig.cur, &mut rig.prev);
        freeze_player(&mut rig.prev, &self.q_b, &self.p_b);
    }

    /// `prev` takes over from `cur` holding the pose their blend at `w` (smoothed) had reached.
    fn hold(&mut self, set: &CharacterSet, prev: &mut Player, cur: &Player, w: f64) {
        sample_player(set, prev, &mut self.q_b, &mut self.p_b);
        sample_player(set, cur, &mut self.q_c, &mut self.p_c);
        let pc = self.p_c;
        blend_into(&mut self.q_b, &mut self.p_b, &self.q_c, &pc, w, None);
        copy_player(cur, prev);
        freeze_player(prev, &self.q_b, &self.p_b);
    }
}

/// `step_in`'s "the key it was given".
pub(crate) const KEY: &str = "\u{0}";

/// The upper bunk's frame (`BUNK_LADDER`): its slot, facing the foot end.
fn bed_frame(bed: &PlacedObject) -> Frame {
    let f = (f64::from(bed.rot) * std::f64::consts::PI) / 2.0;
    Frame {
        x: bed.cx + f.cos() * 0.02,
        z: bed.cz - f.sin() * 0.02,
        yaw: f,
    }
}

/// The corner beside a built-in chair that a step to or from a tile behind it goes round; NaN with the tile not behind it.
pub(crate) fn corner_of(
    obj: &PlacedObject,
    sx: f64,
    sz: f64,
    yaw: f64,
    tx: f64,
    tz: f64,
) -> (f64, f64) {
    let (fx, fz) = (yaw.sin(), yaw.cos());
    let (rx, rz) = (fz, -fx);
    if (tx - sx) * fx + (tz - sz) * fz > -0.25 {
        return (f64::NAN, f64::NAN);
    }
    let sgn = |v: f64| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            0.0
        }
    };
    let mut side = sgn((sx - obj.cx) * rx + (sz - obj.cz) * rz);
    if side == 0.0 {
        side = sgn((tx - sx) * rx + (tz - sz) * rz);
    }
    if side == 0.0 {
        side = 1.0;
    }
    (sx + rx * side * WALK_IN.side, sz + rz * side * WALK_IN.side)
}

/// The use of a thing used from inside is over: back out to the tile in front after its `out` seconds; none when drawn afresh.
fn step_out(rig: &mut SimRig, fresh: bool) {
    rig.out_t = if fresh { -1.0 } else { 0.0 };
    rig.out_wait = rig.inside.and_then(|s| s.out).unwrap_or(0.0);
    rig.inside = None;
}

/// Off the chair pulled up to a table: it is pushed back as they rise; how far in it still is while they do.
fn tuck_out(rig: &mut SimRig, key: &str, step: f64) -> f64 {
    if rig.tuck_seat < 0 {
        return 0.0;
    }
    rig.tuck *= 1.0 - (step * TUCK.back).min(1.0);
    if rig.tuck < 0.002 {
        (rig.tuck, rig.tuck_seat) = (0.0, -1);
    }
    if key == "standUp" { rig.tuck } else { 0.0 }
}
