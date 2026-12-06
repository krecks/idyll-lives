//! The procedural layers on top of the clips (residents.ts `procedural`, `activityPose` and the legs' fits).

use super::frame::{LIE, SIT, STAND};
use super::*;
use crate::char_socials::{AIM, EMBRACE, KISS_FIT, anim};
use crate::char_vehicles::Cranks;
use crate::characters::actions::{CROUCH_SHOULDER, gait_sway, hugged, level_gaze};
use crate::characters::body_language::{Freedom, bearing};
use crate::characters::cuddles::cuddle_pose;
use crate::characters::expressions::{RELAX_ARMS, STANCE_SKIRT};
use crate::characters::pose::add_rotation;
use crate::characters::rig::{lie_back, shoulder_drop, wrap_angle};
use crate::characters::seat_fit::{LegSide, SEAT_FIT, feet_down, leg_turn, perch, seat_size};
use crate::characters::seats::{
    self as S, BENCH_HIP, BENCH_KNEE, FEET_UP, LEGS_OUT_DROP, PEDAL, REST_BACK, SLING, Seat,
    SeatPedals, Sling, sling_top,
};
use crate::characters::turns::is_turn;
use client_base::noise::{clamp, hash_int, smooth};

impl<V: ResidentView> Characters<V> {
    /// Look-at, flirting, kissing and hugging at the partner's height, punches aimed at theirs, on top of the clips.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn procedural(
        &mut self,
        set: &mut CharacterSet,
        rig: &mut SimRig,
        i: usize,
        social: i32,
        role: i32,
        partner: Option<usize>,
        pose: f64,
        moving: bool,
        time: f64,
        dt: f64,
    ) {
        let b = self.b;
        // Look at the conversation partner (head and neck turn, limited).
        let mut want_yaw = 0.0;
        let mut want_pitch = 0.0;
        let dir = rig.dir.clone();
        let still = dir.as_ref().is_some_and(|d| d.still);
        let h = |v: &Vec<f32>, k: usize| f64::from(v[k]);
        let partner_rig = partner
            .and_then(|p| self.sims.get(p))
            .and_then(|r| r.as_deref());
        if let Some(l) = dir.as_ref().and_then(|d| d.look_at) {
            // Directed: the head turns partway towards the point (the eyes do the rest).
            let dx = l.x - h(&self.heads, i * 3);
            let dz = l.z - h(&self.heads, i * 3 + 2);
            let dy = l.y - h(&self.heads, i * 3 + 1);
            want_yaw = clamp(wrap_angle(dx.atan2(dz) - rig.yaw), -1.1, 1.1) * 0.45;
            want_pitch = clamp(-dy.atan2(dx.hypot(dz)), -0.4, 0.4) * 0.45;
        } else if still {
            // Portraits: straight ahead.
        } else if social != 0
            && let Some(p) = partner_rig.filter(|p| p.visible)
            && pose != LIE
        {
            let audience = rig
                .audience
                .and_then(|a| self.sims.get(a as usize))
                .and_then(|r| r.as_deref())
                .filter(|a| a.visible);
            let ph = audience.unwrap_or(p).id as usize * 3;
            let dx = h(&self.heads, ph) - h(&self.heads, i * 3);
            let dz = h(&self.heads, ph + 2) - h(&self.heads, i * 3 + 2);
            let dy = h(&self.heads, ph + 1) - h(&self.heads, i * 3 + 1);
            want_yaw = clamp(wrap_angle(dx.atan2(dz) - rig.yaw), -1.1, 1.1);
            want_pitch = clamp(-dy.atan2(dx.hypot(dz)), -0.4, 0.4);
        } else if !moving && pose != LIE && self.force.is_none() && rig.cuddle_t < 0.0 {
            // Idle glances.
            let g = (time / 3.7 + rig.seed * 5.0).floor();
            want_yaw = (hash_int(g * 13.0 + i as f64) - 0.5)
                * 0.9
                * if hash_int(g * 5.0 + i as f64) < 0.5 {
                    1.0
                } else {
                    0.0
                };
        }
        let f = if still { 1.0 } else { 1.0 - (-dt * 5.0).exp() };
        rig.look_yaw += (want_yaw - rig.look_yaw) * f;
        rig.look_pitch += (want_pitch - rig.look_pitch) * f;
        let add = &mut self.add;
        if rig.look_yaw.abs() > 1e-3 {
            add_rotation(add, b.neck_01, 0.0, 1.0, 0.0, rig.look_yaw * 0.4);
            add_rotation(add, b.head, 0.0, 1.0, 0.0, rig.look_yaw * 0.6);
        }
        if rig.look_pitch.abs() > 1e-3 {
            add_rotation(add, b.head, 1.0, 0.0, 0.0, rig.look_pitch * 0.7);
        }

        let rest = self.force.as_deref() == Some("rest");
        if pose != LIE && !rest {
            // Elders stoop: the upper back rounds, the head lifts to look ahead.
            if rig.stoop > 0.0 {
                add_rotation(&mut self.add, b.spine_03, 1.0, 0.0, 0.0, 0.2 * rig.stoop);
                add_rotation(&mut self.add, b.neck_01, 1.0, 0.0, 0.0, 0.08 * rig.stoop);
                add_rotation(&mut self.add, b.head, 1.0, 0.0, 0.0, -0.12 * rig.stoop);
            }
            self.stance(rig, pose, moving, dt);
            // Walking: women's hips sway more, the chest countering it; one roll each way per stride.
            let walk = if rig.cur.key == "walk" {
                Some(&rig.cur)
            } else if rig.prev.key == "walk" && rig.w < 1.0 && rig.prev.frozen.is_none() {
                Some(&rig.prev)
            } else {
                None
            };
            let is_cur = rig.cur.key == "walk";
            let walk_w = (if is_cur {
                smooth(rig.w)
            } else {
                1.0 - smooth(rig.w)
            }) * gait_sway(&rig.body.family).unwrap_or(0.0);
            let mut hip_lift = 0.0;
            if let Some(walk) = walk
                && let Some(c) = &walk.clip
                && walk_w > 0.0
            {
                let roll = ((walk.time / c.duration) * std::f64::consts::PI * 2.0).sin() * walk_w;
                let add = &mut self.add;
                add_rotation(add, b.pelvis, 0.0, 0.0, 1.0, roll);
                add_rotation(add, b.spine_02, 0.0, 0.0, 1.0, -roll * 0.7);
                add_rotation(add, b.spine_03, 0.0, 0.0, 1.0, -roll * 0.4);
                // The legs stay as the clip has them, under the hips; the body up by the standing leg's drop.
                add_rotation(add, b.thigh_l, 0.0, 0.0, 1.0, -roll);
                add_rotation(add, b.thigh_r, 0.0, 0.0, 1.0, -roll);
                hip_lift =
                    (f64::from(rig.body.rest_t[b.thigh_l * 3]) * roll.sin()).abs() * rig.scale;
            }
            rig.hip_lift = hip_lift;
            // A hand on a door's handle: the right arm out and across to the handle's height.
            let door = if moving && rig.carry_t < 0.0 && rig.lift_w <= 0.0 {
                rig.door_hand
            } else {
                0.0
            };
            let add = &mut self.add;
            if door > 0.01 {
                add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, -0.16 * door);
                add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -1.02 * door);
                add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.32 * door);
                add_rotation(add, b.spine_03, 0.0, 1.0, 0.0, -0.07 * door);
            }
            if !still {
                // Breathing (quicker when worked up) and a faint sway of the head.
                let s = social as u32;
                let rate = if s == anim::ARGUE || s == anim::FIGHT || moving {
                    2.2
                } else {
                    1.55
                };
                let breath = (time * rate + rig.seed * 6.0).sin();
                add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, -0.014 * breath);
                add_rotation(add, b.spine_03, 1.0, 0.0, 0.0, -0.008 * breath);
                add_rotation(
                    add,
                    b.head,
                    1.0,
                    0.0,
                    0.0,
                    0.012 * breath + 0.012 * (time * 0.53 + rig.seed * 11.0).sin(),
                );
                add_rotation(
                    add,
                    b.head,
                    0.0,
                    1.0,
                    0.0,
                    0.018 * (time * 0.37 + rig.seed * 17.0).sin(),
                );
            }
        }
        // (A refused hug or kiss plays its own clips: nobody leans in or holds anyone.)
        let refused = rig.cur.key == "refuse" || rig.cur.key == "rebuffed";
        if !rest {
            self.body_language(set, rig, i, social, pose, moving, refused, dt);
        }
        let partner_rig = partner
            .and_then(|p| self.sims.get(p))
            .and_then(|r| r.as_deref());
        let add = &mut self.add;
        match social as u32 {
            anim::FLIRT => {
                // A head tilt and a sway of the hips for the one listening (the flirt's own clip has its own).
                if rig.cur.key != "flirt" {
                    add_rotation(add, b.head, 0.0, 0.0, 1.0, 0.16 + (time * 1.7).sin() * 0.04);
                    add_rotation(add, b.pelvis, 0.0, 0.0, 1.0, (time * 1.3).sin() * 0.04);
                }
            }
            anim::KISS if !refused => {
                // To the other's lips at any two heights: the taller bends and bows the head, the shorter lifts the face.
                let dh = partner_rig.map_or(0.0, |p| {
                    rig.body.height * rig.scale - p.body.height * p.scale
                });
                let taller = dh > 0.01 || (dh.abs() <= 0.01 && role == 1);
                let up = dh.max(0.0);
                let down = (-dh).max(0.0);
                let k = KISS_FIT;
                add_rotation(
                    add,
                    b.spine_02,
                    1.0,
                    0.0,
                    0.0,
                    k.lean + k.most.min(up * k.bend),
                );
                add_rotation(
                    add,
                    b.spine_03,
                    1.0,
                    0.0,
                    0.0,
                    k.most.min(up * k.bend) * 0.5 - k.most.min(down * k.lift) * 0.3,
                );
                add_rotation(
                    add,
                    b.neck_01,
                    1.0,
                    0.0,
                    0.0,
                    k.most.min(up * k.nod) - k.most.min(down * k.lift),
                );
                add_rotation(
                    add,
                    b.head,
                    0.0,
                    0.0,
                    1.0,
                    if role == 1 { 0.22 } else { -0.22 },
                );
                add_rotation(
                    add,
                    b.head,
                    1.0,
                    0.0,
                    0.0,
                    0.1 - k.most.min(down * k.lift) * 0.5,
                );
                if taller {
                    hug_arms(add, &b, k.waist, time + f64::from(role) / 1.5, k.waist_wrap);
                } else {
                    hug_arms(add, &b, k.neck, time + f64::from(role) / 1.5, k.neck_wrap);
                }
            }
            anim::HUG if !refused => {
                // Bent down over a smaller one (a child), the arms lowered to go round them.
                let drop = shoulder_drop(rig, partner_rig);
                add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, 0.1 + drop * EMBRACE.bend);
                add_rotation(add, b.spine_03, 0.0, 0.0, 1.0, -EMBRACE.aside);
                add_rotation(add, b.head, 0.0, 1.0, 0.0, 0.5);
                hug_arms(
                    add,
                    &b,
                    EMBRACE
                        .low
                        .max((if role == 1 { 1.3 } else { 1.05 }) - drop * EMBRACE.lower),
                    time + f64::from(role) / 1.5,
                    EMBRACE.wrap + drop * EMBRACE.wrap_small,
                );
            }
            anim::ARGUE => add_rotation(add, b.spine_03, 1.0, 0.0, 0.0, 0.08),
            anim::FIGHT => {
                if role == 1 {
                    // Attacker: leans into punches aimed at the other's head.
                    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, 0.15);
                    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, 0.1);
                    let drop = partner_rig.map_or(0.0, |p| {
                        (rig.body.height * rig.scale - p.body.height * p.scale) * AIM.head
                    });
                    let angle = clamp(drop.atan2(AIM.reach * rig.scale), -AIM.most, AIM.most);
                    let bend = if angle > 0.0 {
                        angle * AIM.bend
                    } else {
                        angle * AIM.straighten
                    };
                    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, bend * 0.5);
                    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, bend * 0.5);
                    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, angle - bend);
                    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, angle - bend);
                } else {
                    // Defender: flinch back, forearms up to guard the face.
                    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, -0.12);
                    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -0.45);
                    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -0.45);
                    add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -1.5);
                    add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -1.5);
                }
            }
            _ => {}
        }
        let dir_clip = dir.as_ref().is_some_and(|d| d.clip.is_some());
        if social == 0 && self.force.is_none() && !dir_clip {
            self.activity_pose(rig, pose, time);
        }
        if (rig.reach_w > 0.0 || rig.hold_w > 0.0) && pose == STAND && self.force.is_none() {
            cuddle_pose(&mut self.add, &set.bone, rig, time);
        }
        // Lying: a bench press, or resting.
        if pose == LIE && rig.cur.key == "lie" && rig.tag == "lift" {
            if let Some(feet) = rig
                .bed
                .as_ref()
                .and_then(|bd| S::beds().get(&bd.def))
                .and_then(|bd| bd.feet)
            {
                self.bench_legs(rig, feet);
            }
            let press = 0.5 - 0.5 * (time * 2.2 + rig.seed * 6.0).cos();
            let add = &mut self.add;
            for (ua, la, sgn) in [
                (b.upperarm_l, b.lowerarm_l, 1.0),
                (b.upperarm_r, b.lowerarm_r, -1.0),
            ] {
                add_rotation(add, ua, 0.0, 0.0, 1.0, sgn * 0.55);
                add_rotation(add, ua, 1.0, 0.0, 0.0, -1.2 - press * 0.1);
                add_rotation(add, la, 1.0, 0.0, 0.0, -1.4 + press * 1.3);
            }
        } else if pose == LIE && rig.cur.key == "lie" {
            // The head turns slowly to one side, each Sim its own way (asleep: deeper, less movement).
            let asleep = rig.tag == "sleep" || rig.tag == "nap";
            let head_turn = (rig.seed - 0.5)
                * 0.7
                * (if asleep { 1.0 } else { 1.5 })
                * if rig.sling.is_some() { 0.5 } else { 1.0 };
            add_rotation(
                &mut self.add,
                b.head,
                0.0,
                1.0,
                0.0,
                head_turn + (time * 0.2 + rig.seed * 8.0).sin() * 0.02,
            );
            if let Some(sl) = rig.sling {
                self.sling_pose(rig, &sl);
            } else if !asleep {
                let leg_shift = (time * 0.25 + rig.seed * 7.0).sin() * 0.03;
                add_rotation(&mut self.add, b.thigh_l, 1.0, 0.0, 0.0, leg_shift);
                add_rotation(&mut self.add, b.thigh_r, 1.0, 0.0, 0.0, -leg_shift);
            }
        }
        if let Some(p) = dir.as_ref().and_then(|d| d.pose.as_ref()) {
            p(&mut self.add, &set.bone, time);
        }
        self.animate_face(set, rig, i, social, role, partner, pose, moving, time, dt);
    }

    /// Body language for the Sim's emotion, as far as what they do leaves the body free.
    #[allow(clippy::too_many_arguments)]
    fn body_language(
        &mut self,
        set: &CharacterSet,
        rig: &mut SimRig,
        i: usize,
        social: i32,
        pose: f64,
        moving: bool,
        refused: bool,
        dt: f64,
    ) {
        let mut free = Freedom {
            posture: 0.0,
            arms: 0.0,
            head: 1.0,
        };
        let key = &rig.cur.key;
        let s = social as u32;
        if rig.dir.is_some() || rig.body.stage == "baby" || pose == LIE || self.force.is_some() {
            free.head = 0.0;
        } else if pose == SIT {
            free.posture = if key == "sit" || key == "sitTalk" {
                0.3
            } else {
                0.0
            };
        } else if self.mounting.is_some() {
            // (Riding: the hands on the grips.)
            free.posture = 0.3;
        } else if !(s == anim::HUG
            || s == anim::KISS
            || s == anim::FIGHT
            || refused
            || rig.cuddle_t >= 0.0
            || rig.lift_w > 0.0
            || self.held_by[i] >= 0
            || rig.inside.is_some()
            || (!moving
                && rig
                    .use_seq
                    .as_ref()
                    .is_some_and(|q| q.iter().any(|c| c == key))))
        {
            free.posture = 1.0;
            free.arms = if rig.upper_w > 0.05 { 0.0 } else { 1.0 };
        }
        let walking = key == "walk" && rig.cur.clip.is_some();
        let phase = if walking {
            (rig.cur.time / rig.cur.clip.as_ref().unwrap().duration) % 1.0
        } else {
            0.0
        };
        let ww = if walking { smooth(rig.w) } else { 0.0 };
        let emotion = usize::try_from(rig.emotion - 1)
            .ok()
            .and_then(|e| self.emotion_ids.get(e))
            .map_or("", String::as_str);
        bearing(
            &mut rig.bearing,
            emotion,
            free,
            phase,
            ww,
            dt,
            &mut self.add,
            &set.bone,
        );
    }

    /// Procedural layers for activities the clips only approximate: reclining, instruments, meditation, gazes at
    /// plants and trees, and exercise equipment.
    fn activity_pose(&mut self, rig: &mut SimRig, pose: f64, time: f64) {
        let b = self.b;
        let seed = rig.seed * 6.0;
        // (Standing up, the seated legs' fit fades out with the seated pose; it starts afresh on the next seat.)
        let on_floor = self.is_on_floor(&rig.cur.key);
        let rising = self.is_rising(&rig.cur.key);
        if pose == STAND && rig.cur.key == "standUp" {
            self.seat_legs_off(rig);
        } else {
            rig.seat_turn.fill(0.0);
        }
        let d = rig.use_def.as_str();
        let (cello, drum, pottery, sunrise, plain_gaze, hug) = (
            d.contains("cello"),
            d.contains("drum"),
            d == "potteryWheel",
            d.contains("sunrise"),
            !d.is_empty() && !level_gaze(d),
            hugged(d),
        );
        if pose == SIT && !rising {
            let seat = rig.use_obj.as_ref().map(|o| o.seat.clone());
            if on_floor {
                // (Cross-legged on the floor: the clip's legs.)
            } else if let Some(p) = seat.as_ref().and_then(|s| s.pedals.clone()) {
                self.pedal(rig, &p);
            } else if seat.as_ref().is_some_and(|s| s.legs_out) {
                self.legs_out(
                    rig,
                    seat.as_ref().and_then(|s| s.room).unwrap_or(f64::INFINITY),
                );
            } else if rig.feet_up {
                self.feet_up(rig);
            } else if rig.tag != "meditate" {
                let stretch = rig.tag == "relax" || rig.tag == "nap" || rig.tag == "watch";
                self.seat_legs(rig, stretch);
            }
            let add = &mut self.add;
            match rig.tag.as_str() {
                "sit" => {
                    if let Some(r) = seat.as_ref().and_then(|s| s.recline) {
                        recline(add, &b, r);
                    }
                }
                "relax" | "nap" | "watch" => {
                    if !on_floor {
                        if let Some(r) = seat.as_ref().and_then(|s| s.recline) {
                            recline(add, &b, r);
                        } else {
                            add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, -0.14);
                            add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.1);
                        }
                        add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -0.18);
                        add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 0.18);
                    }
                }
                "bath" => {
                    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, -0.3);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.2);
                    add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -0.95);
                    add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 0.95);
                    add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -0.15);
                    add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.15);
                }
                "toilet" => {
                    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, 0.3);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, -0.15);
                    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -0.15);
                    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -0.15);
                    add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, 0.1);
                    add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, 0.1);
                }
                "meditate" => {
                    let breath = (time * 0.8 + seed).sin() * 0.025;
                    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, 0.18 + breath);
                    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, -breath);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.06);
                    if !on_floor {
                        add_rotation(add, b.thigh_l, 0.0, 1.0, 0.0, -0.75);
                        add_rotation(add, b.thigh_r, 0.0, 1.0, 0.0, 0.75);
                        add_rotation(add, b.calf_l, 0.0, 0.0, 1.0, 1.25);
                        add_rotation(add, b.calf_r, 0.0, 0.0, 1.0, -1.25);
                        add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -0.4);
                        add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 0.4);
                        add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -0.3);
                        add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -0.3);
                        add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -0.1);
                        add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.1);
                    }
                }
                "read" => add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.18),
                "music" => {
                    if cello {
                        let bow = (time * 2.2 + seed).sin();
                        add_rotation(add, b.thigh_l, 0.0, 1.0, 0.0, -0.35);
                        add_rotation(add, b.thigh_r, 0.0, 1.0, 0.0, 0.35);
                        add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -0.95);
                        add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -0.25);
                        add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -1.3);
                        add_rotation(add, b.lowerarm_l, 0.0, 1.0, 0.0, 0.6);
                        add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -0.55);
                        add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 0.45 + bow * 0.12);
                        add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.9);
                        add_rotation(add, b.lowerarm_r, 0.0, 1.0, 0.0, -0.7 - bow * 0.45);
                        add_rotation(add, b.head, 0.0, 0.0, 1.0, 0.12);
                    } else if drum {
                        let l = (time * 9.0 + seed).sin().max(0.0);
                        let r = (time * 9.0 + seed + std::f64::consts::PI).sin().max(0.0);
                        add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -0.55 * l);
                        add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.55 * r);
                        add_rotation(add, b.head, 1.0, 0.0, 0.0, (time * 4.5).sin() * 0.05);
                    } else {
                        add_rotation(
                            add,
                            b.spine_02,
                            0.0,
                            0.0,
                            1.0,
                            (time * 1.1 + seed).sin() * 0.04,
                        );
                    }
                }
                "tinker" if pottery => {
                    add_rotation(add, b.thigh_l, 0.0, 1.0, 0.0, -0.55);
                    add_rotation(add, b.thigh_r, 0.0, 1.0, 0.0, 0.55);
                }
                _ => {}
            }
            return;
        }
        if pose != STAND {
            return;
        }
        let grip = rig
            .use_obj
            .as_ref()
            .and_then(|o| o.held.as_ref())
            .map(|h| h.grip);
        let motion = rig
            .use_obj
            .as_ref()
            .and_then(|o| o.stand)
            .and_then(|s| s.motion);
        let add = &mut self.add;
        match rig.tag.as_str() {
            "lift" => {
                if grip == Some(client_base::content_types_a::Grip::Pair) {
                    let l = 0.5 - 0.5 * (time * 2.4 + seed).cos();
                    let r = 0.5 - 0.5 * (time * 2.4 + seed + std::f64::consts::PI).cos();
                    add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, 0.12);
                    add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, -0.12);
                    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -0.1 - 0.15 * l);
                    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -0.1 - 0.15 * r);
                    add_rotation(add, b.lowerarm_l, 1.0, 0.0, 0.0, -0.35 - 1.6 * l);
                    add_rotation(add, b.lowerarm_r, 1.0, 0.0, 0.0, -0.35 - 1.6 * r);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.12);
                }
            }
            "relax" => {
                if let Some(hg) = hug {
                    // Hugging the teddy, crouched: the arms round its neck, the cheek on its head.
                    let shoulder = rig.body.height * rig.scale * CROUCH_SHOULDER;
                    add_rotation(add, b.head, 0.0, 1.0, 0.0, 0.5);
                    hug_arms(
                        add,
                        &b,
                        0.35 + 0.45 * clamp((hg.at + 0.35 - shoulder) / 0.3, 0.0, 1.0),
                        time,
                        0.95,
                    );
                }
            }
            "smell" => {
                add_rotation(add, b.spine_03, 1.0, 0.0, 0.0, 0.12);
                add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.3);
            }
            "admire" => {
                add_rotation(add, b.spine_03, 1.0, 0.0, 0.0, -0.08);
                add_rotation(add, b.neck_01, 1.0, 0.0, 0.0, -0.25);
                add_rotation(
                    add,
                    b.head,
                    1.0,
                    0.0,
                    0.0,
                    -0.4 + (time * 0.4 + seed).sin() * 0.05,
                );
            }
            "talk" | "look" | "listen" => {
                if plain_gaze {
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.2);
                }
            }
            "exercise" => {
                use client_base::content_types_a::StandMotion;
                if motion == Some(StandMotion::Bounce) {
                    let bb = (((rig.act_time * 1.6) % 1.0) * std::f64::consts::PI).sin();
                    add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -1.3 * bb);
                    add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 1.3 * bb);
                    let land = (0.45 - bb).max(0.0);
                    add_rotation(add, b.thigh_l, 1.0, 0.0, 0.0, -0.8 * land);
                    add_rotation(add, b.thigh_r, 1.0, 0.0, 0.0, -0.8 * land);
                    add_rotation(add, b.calf_l, 1.0, 0.0, 0.0, 1.6 * land);
                    add_rotation(add, b.calf_r, 1.0, 0.0, 0.0, 1.6 * land);
                    add_rotation(add, b.foot_l, 1.0, 0.0, 0.0, -0.8 * land);
                    add_rotation(add, b.foot_r, 1.0, 0.0, 0.0, -0.8 * land);
                } else if motion == Some(StandMotion::Buzz) {
                    let buzz = (time * 70.0).sin() * 0.012;
                    add_rotation(add, b.thigh_l, 1.0, 0.0, 0.0, -0.3);
                    add_rotation(add, b.thigh_r, 1.0, 0.0, 0.0, -0.3);
                    add_rotation(add, b.calf_l, 1.0, 0.0, 0.0, 0.6);
                    add_rotation(add, b.calf_r, 1.0, 0.0, 0.0, 0.6);
                    add_rotation(add, b.foot_l, 1.0, 0.0, 0.0, -0.3);
                    add_rotation(add, b.foot_r, 1.0, 0.0, 0.0, -0.3);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, buzz);
                } else if sunrise {
                    let up = smooth(0.5 - 0.5 * (time * 0.9 + seed).cos());
                    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -2.7 * up);
                    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -2.7 * up);
                    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, -0.12 * up);
                    add_rotation(add, b.head, 1.0, 0.0, 0.0, -0.2 * up);
                }
            }
            _ => {}
        }
    }

    /// Pedalling (content `seat.pedals`): each foot on its pedal, in time with the object's loop.
    fn pedal(&mut self, rig: &SimRig, pedals: &SeatPedals) {
        let Some(obj) = &rig.use_obj else { return };
        let ahead =
            (obj.cx - rig.x) * rig.yaw.sin() + (obj.cz - rig.z) * rig.yaw.cos() + pedals.fwd;
        let looped = if rig.use_id >= 0 {
            self.loop_of.as_ref().and_then(|l| l(f64::from(rig.use_id)))
        } else {
            None
        };
        let phase = looped.unwrap_or((rig.act_time / PEDAL.turn) % 1.0);
        self.pedal_at(rig, pedals.h, ahead, pedals.crank, phase);
    }

    /// Riding a bike: the feet on its pedals as its cranks have gone round, `seat` its saddle's place along it.
    pub(crate) fn pedal_ride(&mut self, rig: &SimRig, i: usize, cranks: &Cranks, seat: f64) {
        let phase = f64::from(self.crank_turn[i]) / (std::f64::consts::PI * 2.0);
        self.pedal_at(rig, cranks.h, cranks.x - seat, cranks.len, phase);
    }

    /// The feet on pedals turning round an axle `h` m up and `ahead` m in front, on cranks `crank` m long.
    fn pedal_at(&mut self, rig: &SimRig, h: f64, ahead: f64, crank: f64, phase: f64) {
        let Some(fits) = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get(&rig.cur.key))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let s = rig.scale;
        let w = smooth(rig.w);
        for (fit, thigh, calf, foot, half) in [
            (fits.l, b.thigh_l, b.calf_l, b.foot_l, 0.5),
            (fits.r, b.thigh_r, b.calf_r, b.foot_r, 0.0),
        ] {
            let a = (phase + half) * std::f64::consts::PI * 2.0;
            let y = h - crank * a.cos() + PEDAL.ankle[0] * s;
            let z = ahead - crank * a.sin() + PEDAL.ankle[1] * s;
            let turn = self.leg_to(&fit, (y - rig.cur.root_y) / s, (z - rig.cur.root_fwd) / s);
            add_rotation(&mut self.add, thigh, 1.0, 0.0, 0.0, turn[0] * w);
            add_rotation(&mut self.add, calf, 1.0, 0.0, 0.0, turn[1] * w);
            add_rotation(
                &mut self.add,
                foot,
                1.0,
                0.0,
                0.0,
                (-(turn[0] + turn[1]) * 0.75 + 0.15 * a.sin()) * w,
            );
        }
    }

    /// Sitting against a tree: the way to face, out from the trunk on its front or a side, whichever the sun's light
    /// falls towards; chosen as they sit down and kept.
    pub(crate) fn shade_side(&self, rig: &mut SimRig, tyaw: f64) -> f64 {
        if !rig.shade_yaw.is_nan() {
            return rig.shade_yaw;
        }
        let sun = self.sun_of.as_ref().and_then(|s| s());
        let len = sun.map_or(0.0, |(x, z)| x.hypot(z));
        let mut best = 0.0;
        if let Some((sx, sz)) = sun
            && len > 0.05
        {
            let towards = |turn: f64| ((tyaw + turn).sin() * sx + (tyaw + turn).cos() * sz) / len;
            for turn in [std::f64::consts::PI / 2.0, -std::f64::consts::PI / 2.0] {
                if towards(turn) > towards(best) + 0.3 {
                    best = turn;
                }
            }
        }
        rig.shade_yaw = wrap_angle(tyaw + best);
        rig.shade_yaw
    }

    /// On a deep seat (`Seat.front`), how far forward (m) the hips sit for the knees to clear its front.
    pub(crate) fn perch(&self, rig: &SimRig, seat: &Seat, sp: SeatFit) -> f64 {
        let fit = self.leg_fits.get(&rig.body.name).and_then(|m| m.get("sit"));
        let (Some(front), Some(fit)) = (seat.front, fit) else {
            return 0.0;
        };
        if seat.back || seat.along.is_some_and(|a| a != 0) || seat.legs_out || seat.pedals.is_some()
        {
            return 0.0;
        }
        let s = rig.scale;
        perch(
            &fit.l,
            sp.z,
            (front - seat.fwd) / s,
            seat_size(rig.body.height),
        ) * s
    }

    /// Seated: each foot down on the floor under the knee, the thigh sloping off the seat's front to reach it, the feet
    /// hanging where it can't; `stretch`: relaxing, the feet further out. Kept in `rig.seat_turn` for standing up.
    fn seat_legs(&mut self, rig: &mut SimRig, stretch: bool) {
        let fits = self.leg_fits.get(&rig.body.name);
        let Some(fit) = fits
            .and_then(|f| f.get(&rig.cur.key).or_else(|| f.get("sit")))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let s = rig.scale;
        let w = smooth(rig.w);
        let lift = rig.use_obj.as_ref().map_or(0.0, |o| o.lift);
        let floor = fit.ankle - (rig.cur.root_y - lift) / s;
        let out = if stretch {
            SEAT_FIT.stretch * seat_size(rig.body.height)
        } else {
            0.0
        };
        // A footrest: the ankles `REST_BACK` behind its front and as high over it as standing.
        let rest = rig.use_obj.as_ref().and_then(|o| o.seat.rest.clone());
        let rest_y = rest
            .as_ref()
            .map_or(0.0, |r| fit.ankle + (r[0] + lift - rig.cur.root_y) / s);
        let rest_z = rest.as_ref().map_or(0.0, |r| {
            (r[1] - REST_BACK * seat_size(rig.body.height) - rig.cur.root_fwd) / s
        });
        for (k, side, thigh, calf, foot) in [
            (0usize, fit.l, b.thigh_l, b.calf_l, b.foot_l),
            (4, fit.r, b.thigh_r, b.calf_r, b.foot_r),
        ] {
            let [mut y, mut z] = feet_down(&side, floor, out * if k != 0 { 0.85 } else { 1.0 });
            if rest.is_some()
                && y > floor + 0.01
                && (rest_y - side.hy).hypot(rest_z - side.hz) < side.l1 + side.l2 - 0.01
            {
                (y, z) = (rest_y, rest_z - if k != 0 { 0.02 } else { 0.0 });
            }
            let turn = self.leg_to(&side, y, z);
            let hang = if y > floor + 0.01 { 0.25 } else { 0.0 };
            rig.seat_turn[k] = turn[0] as f32;
            rig.seat_turn[k + 1] = turn[1] as f32;
            rig.seat_turn[k + 2] = (-(turn[0] + turn[1]) + hang) as f32;
            bend_leg(&mut self.add, &rig.seat_turn, k, thigh, calf, foot, w);
        }
    }

    /// Standing up from a seat: `seat_legs`' turns fading out with the seated pose.
    fn seat_legs_off(&mut self, rig: &SimRig) {
        let w = 1.0 - smooth(rig.w);
        if w <= 0.0 {
            return;
        }
        let b = self.b;
        let t = &rig.seat_turn;
        for (k, thigh, calf, foot) in [
            (0usize, b.thigh_l, b.calf_l, b.foot_l),
            (4, b.thigh_r, b.calf_r, b.foot_r),
        ] {
            bend_leg(&mut self.add, t, k, thigh, calf, foot, w);
            add_rotation(&mut self.add, thigh, 0.0, 0.0, 1.0, f64::from(t[k + 3]) * w);
        }
    }

    /// Lying on a bench to lift (`Bed.feet`), the feet down on the floor either side of it, `out` m from its middle.
    fn bench_legs(&mut self, rig: &mut SimRig, out: f64) {
        let Some(fit) = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get("lie"))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let s = rig.scale;
        let w = smooth(rig.w);
        let floor = fit.ankle + (rig.bed.as_ref().map_or(0.0, |bd| bd.lift) - rig.cur.root_y) / s;
        for (k, side, sx, thigh, calf, foot) in [
            (0usize, fit.l, -1.0, b.thigh_l, b.calf_l, b.foot_l),
            (4, fit.r, 1.0, b.thigh_r, b.calf_r, b.foot_r),
        ] {
            let vx = sx * (out / s - BENCH_HIP * seat_size(rig.body.height));
            let vy = -side.l1 * BENCH_KNEE;
            let across = vx.hypot(vy);
            let turn = self.leg_to(&side, side.hy - across, floor);
            rig.seat_turn[k] = turn[0] as f32;
            rig.seat_turn[k + 1] = turn[1] as f32;
            rig.seat_turn[k + 2] = -0.35;
            rig.seat_turn[k + 3] = vx.atan2(-vy) as f32;
            bend_leg(&mut self.add, &rig.seat_turn, k, thigh, calf, foot, w);
            add_rotation(
                &mut self.add,
                thigh,
                0.0,
                0.0,
                1.0,
                f64::from(rig.seat_turn[k + 3]) * w,
            );
        }
    }

    /// Legs out along the seat (a chaise): nearly straight, the heels on it, the toes up; in a short tub the knees up.
    fn legs_out(&mut self, rig: &SimRig, room: f64) {
        let Some(fits) = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get(&rig.cur.key))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let w = smooth(rig.w);
        let reach = room / rig.scale;
        add_rotation(&mut self.add, b.spine_01, 1.0, 0.0, 0.0, -0.2 * w);
        add_rotation(&mut self.add, b.spine_02, 1.0, 0.0, 0.0, -0.08 * w);
        add_rotation(&mut self.add, b.head, 1.0, 0.0, 0.0, 0.18 * w);
        for (fit, thigh, calf, foot, bend) in [
            (fits.l, b.thigh_l, b.calf_l, b.foot_l, 0.96),
            (fits.r, b.thigh_r, b.calf_r, b.foot_r, 0.93),
        ] {
            let turn = self.leg_to(
                &fit,
                fit.hy - LEGS_OUT_DROP,
                fit.hz + ((fit.l1 + fit.l2) * bend).min(reach),
            );
            add_rotation(&mut self.add, thigh, 1.0, 0.0, 0.0, turn[0] * w);
            add_rotation(&mut self.add, calf, 1.0, 0.0, 0.0, turn[1] * w);
            add_rotation(
                &mut self.add,
                foot,
                1.0,
                0.0,
                0.0,
                -(turn[0] + turn[1]) * 0.25 * w,
            );
        }
    }

    /// Whether a Sim sitting on `rig.use_obj` (playing `key`, its root at `root_y` and `root_fwd`) puts their feet up on
    /// a footstool, and where (`rig.feet_up`, `rig.feet`).
    pub(crate) fn footstool_for(
        &self,
        rig: &mut SimRig,
        key: &str,
        root_y: f64,
        root_fwd: f64,
    ) -> bool {
        let own = rig.use_obj.clone();
        let fit = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get(key))
            .map(|f| f.l);
        let Some(fit) = fit else { return false };
        if key != "sit"
            || self.footstools.is_empty()
            || own
                .as_ref()
                .is_some_and(|o| o.footstool.is_some() || o.seat.back)
            || rig.tuck > 0.01
            || S::NO_FEET_UP.contains(&rig.tag.as_str())
        {
            return false;
        }
        let s = rig.scale;
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        let hip_fwd = root_fwd + fit.hz * s;
        let hip_y = root_y + fit.hy * s;
        let legs = (fit.l1 + fit.l2) * s;
        let reach = hip_fwd.abs()
            + legs * FEET_UP.reach
            + (FEET_UP.slide - FEET_UP.edge).abs()
            + FEET_UP.side * 0.5;
        let mut best = f64::INFINITY;
        for o in &self.footstools {
            let f = o.footstool.unwrap();
            let dx = o.cx - rig.x;
            let dz = o.cz - rig.z;
            let r = reach + 2.0 * (f.hw + f.hd);
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let ahead = dx * fx + dz * fz;
            let right = dx * fz - dz * fx;
            let turn = rig.yaw - f.yaw;
            let along = turn.cos().abs() * f.hd + turn.sin().abs() * f.hw;
            let across = turn.sin().abs() * f.hd + turn.cos().abs() * f.hw;
            let near = ahead - along;
            if near <= hip_fwd || right.abs() > across + FEET_UP.side * 0.5 {
                continue;
            }
            let side = clamp(right, -(across - 0.12).max(0.0), (across - 0.12).max(0.0));
            let up = o.seat.h + FEET_UP.ankle * s - hip_y;
            let most = legs * FEET_UP.reach;
            if side.abs() > FEET_UP.side || up.abs() >= most {
                continue;
            }
            let out = (most * most - up * up - side * side).max(0.0).sqrt();
            let heel = (near + FEET_UP.heel.min(along)).min(hip_fwd + out + FEET_UP.slide);
            if heel < near + FEET_UP.edge || heel - hip_fwd < legs * FEET_UP.near {
                continue;
            }
            let slide = (heel - hip_fwd - out).max(0.0);
            if slide >= best {
                continue;
            }
            // Nobody sitting on it.
            if self.sims.iter().flatten().any(|r| {
                r.id != rig.id
                    && r.use_obj.as_ref().is_some_and(|u| Rc::ptr_eq(u, o))
                    && f64::from(r.last_pose) == SIT
            }) {
                continue;
            }
            best = slide;
            rig.feet = [
                (o.seat.h + FEET_UP.ankle * s) as f32,
                heel as f32,
                side as f32,
                slide as f32,
            ];
        }
        rig.feet_up = best < f64::INFINITY;
        rig.feet_up
    }

    /// Feet up on a footstool: the legs out to it, the heels on its top, turned towards it if it's to one side.
    fn feet_up(&mut self, rig: &mut SimRig) {
        let Some(fits) = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get(&rig.cur.key))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let w = smooth(rig.w);
        let s = rig.scale;
        let [ankle, heel, side, _] = rig.feet.map(f64::from);
        let y = (ankle - rig.cur.root_y) / s;
        let z = (heel - rig.cur.root_fwd - rig.approach) / s;
        let slouch = 0.08 + rig.approach * FEET_UP.slouch;
        add_rotation(&mut self.add, b.spine_01, 1.0, 0.0, 0.0, -slouch * w);
        add_rotation(&mut self.add, b.head, 1.0, 0.0, 0.0, slouch * 0.6 * w);
        for (k, fit, thigh, calf, foot) in [
            (0usize, fits.l, b.thigh_l, b.calf_l, b.foot_l),
            (4, fits.r, b.thigh_r, b.calf_r, b.foot_r),
        ] {
            let flat = (z - fit.hz).hypot(side / s);
            let t = self.leg_to(&fit, y, fit.hz + flat);
            rig.seat_turn[k] = t[0] as f32;
            rig.seat_turn[k + 1] = t[1] as f32;
            rig.seat_turn[k + 2] = (-(t[0] + t[1]) * 0.3) as f32;
            rig.seat_turn[k + 3] = 0.0;
            bend_leg(&mut self.add, &rig.seat_turn, k, thigh, calf, foot, w);
            add_rotation(
                &mut self.add,
                thigh,
                0.0,
                1.0,
                0.0,
                (side / s).atan2(z - fit.hz) * w,
            );
        }
    }

    /// Relaxed standing: over a skirt the hanging arms move out to clear it.
    fn stance(&mut self, rig: &mut SimRig, pose: f64, moving: bool, dt: f64) {
        let b = self.b;
        let standing = pose == STAND && !moving && (self.force.is_none() || self.force_stance);
        let arms = if standing
            && rig.skirt
            && (RELAX_ARMS.contains(&rig.cur.key.as_str()) || is_turn(&rig.cur.key))
            && !(rig.upper_w > 0.05)
            && rig.cuddle_t < 0.0
        {
            1.0
        } else {
            0.0
        };
        let still = rig.dir.as_ref().is_some_and(|d| d.still);
        rig.relax_arms += (arms - rig.relax_arms) * if still { 1.0 } else { (dt * 5.0).min(1.0) };
        let a = smooth(clamp(rig.relax_arms, 0.0, 1.0));
        if a > 1e-3 {
            add_rotation(&mut self.add, b.upperarm_l, 0.0, 0.0, 1.0, STANCE_SKIRT * a);
            add_rotation(
                &mut self.add,
                b.upperarm_r,
                0.0,
                0.0,
                1.0,
                -STANCE_SKIRT * a,
            );
        }
    }

    /// Turns a leg so its ankle reaches (`y`, `z`) (body space, scale 1): the thigh's and calf's rotations about x
    /// (float32, as the TS's `legAdd`).
    fn leg_to(&mut self, fit: &LegSide, y: f64, z: f64) -> [f64; 2] {
        let mut out = [0f64; 2];
        leg_turn(fit, y, z, &mut out);
        self.leg_add = [out[0] as f32, out[1] as f32];
        [f64::from(self.leg_add[0]), f64::from(self.leg_add[1])]
    }

    /// Lying in a hammock's sling: the root's height and forward offset that put the hips down in the dip with the back
    /// on the sling and, the upper body raised by `rig.sling_lift`, the head on the pillow. None without the body's fit.
    pub(crate) fn in_sling(
        &mut self,
        rig: &mut SimRig,
        sling: &Sling,
        lift: f64,
        fwd0: f64,
    ) -> Option<[f32; 2]> {
        let fit = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get("lie"))
            .copied()?;
        let s = rig.scale;
        let dy = (fit.head[0] - fit.spine[0]) * s;
        let dz = (fit.head[1] - fit.spine[1]) * s;
        let reach = dy.hypot(dz);
        let lean = dz.atan2(dy);
        let want = sling_top(sling, SLING.crown - sling.head)
            + lift
            + lie_back(rig)
            + fit.head[1] * s
            + SLING.pillow;
        let mut fwd = fwd0;
        for _ in 0..3 {
            let base = fwd - fit.spine[0] * s;
            self.sling_at[0] = (sling_top(sling, base) + lift + lie_back(rig) + SLING.back) as f32;
            let rise = clamp(
                clamp(
                    (want - f64::from(self.sling_at[0]) - fit.spine[1] * s) / reach,
                    -1.0,
                    1.0,
                )
                .asin()
                    - lean,
                0.0,
                SLING.lift,
            );
            rig.sling_lift = rise;
            fwd += SLING.crown - sling.head - (base - (dy * rise.cos() - dz * rise.sin()));
        }
        self.sling_at[1] = fwd as f32;
        Some(self.sling_at)
    }

    /// The pose in a hammock's sling: the back curved up from the hips to the raised head, the knees up.
    fn sling_pose(&mut self, rig: &SimRig, sling: &Sling) {
        let Some(fits) = self
            .leg_fits
            .get(&rig.body.name)
            .and_then(|m| m.get("lie"))
            .copied()
        else {
            return;
        };
        let b = self.b;
        let w = smooth(rig.w);
        let rise = rig.sling_lift * w;
        add_rotation(&mut self.add, b.spine_01, 1.0, 0.0, 0.0, rise * 0.5);
        add_rotation(&mut self.add, b.spine_02, 1.0, 0.0, 0.0, rise * 0.3);
        add_rotation(&mut self.add, b.spine_03, 1.0, 0.0, 0.0, rise * 0.2);
        let s = rig.scale;
        let lift = rig.bed.as_ref().map_or(0.0, |bd| bd.lift);
        let (root_y, root_fwd) = (rig.cur.root_y, rig.cur.root_fwd);
        for (fit, thigh, calf, foot, short) in [
            (fits.l, b.thigh_l, b.calf_l, b.foot_l, 0.0),
            (fits.r, b.thigh_r, b.calf_r, b.foot_r, 0.05),
        ] {
            let hip = root_fwd - fit.hy * s;
            let at = (sling.half - SLING.feet - short).min(hip + (fit.l1 + fit.l2) * s * 0.97);
            let turn = self.leg_to(
                &fit,
                (root_fwd - at) / s,
                (sling_top(sling, at) + lift + SLING.ankle * s - root_y) / s,
            );
            add_rotation(&mut self.add, thigh, 1.0, 0.0, 0.0, turn[0] * w);
            add_rotation(&mut self.add, calf, 1.0, 0.0, 0.0, turn[1] * w);
            add_rotation(
                &mut self.add,
                foot,
                1.0,
                0.0,
                0.0,
                -(turn[0] + turn[1]) * 0.4 * w,
            );
        }
    }
}

/// Arms round someone or something hugged: raised forward `raise` (rad), elbows wrapping in by `wrap`; a slow squeeze.
fn hug_arms(
    add: &mut crate::characters::pose::Additive,
    b: &Bones,
    raise: f64,
    time: f64,
    wrap: f64,
) {
    let squeeze = (time * 1.5).sin() * 0.05;
    add_rotation(add, b.upperarm_l, 0.0, 0.0, 1.0, -0.35);
    add_rotation(add, b.upperarm_r, 0.0, 0.0, 1.0, 0.35);
    add_rotation(add, b.upperarm_l, 1.0, 0.0, 0.0, -raise);
    add_rotation(add, b.upperarm_r, 1.0, 0.0, 0.0, -raise);
    add_rotation(add, b.lowerarm_l, 0.0, 1.0, 0.0, wrap + squeeze);
    add_rotation(add, b.lowerarm_r, 0.0, 1.0, 0.0, -wrap - squeeze);
}

/// A leg bent at the hip, knee and ankle (about x) by the turns kept for it (`turns[k..k + 2]`), at weight `w`.
fn bend_leg(
    add: &mut crate::characters::pose::Additive,
    turns: &[f32; 8],
    k: usize,
    thigh: usize,
    calf: usize,
    foot: usize,
    w: f64,
) {
    add_rotation(add, thigh, 1.0, 0.0, 0.0, f64::from(turns[k]) * w);
    add_rotation(add, calf, 1.0, 0.0, 0.0, f64::from(turns[k + 1]) * w);
    add_rotation(add, foot, 1.0, 0.0, 0.0, f64::from(turns[k + 2]) * w);
}

/// Leaning back by `angle` (rad) against a seat's slanted back, split over the spine, the head tipped forward.
fn recline(add: &mut crate::characters::pose::Additive, b: &Bones, angle: f64) {
    add_rotation(add, b.spine_01, 1.0, 0.0, 0.0, -0.71 * angle);
    add_rotation(add, b.spine_02, 1.0, 0.0, 0.0, -0.29 * angle);
    add_rotation(add, b.head, 1.0, 0.0, 0.0, 0.64 * angle);
}
