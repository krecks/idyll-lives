//! `Characters::update`: every resident posed for this frame.

use super::choose::fade_into;
use super::*;
use crate::char_socials::anim;
use crate::characters::actions::{
    GAIT_MAX_RATE, GLIDE_SECONDS, SNAP_DISTANCE, STALL, TOWEL_OUT, WALK_FASTEST, WALK_IN,
    WALK_SLACK, is_gait, prop_item, set_down,
};
use crate::characters::cuddles::{cradled, on_pad, write_cradle};
use crate::characters::pose::{Placement, add_rotation, blend_into, sample_clip, skin};
use crate::characters::rig::{
    Player, along_way, corner_between, getting_in, lerp_angle, on_way, speaking, wrap_angle,
};
use crate::characters::stride::leg_pin;
use crate::characters::turns::{turn_on_spot, turn_yaw};
use crate::object_motion::playback_rate;
use client_base::js::to_int32;
use client_base::noise::{clamp, lerp, smooth};
use client_base::snapshot_layout::game_minutes_per_second;

pub(crate) const STAND: f64 = 0.0;
pub(crate) const SIT: f64 = 1.0;
pub(crate) const LIE: f64 = 2.0;

/// `snap[at]` as a number (out of range: NaN).
#[inline]
pub(crate) fn at(snap: &[f32], i: f64) -> f64 {
    snap.get(i as usize).map_or(f64::NAN, |&v| f64::from(v))
}
/// `snap[at] | 0`.
#[inline]
pub(crate) fn int(snap: &[f32], i: f64) -> i32 {
    to_int32(at(snap, i))
}

/// `q` / `p` = the player's pose: its clip sampled at its time, or the pose it holds. A player with neither leaves them.
pub(crate) fn sample_player(set: &CharacterSet, p: &Player, q: &mut [f32], t: &mut [f32]) {
    if let Some(held) = &p.frozen {
        q.copy_from_slice(&held.q);
        t.copy_from_slice(&held.p);
    } else if let Some(c) = &p.clip {
        sample_clip(set, c, p.time, q, t);
    }
}

/// Whether what changes hands at a vendor's (`clips/serve`) is in this one's hands now.
fn handed_yet(rig: &SimRig, tag: &str) -> bool {
    let cur = &rig.cur;
    let window = crate::characters::clips::serve::handed(&cur.key);
    let (Some(window), Some(clip)) = (window, &cur.clip) else {
        return tag != "sell";
    };
    let at = cur.time / clip.duration;
    at >= window[0] && at < window[1]
}

impl<V: ResidentView> Characters<V> {
    /// Poses every Sim for this frame. `in_view(x, z, k)` decides visibility (a ground point on storey `k`);
    /// contact-shadow matrices (one 4x4 per Sim row) are written into `shadows`. `storey`: the storey in view
    /// (`f64::INFINITY`: all); `door_hand`: the hand out to a door's handle, per row.
    pub fn update(
        &mut self,
        frame: &ResidentFrame,
        in_view: &dyn Fn(f64, f64, f64) -> bool,
        shadows: &mut [f32],
        storey: f64,
        door_hand: Option<&[f32]>,
    ) {
        self.rest_taken.clear();
        self.ridden_now.clear();
        self.parked_now.clear();
        self.seed_count = 0;
        let Some(mut set) = self.set.take() else {
            return;
        };
        let started = self.clock_ms;
        let mut cam = [0f32; 5];
        self.has_cam = self.view.camera(&mut cam);
        self.cam = cam;
        let (prev, curr, alpha, layout, now) =
            (frame.prev, frame.curr, frame.alpha, frame.layout, frame.now);
        let mut dt = if self.last_now != 0.0 {
            (now - self.last_now) / 1000.0
        } else {
            0.0
        };
        self.last_now = now;
        let stalled = dt > STALL;
        if dt > 0.1 {
            dt = 0.1;
        }
        if dt < 0.0 {
            dt = 0.0;
        }
        let play_rate = playback_rate(curr, &layout.header);
        // How far a walker can get from `prev` to `curr`.
        let stride = (crate::doors::PACE / layout.ticks_per_second)
            * WALK_FASTEST
            * WALK_SLACK
            * play_rate.max(playback_rate(prev, &layout.header))
            * frame.steps;
        let reach = SNAP_DISTANCE.max(stride);
        // How far on past the newest snapshot a walker or a rider goes while the next is late.
        let walk_alpha = alpha
            .min(1.0 + (max_alpha(1000.0 / layout.ticks_per_second) - 1.0) / play_rate.max(1.0));
        let anim_rate = self.debug_rate.unwrap_or(play_rate.min(2.5));
        // Paused: everyone freezes mid-motion.
        if play_rate == 0.0 && self.debug_rate.is_none() {
            dt = 0.0;
        }
        self.clock += dt;
        let time = self.clock;
        let frame_dt = dt;
        self.frame_no += 1;
        // The residents, then the town's vendors and shopkeepers, in rows of the same layout.
        let staff = layout.header.staff_count.map_or(0.0, |s| at(curr, s));
        let count = ((at(curr, layout.header.sim_count) + staff).min(MAX_CHARACTERS as f64))
            .max(0.0) as usize;
        let hl = layout.header_len;
        let ss = layout.sim_stride;
        let k = &layout.sim;
        let nb = set.bones.len();
        if self.action_tags.as_slice() != layout.actions.as_slice() {
            self.action_tags = Rc::new(layout.actions.clone());
            self.cuddle_action = layout
                .actions
                .iter()
                .position(|a| a == "cuddle")
                .map_or(-1, |p| p as i32);
            self.change_action = layout
                .actions
                .iter()
                .position(|a| a == "change")
                .map_or(-1, |p| p as i32);
        }
        let has_action = !k.action.is_nan() && !k.object.is_nan();
        let tags = self.action_tags.clone();
        let content = self.content.clone();
        // Paused with nothing new to pose by: those posed twice since are left as posed (`still_key`).
        let paused = frame_dt == 0.0
            && play_rate == 0.0
            && self.debug_rate.is_none()
            && !stalled
            && !self.every_frame
            && self.force.is_none()
            && self.face_debug.is_none();
        let len = (hl + count as f64 * ss) as usize;
        if !paused || !self.same_frame(frame, len) {
            self.still_key += 1.0;
        }
        let o_of = |j: usize| hl + j as f64 * ss;

        // Group conversations: those listening in (role 3), and the middle of each group.
        self.groups[..count * 3].fill(0);
        for j in 0..count {
            let o = o_of(j);
            let l = int(curr, o + k.partner);
            if int(curr, o + k.role) != 3
                || l < 0
                || l as usize >= count
                || self.groups[l as usize * 3] >= 2
            {
                continue;
            }
            let l = l as usize;
            let n = self.groups[l * 3] as usize;
            self.groups[l * 3 + 1 + n] = j as i16;
            self.groups[l * 3] += 1;
        }
        for l in 0..count {
            let n = self.groups[l * 3] as usize;
            if n == 0 {
                continue;
            }
            let t = int(curr, o_of(l) + k.partner);
            let (mut sx, mut sz, mut members) = (0.0, 0.0, 0.0);
            for j in 0..n + 2 {
                let m = if j == 0 {
                    l as i32
                } else if j == 1 {
                    t
                } else {
                    i32::from(self.groups[l * 3 + j - 1])
                };
                if m < 0 || m as usize >= count {
                    continue;
                }
                let mo = o_of(m as usize);
                sx += at(curr, mo + k.x);
                sz += self.ground_row(at(curr, mo + k.z));
                members += 1.0;
            }
            self.group_middle[l * 2] = (sx / members) as f32;
            self.group_middle[l * 2 + 1] = (sz / members) as f32;
        }

        // Cuddles: who holds which baby (posed after them, in their arms).
        self.cuddles(frame, count, dt, play_rate, anim_rate);

        for (_, b) in self.blankets.iter_mut() {
            b.drawn = 0;
        }
        for oi in 0..count {
            let i = self.order[oi] as usize;
            let mut rig_box = self.sims.get_mut(i).and_then(Option::take);
            let o = o_of(i);
            let cx = at(curr, o + k.x);
            let cz = self.ground_row(at(curr, o + k.z));
            let door = door_hand.map_or(0.0, |d| d.get(i).map_or(f64::NAN, |&v| f64::from(v)));
            let door_same = rig_box.as_ref().is_some_and(|r| r.door_hand == door);
            if let Some(r) = rig_box.as_mut() {
                r.door_hand = door;
            }
            let pz = self.ground_row(at(prev, o + k.z));
            let ch = k.height.map_or(0.0, |h| at(curr, o + h));
            let mut tx = cx;
            let mut tz = cz;
            let mut th = ch;
            let mut tyaw = at(curr, o + k.yaw);
            // On a bike or an e-scooter of theirs: drawn under them, not where it stands.
            let ride_id = k.ride.map_or(-1, |r| int(curr, o + r));
            let mounted = if ride_id >= 0 {
                self.object_by_id.get(&i64::from(ride_id)).cloned()
            } else {
                None
            };
            let mount = mounted.filter(|m| m.ride.is_some());
            if ride_id >= 0 {
                self.ridden_now.insert(i64::from(ride_id));
            } else if ride_id <= -2 {
                // (Left out by a place they're visiting: where it stands.)
                let id = i64::from(-2 - ride_id);
                self.ridden_now.insert(id);
                if let (Some(px), Some(pzf), Some(pyaw)) = (k.park_x, k.park_z, k.park_yaw) {
                    let a = ParkedAt {
                        x: at(curr, o + px),
                        z: at(curr, o + pzf),
                        yaw: at(curr, o + pyaw),
                    };
                    self.park_at[i] = Some(a);
                    if self.mount_id[i] < 0 {
                        self.parked_now.insert(id, a);
                    }
                }
            }
            let walking = at(curr, o + k.moving) > 0.0 || at(prev, o + k.moving) > 0.0;
            let g = i * 4;
            if walking {
                let speed = mount
                    .as_ref()
                    .and_then(|m| m.ride.as_ref())
                    .map_or(1.0, |r| r.speed)
                    .max(1.0);
                let far = if mount.is_some() {
                    (SNAP_DISTANCE * speed).max(stride * speed * layout.drive_scale)
                } else {
                    reach
                };
                let step = (cx - at(prev, o + k.x)).hypot(cz - pz);
                if step >= far && self.detail.is_some() && self.visible[i] != 0 {
                    self.reveal_at[i] = now + REVEAL_MS;
                }
                if step < far {
                    let px = at(prev, o + k.x);
                    // (Round the corner they turned since the snapshot before: on the straight line between, a step
                    // of many ticks (0.75 m at 10×) cut across it, through a door's jamb.)
                    let corner = (at(prev, o + k.moving) > 0.0 && at(curr, o + k.moving) > 0.0)
                        .then(|| {
                            corner_between(
                                [px, pz, at(prev, o + k.yaw)],
                                [cx, cz, at(curr, o + k.yaw)],
                            )
                        })
                        .flatten()
                        .unwrap_or([f64::NAN; 2]);
                    [tx, tz] = on_way(px, pz, corner[0], corner[1], cx, cz, walk_alpha);
                    if let Some(h) = k.height {
                        let ph = at(prev, o + h);
                        th = ph + (ch - ph) * walk_alpha;
                    }
                    tyaw = lerp_angle(at(prev, o + k.yaw), tyaw, walk_alpha);
                }
                self.glide_k[i] = 1.0;
            } else {
                let along = (self.glide_k[i] + frame_dt / GLIDE_SECONDS).min(1.0);
                self.glide_k[i] = along;
                let (from, to) = (&mut self.glide_from, &self.glide_to);
                if cx != to[g] || cz != to[g + 1] || ch != to[g + 2] || tyaw != to[g + 3] {
                    if along < 1.0 {
                        let f = [
                            lerp(from[g], to[g], along),
                            lerp(from[g + 1], to[g + 1], along),
                            lerp(from[g + 2], to[g + 2], along),
                            lerp_angle(from[g + 3], to[g + 3], along),
                        ];
                        from[g..g + 4].copy_from_slice(&f);
                    } else {
                        from[g..g + 4].copy_from_slice(&to[g..g + 4]);
                    }
                    if (cx - from[g]).abs() + (cz - from[g + 1]).abs() < SNAP_DISTANCE {
                        self.glide_k[i] =
                            ((alpha * frame.steps) / layout.ticks_per_second / GLIDE_SECONDS)
                                .min(1.0);
                    } else {
                        self.glide_k[i] = 1.0;
                        if self.detail.is_some() && self.visible[i] != 0 && to[g].is_finite() {
                            self.reveal_at[i] = now + REVEAL_MS;
                        }
                    }
                }
                let a = self.glide_k[i];
                if a < 1.0 {
                    let from = &self.glide_from;
                    (tx, tz, th, tyaw) = (
                        lerp(from[g], cx, a),
                        lerp(from[g + 1], cz, a),
                        lerp(from[g + 2], ch, a),
                        lerp_angle(from[g + 3], tyaw, a),
                    );
                }
            }
            self.glide_to[g..g + 4].copy_from_slice(&[cx, cz, ch, at(curr, o + k.yaw)]);
            // Sat in a car that drives: in its seat where the car is drawn.
            let in_car = self.in_car[i] == 1;
            let riding_at = if at(curr, o + k.pose) == SIT {
                self.car_ride
                    .as_mut()
                    .and_then(|r| r(frame, cx, cz, at(curr, o + k.yaw), in_car))
            } else {
                None
            };
            let riding = riding_at.is_some();
            self.in_car[i] = u8::from(riding);
            if let Some((x, z, y)) = riding_at {
                (tx, tz, tyaw) = (x, z, y);
            }
            let away = at(curr, o + k.away) != 0.0;
            self.spots[i * 2] = if away { f32::NAN } else { tx as f32 };
            self.spots[i * 2 + 1] = tz as f32;
            self.storeys[i] = th as f32;
            if let Some(d) = &self.detail {
                let inside = u8::from(d(cx, cz));
                if inside != 0 && self.in_area[i] == 0 {
                    self.reveal_at[i] = now + REVEAL_MS;
                }
                self.in_area[i] = inside;
            }
            let released = now >= self.reveal_at[i];
            if released {
                self.reveal_at[i] = f64::NAN;
            }
            let level = (th + 0.01).floor();
            let mut show = rig_box.is_some()
                && !away
                && in_view(tx, tz, level)
                && client_base::storeys::storey_shown(level, storey)
                && !(now < self.reveal_at[i]);
            if show
                && self.detail.is_some()
                && self.visible[i] == 0
                && self.in_area[i] == 0
                && !released
            {
                self.reveal_at[i] = now + REVEAL_MS;
                show = false;
            }
            let row = self.row(i);
            if !show {
                if self.visible[i] != 0 {
                    self.data[row..row + nb * BONE_FLOATS].fill(0.0);
                    shadows[i * 16..i * 16 + 16].fill(0.0);
                }
                if let Some(r) = rig_box.as_mut() {
                    r.cover = 0.0;
                    r.visible = false;
                }
                self.visible[i] = 0;
                self.still_at[i] = -1.0;
                self.land_y[i] = f64::NAN;
                for slot in SLOTS {
                    self.write_prop(slot, i, NONE);
                }
                // (Back in view on it, riding: no getting on.)
                self.mount_id[i] = if mount.is_some() { ride_id } else { -1 };
                self.mount_on[i] = if mount.is_some() { 1.0 } else { 0.0 };
                if mount.is_some() {
                    self.park_at[i] = None;
                } else if ride_id <= -2
                    && let Some(p) = self.park_at[i]
                {
                    self.parked_now.insert(i64::from(-2 - ride_id), p);
                }
                if let Some(r) = rig_box {
                    self.sims[i] = Some(r);
                }
                continue;
            }
            let mut rig = rig_box.unwrap();
            // Far off, posed in full only every `FAR_EVERY` frames: between, the pose goes along with them as it is.
            let every = if self.every_frame
                || self.pose_far[i] == 0
                || self.directions.get(i).is_some_and(Option::is_some)
            {
                1
            } else if f64::from(self.face_px[i]) < crate::characters::parts::POSE_FAR_PX / 2.0 {
                FAR_EVERY[1]
            } else {
                FAR_EVERY[0]
            };
            if every > 1
                && rig.visible
                && !stalled
                && !(self.frame_no + i as u32).is_multiple_of(every)
                && rig.lag < FAR_LAG
                && at(curr, o + k.pose) != LIE
                && rig.walk_t < 0.0
                && rig.cuddle_baby < 0
                && self.held_by[i] < 0
                && self.on_pad_of[i].is_none()
                && self.hand_prop[i] == NONE
            {
                rig.lag += frame_dt;
                let moved = at(curr, o + k.moving) > 0.0 || riding;
                let dx = if moved { tx - rig.x } else { 0.0 };
                let dy = if moved {
                    self.floor_at(th, tx, tz, i, frame_dt) - rig.floor_y
                } else {
                    0.0
                };
                let dz = if moved { tz - rig.z } else { 0.0 };
                if frame_dt > 0.0 {
                    rig.speed += ((dx.hypot(dz) / frame_dt).min(20.0) - rig.speed)
                        * (1.0 - (-frame_dt * 10.0).exp());
                }
                if dx != 0.0 || dy != 0.0 || dz != 0.0 {
                    self.carry_pose(&mut rig, i, dx, dy, dz, shadows);
                }
                self.sims[i] = Some(rig);
                continue;
            }
            // Paused, posed twice already by what's the same now: posed the same again, so left as they are.
            let flags = self.pose_far[i]
                | if f64::from(self.face_px[i]) >= crate::characters::parts::MORPH_PX {
                    2
                } else {
                    0
                };
            if paused
                && self.still_twice[i] != 0
                && self.still_at[i] == self.still_key
                && self.still_flags[i] == flags
                && door_same
                && rig.visible
                && rig.speech.is_none()
                && self.directions.get(i).is_none_or(Option::is_none)
                && at(curr, o + k.pose) != LIE
                && rig.walk_t < 0.0
                && rig.cuddle_baby < 0
                && self.held_by[i] < 0
                && self.on_pad_of[i].is_none()
                && self.hand_prop[i] == NONE
                && rig.cover <= 0.0
                && shadows[i * 16 + 15] != 0.0
            {
                if self.mount_id[i] >= 0 {
                    self.ridden_now.insert(i64::from(self.mount_id[i]));
                }
                self.sims[i] = Some(rig);
                continue;
            }
            self.still_twice[i] = u8::from(self.still_at[i] == self.still_key);
            self.still_at[i] = self.still_key;
            self.still_flags[i] = flags;
            // (Posed in full: as far on as the frames since it last was.)
            let dt = FAR_LAG.min(frame_dt + rig.lag);
            rig.lag = 0.0;
            rig.dir = self.directions.get(i).cloned().flatten();
            let dir = rig.dir.clone();
            rig.floor_y = self.floor_at(th, tx, tz, i, dt);
            let pose = at(curr, o + k.pose);
            // (Still walking the step sim-core stopped in, till drawn where it stopped: one step is 75 mm of a walk
            // at 20 a second, which a stop's clip begun at once slid the planted foot along.)
            let moving = at(curr, o + k.moving) > 0.0
                || (pose == STAND && at(prev, o + k.moving) > 0.0 && walk_alpha < 1.0);
            // Calling someone over (sim-core's `call`): a wave, looking at them.
            let call = k.call.map_or(0, |c| int(curr, o + c));
            let social = match int(curr, o + k.anim) {
                0 if call > 0 => anim::WAVE as i32,
                s => s,
            };
            let role = int(curr, o + k.role);
            let partner = if call > 0 {
                call - 1
            } else {
                int(curr, o + k.partner)
            };
            let outcome = int(curr, o + k.outcome);
            rig.emotion = int(curr, o + k.emotion);
            rig.social_id.clear();
            if social != 0
                && let Some(s) = self.content.as_ref().and_then(|c| {
                    usize::try_from(int(curr, o + k.social) - 1)
                        .ok()
                        .and_then(|x| c.social(x))
                })
            {
                rig.social_id.push_str(&s.id);
            }
            let mood = k.mood.map_or(1.0, |m| at(curr, o + m));
            rig.warmth = clamp(
                (mood - crate::characters::expressions::MOOD_COLD)
                    / (crate::characters::expressions::MOOD_WARM
                        - crate::characters::expressions::MOOD_COLD),
                0.0,
                1.0,
            );
            // What the Sim is doing (sim-core's `object` / `action` fields).
            let mut use_obj: Option<Option<Rc<PlacedObject>>> = None;
            let mut tag = "";
            let mut using_id = -1;
            if has_action {
                let obj_id = at(curr, o + k.object);
                using_id = to_int32(obj_id);
                let act = at(curr, o + k.action);
                use_obj = Some(if obj_id >= 0.0 {
                    self.object_by_id.get(&(obj_id as i64)).cloned()
                } else {
                    None
                });
                if act >= 0.0
                    && let Some(t) = tags.get(to_int32(act) as usize)
                {
                    tag = t;
                }
            }

            // Position / speed / facing.
            let appeared = !rig.visible || stalled;
            let mount_step = (dt * anim_rate.max(1.0)) / crate::char_vehicles::MOUNT_SECONDS;
            if mount.is_some() {
                self.mount_id[i] = ride_id;
            }
            self.mount_on[i] = if appeared {
                if mount.is_some() { 1.0 } else { 0.0 }
            } else if mount.is_some() {
                (f64::from(self.mount_on[i]) + mount_step).min(1.0) as f32
            } else {
                (f64::from(self.mount_on[i]) - mount_step).max(0.0) as f32
            };
            if self.mount_on[i] <= 0.0 {
                self.mount_id[i] = -1;
            }
            if self.mount_id[i] >= 0 {
                self.ridden_now.insert(i64::from(self.mount_id[i]));
            }
            if mount.is_some() && self.mount_on[i] >= 1.0 {
                self.park_at[i] = None;
            }
            if ride_id <= -2
                && self.mount_id[i] < 0
                && let Some(p) = self.park_at[i]
            {
                self.parked_now.insert(i64::from(-2 - ride_id), p);
            }
            self.mounting = mount
                .as_ref()
                .and_then(|m| m.ride.as_ref())
                .map(|r| r.mount);
            if appeared {
                rig.x = tx;
                rig.z = tz;
                rig.yaw = tyaw;
                rig.speed = 0.0;
                rig.stride.kind = 0;
                rig.last_pose = pose as i32;
                rig.rise_k = 1.0;
            }
            let last_pose = f64::from(rig.last_pose);
            let use_ref = use_obj.as_ref().and_then(|u| u.as_ref());
            // Sitting or lying down: where they stood, and getting into bed, whether from its side (`side_in`).
            if (pose == SIT || pose == LIE) && last_pose == STAND && !appeared {
                (rig.from_x, rig.from_z) = (rig.x, rig.z);
                rig.side_yaw = if pose == LIE {
                    let bed = use_ref.cloned().or_else(|| self.object_at(tx, tz));
                    self.side_in(&mut rig, bed.as_deref(), tx, tz)
                } else {
                    f64::NAN
                };
            } else if pose == STAND || appeared {
                rig.side_yaw = f64::NAN;
            }
            let edge = if pose == LIE && !rig.side_yaw.is_nan() && getting_in(&rig) {
                rig.side_out
            } else {
                0.0
            };
            let or = |v: f64, d: f64| if v == 0.0 || v.is_nan() { d } else { v };
            let gx = or(tx + rig.side_yaw.sin() * edge, tx);
            let gz = or(tz + rig.side_yaw.cos() * edge, tz);
            let dx = gx - rig.x;
            let dz = gz - rig.z;
            let dist = dx.hypot(dz);
            if riding {
                rig.speed = 0.0;
            } else if dt > 0.0 {
                let inst = dist / dt;
                let at_once = moving && (rig.stride.kind == 1 || !is_gait(&rig.cur.key));
                rig.speed += (inst.min(20.0) - rig.speed)
                    * if at_once {
                        1.0
                    } else {
                        1.0 - (-dt * 10.0).exp()
                    };
            }
            let (was_x, was_z) = (rig.x, rig.z);
            if moving || riding || self.mounting.is_some() || dist > SNAP_DISTANCE || appeared {
                rig.x = gx;
                rig.z = gz;
                rig.walk_t = -1.0;
            } else {
                // A step sim-core takes in one tick, walked (`WALK_IN`).
                if rig.walk_t < 0.0
                    && dist > WALK_IN.min
                    && self.walks_in(&rig, i, pose, use_ref, gx, gz)
                {
                    self.start_walk(&mut rig, pose, use_ref, gx, gz, tyaw);
                }
                if rig.walk_t >= 0.0 {
                    rig.x = gx;
                    rig.z = gz;
                } else {
                    // Settle into seats / beds / next to objects instead of popping.
                    let f = 1.0 - (-dt * 9.0).exp();
                    rig.x += dx * f;
                    rig.z += dz * f;
                }
            }
            let went = if appeared || riding || self.mounting.is_some() || rig.walk_t >= 0.0 {
                0.0
            } else {
                (rig.x - was_x).hypot(rig.z - was_z).min(SNAP_DISTANCE)
            };
            let mut face_yaw = tyaw;
            let mut turned: Option<f64> = None;
            if edge != 0.0 {
                face_yaw = rig.side_yaw;
            } else if pose == LIE
                && !rig.side_yaw.is_nan()
                && rig.cur.key == "lie"
                && rig.prev.key == "sitDown"
                && rig.w < 1.0
            {
                turned = Some(lerp_angle(rig.side_yaw, tyaw, smooth(rig.w)));
            } else if pose == STAND && rig.from_bed && rig.cur.key == "standUp" && rig.w < 1.0 {
                turned = Some(lerp_angle(rig.lie_yaw, tyaw, smooth(rig.w)));
            } else if pose == STAND
                && last_pose == LIE
                && rig.bed.is_some()
                && !rig.upper_bunk
                && !moving
                && !appeared
            {
                turned = Some(rig.lie_yaw);
            }
            // A bed lain on across: turned a quarter, feet to its right.
            let lying_on = use_ref.cloned().or_else(|| self.object_at(rig.x, rig.z));
            rig.lie_across = pose == LIE
                && lying_on
                    .as_ref()
                    .and_then(|o| crate::characters::seats::beds().get(&o.def))
                    .is_some_and(|b| b.across);
            if rig.lie_across {
                face_yaw = wrap_angle(tyaw + std::f64::consts::PI / 2.0);
            } else if pose == SIT {
                let seat = self.seat_under(&rig, use_ref);
                if let Some(seat) = seat.as_ref().map(|s| &s.seat) {
                    if seat.back {
                        face_yaw = wrap_angle(tyaw + std::f64::consts::PI);
                    } else if let Some(along) = seat.along.filter(|&a| a != 0) {
                        face_yaw =
                            wrap_angle(tyaw + (f64::from(along) * std::f64::consts::PI) / 2.0);
                    } else if seat.shade {
                        face_yaw = self.shade_side(&mut rig, tyaw);
                    }
                }
            }
            if pose != SIT {
                rig.shade_yaw = f64::NAN;
            }
            // Up against a thing at a lane, squared to it (`StepIn.square`).
            if pose == STAND
                && let Some(u) = use_ref
                && let Some(sq) = crate::characters::actions::step_in_for(&u.def, &rig.tag)
                && sq.square
            {
                face_yaw = wrap_angle(self.step_facing(&rig, u, sq) + std::f64::consts::PI);
            }
            // Cuddling: turned to the baby in the crib.
            let cuddled = if rig.cuddle_t >= 0.0 && rig.cuddle_baby >= 0 {
                self.sims
                    .get(rig.cuddle_baby as usize)
                    .and_then(|r| r.as_ref())
                    .map(|r| r.id)
            } else {
                None
            };
            if let Some(cid) = cuddled {
                let co = o_of(cid as usize);
                face_yaw =
                    (at(curr, co + k.x) - rig.x).atan2(self.ground_row(at(curr, co + k.z)) - rig.z);
            } else if !moving && !rig.face_x.is_nan() {
                face_yaw = (rig.face_x - rig.x).atan2(rig.face_z - rig.z);
            }
            let mut partner_row: Option<usize> = if partner >= 0
                && (partner as usize) < count
                && self.sims.get(partner as usize).is_some_and(Option::is_some)
            {
                Some(partner as usize)
            } else {
                None
            };
            let listening = role == 3;
            if listening && partner_row.is_some() {
                let other = int(curr, o_of(partner as usize) + k.partner);
                if other >= 0 && (other as usize) < count && !speaking(partner.min(other), 1, time)
                {
                    partner_row = self
                        .sims
                        .get(other as usize)
                        .and_then(|r| r.as_ref())
                        .map(|_| other as usize);
                }
            }
            let leader = if role == 1 {
                i as i32
            } else if role == 2 {
                partner
            } else {
                -1
            };
            let listeners = if leader >= 0 && (leader as usize) < count {
                self.groups[leader as usize * 3]
            } else {
                0
            };
            rig.audience = None;
            let partner_vis = partner_row
                .and_then(|p| self.sims[p].as_ref())
                .map(|p| (p.visible, p.x, p.z));
            if social != 0
                && !listening
                && let Some((true, px, pz)) = partner_vis
                && !moving
                && pose == STAND
            {
                if listeners != 0 {
                    let l = leader as usize;
                    face_yaw = (f64::from(self.group_middle[l * 2]) - rig.x)
                        .atan2(f64::from(self.group_middle[l * 2 + 1]) - rig.z);
                    if speaking((i as i32).min(partner), role, time) {
                        let pick =
                            (hash_int(((time / 1.4 + rig.seed * 3.0).floor()) * 7.0 + i as f64)
                                * (f64::from(listeners) + 1.0))
                                .floor() as usize;
                        if pick > 0 {
                            let a = self.groups[l * 3 + pick] as usize;
                            rig.audience =
                                self.sims.get(a).and_then(|r| r.as_ref()).map(|_| a as i32);
                        }
                    }
                } else {
                    face_yaw = (px - rig.x).atan2(pz - rig.z);
                }
            }
            // Walking in: along the way, then turned to the way they end up facing.
            if rig.walk_t >= 0.0 {
                rig.walk_yaw = face_yaw;
                let ahead = self.walk_ahead(&rig);
                if !ahead.is_nan() {
                    face_yaw = ahead;
                }
            }
            let dyaw = wrap_angle(face_yaw - rig.yaw);
            let turn = if moving {
                clamp(play_rate, 1.0, 10.0)
            } else {
                1.0
            };
            let max_turn = (if moving { 9.0 } else { 6.0 }) * dt * turn;
            let goal = if face_yaw == tyaw {
                at(curr, o + k.yaw)
            } else {
                face_yaw
            };
            let on_spot = if dir.is_some() || turned.is_some() {
                None
            } else {
                let free = self.stands_free(&rig, i, pose, moving, social, use_ref, appeared);
                let child = rig.body.stage == "child";
                turn_on_spot(&mut set, &mut rig, free, goal, child)
            };
            rig.yaw = if dir.is_some() || riding {
                wrap_angle(face_yaw)
            } else if let Some(t) = turned {
                wrap_angle(t)
            } else if let Some(s) = on_spot {
                s
            } else {
                wrap_angle(
                    rig.yaw
                        + clamp(
                            dyaw * (1.0 - (-dt * 12.0 * turn).exp()),
                            -max_turn,
                            max_turn,
                        ),
                )
            };
            rig.visible = true;
            self.visible[i] = 1;
            rig.tx = cx;
            rig.tz = cz;

            // What it carries (`items` index + 1), and the arms that carry it.
            let held = k.held.map_or(0, |h| int(curr, o + h));
            let held_id = if held > 0 {
                layout
                    .items
                    .as_ref()
                    .and_then(|it| it.get(held as usize - 1))
                    .map_or("", String::as_str)
            } else {
                ""
            };
            let item = if !held_id.is_empty() && !prop_item(held_id) {
                content.as_deref().and_then(|c| c.item(held_id))
            } else {
                None
            };
            // (Working at a station, what they carry is put down: `SET_DOWN`.)
            let set_down = if item.is_some()
                && !moving
                && use_ref.is_some()
                && k.recipe.is_some_and(|r| at(curr, o + r) > 0.0)
            {
                set_down(tag)
            } else {
                None
            };
            let carry = match item {
                Some(it) if set_down.is_none() => {
                    if it.hold == Some(client_base::content_types_a::Hold::Both) {
                        "carry"
                    } else {
                        "carryOne"
                    }
                }
                _ => "",
            };
            let plate_at = k.plate.map_or(0, |p| int(curr, o + p));
            let plate = if plate_at > 0 {
                layout
                    .items
                    .as_ref()
                    .and_then(|it| it.get(plate_at as usize - 1))
                    .map_or("", String::as_str)
            } else {
                ""
            };
            rig.feeding = plate == "babyBottle";
            rig.plate.clear();
            rig.plate.push_str(plate);

            // Activity → clip.
            rig.use_id = using_id;
            self.choose(
                &mut set,
                &mut rig,
                i,
                pose,
                moving,
                social,
                role,
                outcome,
                partner_row,
                time,
                dt * anim_rate,
                use_obj.as_ref().map(|u| u.as_ref()),
                tag,
                carry,
                dt,
                appeared,
            );
            rig.last_pose = pose as i32;

            // Advance and blend.
            let step = dt * anim_rate;
            let legs = rig.body.pelvis_scale * rig.scale;
            if rig.stride.kind == 1
                && rig.w < 1.0
                && rig.walk_t < 0.0
                && dt > 0.0
                && let Some(speed) = rig.cur.clip.as_ref().map(|c| c.speed).filter(|&s| s != 0.0)
            {
                let sign = if rig.cur.rate == 0.0 || rig.cur.rate.is_nan() {
                    1.0
                } else {
                    rig.cur.rate.signum()
                };
                rig.cur.rate = sign * (went / (speed * legs * dt)).min(GAIT_MAX_RATE);
            }
            if rig.stride.kind == 2
                && rig.w < 1.0
                && rig.prev.frozen.is_none()
                && let Some(speed) = rig
                    .prev
                    .clip
                    .as_ref()
                    .map(|c| c.speed)
                    .filter(|&s| s != 0.0)
            {
                rig.prev.time += (went / (speed * legs)).min(GAIT_MAX_RATE * dt);
            }
            let cur_dt = if is_gait(&rig.cur.key) || rig.cur.key == "jog" {
                dt
            } else {
                step
            };
            advance(&mut rig.cur, cur_dt);
            let prev_dt = if is_gait(&rig.prev.key) || rig.prev.key == "jog" {
                dt
            } else {
                step
            };
            advance(&mut rig.prev, prev_dt);
            advance(&mut rig.upper, step);
            advance(&mut rig.upper_prev, step);
            if !rig.turn_key.is_empty() && rig.turn_started {
                rig.yaw = turn_yaw(&rig);
            }
            // Carrying while walking: the arms bob in step with the feet.
            if let (Some(c), Some(u)) = (&rig.cur.clip, &rig.upper.clip)
                && is_gait(&rig.cur.key)
                && rig.upper.key.starts_with("carry")
            {
                rig.upper.time = (rig.cur.time / c.duration) * u.duration;
            }
            rig.w = (rig.w + dt * rig.fade_rate * anim_rate.max(1.0)).min(1.0);
            rig.upper_fade = (rig.upper_fade + dt * UPPER_FADE_RATE * anim_rate.max(1.0)).min(1.0);
            rig.upper_w += clamp(rig.upper_target - rig.upper_w, -dt * 4.0, dt * 4.0);
            if let Some(d) = &dir
                && d.still
            {
                rig.cur.time = d.time.unwrap_or(rig.cur.time);
                rig.w = 1.0;
                rig.upper_w = 0.0;
            }

            sample_player(&set, &rig.cur, &mut self.q_a, &mut self.p_a);
            let w = smooth(rig.w);
            if w >= 1.0 {
                rig.stride.kind = 0;
            }
            if w < 1.0 && rig.prev.clip.is_some() {
                // (The pose faded to, alone: the feet go to where it has them, `leg_pin`.)
                if rig.stride.kind != 0 {
                    self.q_goal.copy_from_slice(&self.q_a);
                    self.p_goal = self.p_a;
                }
                sample_player(&set, &rig.prev, &mut self.q_b, &mut self.p_b);
                fade_into(
                    &mut self.fade_weights,
                    &self.b,
                    &rig,
                    &mut self.q_b,
                    &mut self.p_b,
                    &self.q_a,
                    &self.p_a,
                );
                self.q_a.copy_from_slice(&self.q_b);
                self.p_a = self.p_b;
            }
            if rig.upper_w > 0.001 && rig.upper.clip.is_some() {
                sample_player(&set, &rig.upper, &mut self.q_b, &mut self.p_b);
                let f = smooth(rig.upper_fade);
                let use_c = f < 1.0 && rig.upper_prev.clip.is_some();
                if use_c {
                    sample_player(&set, &rig.upper_prev, &mut self.q_c, &mut self.p_c);
                    let pb = self.p_b;
                    blend_into(&mut self.q_c, &mut self.p_c, &self.q_b, &pb, f, None);
                }
                let (src_q, src_p) = if use_c {
                    (&self.q_c, self.p_c)
                } else {
                    (&self.q_b, self.p_b)
                };
                blend_into(
                    &mut self.q_a,
                    &mut self.p_a,
                    src_q,
                    &src_p,
                    smooth(rig.upper_w),
                    Some(&self.upper_mask),
                );
            }

            if self.force.as_deref() == Some("rest") {
                self.q_a.copy_from_slice(&set.source_rest_q);
                for c in 0..3 {
                    self.p_a[c] = set.source_pelvis[c] as f32;
                }
            }
            // Clothes for what they're doing: pyjamas in bed for the night, a towel in the bath ...
            let mut wear = self.wear_for(
                &rig,
                pose,
                moving || rig.walk_t >= 0.0 || dist > WALK_IN.min,
                w,
                use_ref,
                tag,
            );
            if wear == Wear::Towel && tag == "shower" {
                rig.toweled = 0.0;
                rig.shower = use_ref.cloned();
            } else if rig.toweled >= 0.0 {
                rig.toweled = if moving || (rig.walk_t < 0.0 && rig.toweled > TOWEL_OUT) {
                    -1.0
                } else if rig.walk_t >= 0.0 {
                    0.0
                } else {
                    rig.toweled + dt * anim_rate
                };
                if rig.toweled >= 0.0 && pose == STAND {
                    wear = Wear::Towel;
                }
            }
            // (Changed by value: equal outfits draw the same.)
            let changed = rig
                .outfits
                .as_ref()
                .and_then(|o| o.get(&wear))
                .is_some_and(|w| rig.worn.as_ref() != Some(w));
            if changed {
                let worn = rig
                    .outfits
                    .as_ref()
                    .and_then(|o| o.get(&wear))
                    .cloned()
                    .unwrap();
                self.wear(&set, &mut rig, i, &worn);
            }
            // Hand pose: the clips clench fists; open them according to the activity (not far off).
            if self.pose_far[i] == 0 || self.every_frame || dir.is_some() {
                let pa = self.p_a;
                blend_into(
                    &mut self.q_a,
                    &mut self.p_a,
                    &set.source_rest_q,
                    &pa,
                    rig.hands,
                    Some(&self.finger_mask),
                );
            }

            // Procedural layers.
            reset_additive(&mut self.add);
            self.procedural(
                &mut set,
                &mut rig,
                i,
                social,
                role,
                partner_row,
                pose,
                moving,
                time,
                dt,
            );

            if let Some(m) = self.mounting
                && let Some(cr) = m.cranks
            {
                self.pedal_ride(&rig, i, &cr, m.seat.0);
            }
            // A baby in someone's arms: knees drawn up a little.
            let holder = if self.held_by[i] >= 0 {
                self.sims
                    .get(self.held_by[i] as usize)
                    .and_then(|r| r.as_deref())
            } else {
                None
            };
            let in_arms = holder
                .filter(|h| h.visible)
                .map_or(0.0, |h| smooth(h.lift_w));
            if in_arms > 0.0 {
                let b = self.b;
                let kk = in_arms * if rig.cur.key == "lie" { 1.0 } else { 0.3 };
                add_rotation(&mut self.add, b.thigh_l, 1.0, 0.0, 0.0, -0.55 * kk);
                add_rotation(&mut self.add, b.thigh_r, 1.0, 0.0, 0.0, -0.4 * kk);
                add_rotation(&mut self.add, b.calf_l, 1.0, 0.0, 0.0, 0.8 * kk);
                add_rotation(&mut self.add, b.calf_r, 1.0, 0.0, 0.0, 0.65 * kk);
            }

            // Placement (root offsets blend with the clips).
            let root_y = lerp(rig.prev.root_y, rig.cur.root_y, w);
            let root_fwd = lerp(rig.prev.root_fwd, rig.cur.root_fwd, w) + rig.approach;
            let pitch = lerp(rig.prev.root_pitch, rig.cur.root_pitch, w);
            // (At the Sim, or a clip placed in a frame of its own: the bunk's ladder.)
            let framed = rig.cur.frame.is_some() || rig.prev.frame.is_some();
            let atf = if framed {
                self.framed(&rig, w)
            } else {
                crate::characters::rig::Frame {
                    x: rig.x,
                    z: rig.z,
                    yaw: rig.yaw,
                }
            };
            let sy = (atf.yaw / 2.0).sin();
            let cyw = (atf.yaw / 2.0).cos();
            let sp = (pitch / 2.0).sin();
            let cp = (pitch / 2.0).cos();
            let mut pl = Placement {
                qx: cyw * sp,
                qy: sy * cp,
                qz: -sy * sp,
                qw: cyw * cp,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                scale: 1.0,
                head: None,
                build: None,
                eyes: None,
            };
            pl.x = atf.x + atf.yaw.sin() * root_fwd + atf.yaw.cos() * rig.aside;
            pl.y = root_y + rig.floor_y + rig.hip_lift;
            pl.z = atf.z + atf.yaw.cos() * root_fwd - atf.yaw.sin() * rig.aside;
            self.step_place(&mut rig, &mut pl, step);
            if rig.walk_t >= 0.0 {
                let (ex, ez) = (
                    atf.x + rig.walk_yaw.sin() * root_fwd,
                    atf.z + rig.walk_yaw.cos() * root_fwd,
                );
                self.walk_place(&set, &mut rig, &mut pl, ex, ez, step);
            }
            if pose == SIT {
                (rig.sit_x, rig.sit_z) = (pl.x, pl.z);
                rig.rise_k = 1.0;
            } else if rig.rising && rig.cur.key.starts_with("standUp") {
                let d = rig.cur.clip.as_ref().map_or(1.0, |c| c.duration);
                rig.rise_k = smooth(clamp((rig.cur.time / d - 0.25) / 0.5, 0.0, 1.0));
                let (px, pz) = (pl.x, pl.z);
                along_way(
                    &mut pl,
                    rig.rise_x,
                    rig.rise_z,
                    rig.rise_via_x,
                    rig.rise_via_z,
                    px,
                    pz,
                    rig.rise_k,
                );
            } else if rig.rise_k < 1.0 {
                rig.rise_k = (rig.rise_k + dt * RISE_CATCH_UP * anim_rate.max(1.0)).min(1.0);
                let (px, pz) = (pl.x, pl.z);
                along_way(
                    &mut pl,
                    rig.rise_x,
                    rig.rise_z,
                    rig.rise_via_x,
                    rig.rise_via_z,
                    px,
                    pz,
                    rig.rise_k,
                );
            }
            pl.scale = rig.scale;
            pl.head = Some(rig.head);
            pl.build = Some(rig.build);
            self.posed_at[i * 2] = pl.x as f32;
            self.posed_at[i * 2 + 1] = pl.z as f32;
            // Sitting or lying on a seat that moves (a rocking chair, a swing): along with it.
            if (pose == SIT || pose == LIE)
                && using_id >= 0
                && let Some(ride) = self.ride_of.as_ref().and_then(|r| r(f64::from(using_id)))
            {
                self.riding(&mut pl, &ride);
            }
            if let Some(pad) = self.on_pad_of[i].clone() {
                on_pad(&mut pl, &mut self.cradle_q, &rig, &pad);
            }
            if in_arms > 0.0 {
                let h = self.held_by[i] as usize;
                if let Some(holder) = self.sims.get(h).and_then(|r| r.as_deref()) {
                    cradled(
                        &mut pl,
                        &mut self.cradle_q,
                        &self.cradle,
                        &rig,
                        holder,
                        h,
                        in_arms,
                    );
                }
            }
            // Setting off or stopping, the feet where they stand and step to (`stride`).
            if rig.stride.kind != 0 && rig.w < 1.0 {
                let a = &mut self.placed;
                let vals = [
                    pl.x,
                    pl.y,
                    pl.z,
                    pl.qx,
                    pl.qy,
                    pl.qz,
                    pl.qw,
                    pl.scale,
                    if went > 0.0 { rig.x - was_x } else { 0.0 },
                    if went > 0.0 { rig.z - was_z } else { 0.0 },
                ];
                for (n, v) in vals.into_iter().enumerate() {
                    a[n] = v as f32;
                }
                let body = rig.body.clone();
                let w = rig.w;
                leg_pin(
                    &set,
                    &body,
                    &mut rig.stride,
                    w,
                    &self.q_a,
                    &self.p_a,
                    &self.q_goal,
                    &self.p_goal,
                    &mut self.add,
                    &self.placed,
                );
            }
            let eyes = rig.eyes;
            pl.eyes = Some(&eyes);
            skin(
                &set,
                &rig.body,
                &self.q_a,
                &self.p_a,
                &self.add,
                &pl,
                &mut self.scratch,
                &mut self.data,
                row,
                &mut self.head_tmp,
                true,
            );
            let (plx, ply, plz) = (pl.x, pl.y, pl.z);
            self.write_sit(&set, &rig, i);
            self.write_sway(&set, &rig, i, dt, appeared);
            self.write_mount(&rig, i, dt);
            if rig.cuddle_baby >= 0 && rig.lift_w > 0.0 {
                write_cradle(&set.bone, &self.scratch.world_t, &mut self.cradle, i, &rig);
            }
            self.write_blanket(&mut rig, i, pose, dt, appeared);
            // (A plate held while eating it with a fork, or a bite of it by hand: on the left palm.)
            let in_hand = self.hand_prop_of(
                &rig,
                pose,
                moving || social != 0,
                tag,
                plate,
                !carry.is_empty(),
            );
            if let Some(sd) = set_down {
                self.write_set_down(&rig, i, if sd { item } else { None }, tag, use_ref);
            } else {
                let side = if in_hand.is_some_and(|h| {
                    h.grip == crate::characters::actions::PropGrip::Bite && h.hand != Some('l')
                }) {
                    -1.0
                } else {
                    1.0
                };
                self.write_carried(
                    &rig,
                    i,
                    if handed_yet(&rig, tag) { item } else { None },
                    side,
                );
            }
            self.write_held(&rig, i, pose, moving);
            self.write_tool(&rig, i, if moving { "" } else { tag }, use_ref);
            self.write_hand(&rig, i, in_hand);

            // Head top (speech bubbles, selection marker): a little above the head joint.
            let hs = rig.scale * rig.head;
            self.head_joints[i * 3..i * 3 + 3].copy_from_slice(&self.head_tmp);
            self.heads[i * 3] = self.head_tmp[0];
            self.heads[i * 3 + 1] = (f64::from(self.head_tmp[1])
                + (rig.body.head_above + crate::characters::rig::HEAD_MARGIN) * hs)
                as f32;
            self.heads[i * 3 + 2] = self.head_tmp[2];

            // Contact shadow under standing / sitting Sims (none on the bunk's ladder: the root is in the bed).
            let r = if pose == LIE || framed {
                0.0
            } else {
                0.62 * hs
            };
            let m = i * 16;
            shadows[m..m + 16].fill(0.0);
            shadows[m] = r as f32;
            shadows[m + 5] = 1.0;
            shadows[m + 10] = r as f32;
            let stepped = rig.inside.is_some()
                || rig.out_t >= 0.0
                || rig.walk_t >= 0.0
                || (rig.rising && rig.cur.key.starts_with("standUp"))
                || rig.rise_k < 1.0;
            shadows[m + 12] = (if stepped { plx } else { rig.x }) as f32;
            shadows[m + 13] = (0.02 + if stepped { ply } else { rig.floor_y }) as f32;
            shadows[m + 14] = (if stepped { plz } else { rig.z }) as f32;
            shadows[m + 15] = 1.0;
            self.sims[i] = Some(rig);
        }
        self.face_detail(count);
        let ring_t = if self.reduced_motion {
            0.0
        } else {
            now * 0.001
        };
        self.write_ring(ring_t);
        for i in count..MAX_CHARACTERS {
            if self.visible[i] == 0 {
                continue;
            }
            self.visible[i] = 0;
            let row = self.row(i);
            self.data[row..row + nb * BONE_FLOATS].fill(0.0);
            shadows[i * 16..i * 16 + 16].fill(0.0);
        }
        for (_, b) in self.blankets.iter_mut() {
            // (Nobody under it now or last frame: nothing to upload.)
            if b.drawn == 0 && b.shown == 0 {
                continue;
            }
            b.shown = b.drawn;
            self.view.quilt_rows(&mut b.quilt, b.drawn, true);
        }
        // What's ridden changed: the renderer hides those where they stand.
        if self.ridden_now != self.ridden {
            self.ridden.clone_from(&self.ridden_now);
            self.ridden_changed = true;
        }
        if self.parked_now != self.parked {
            self.parked.clone_from(&self.parked_now);
            self.parked_changed = true;
        }
        self.mounting = None;
        self.show_props();
        self.pull_chairs();
        // Walk mode: the walker's body isn't drawn (the camera is in their head); still posed, for `head`.
        let u = self.unseen_row;
        if u >= 0 && self.visible[u as usize] != 0 {
            let row = self.row(u as usize);
            self.data[row..row + nb * BONE_FLOATS].fill(0.0);
        }
        self.upload();
        self.update_ms += (self.clock_ms - started - self.update_ms) * 0.1;
        self.set = Some(set);
    }

    /// Sim row `i`, not posed in full this frame, moved by (dx, dy, dz) as it is: its skinning matrices, its contact
    /// shadow, its head and the things in its hands carried along, the pose itself kept.
    fn carry_pose(
        &mut self,
        rig: &mut SimRig,
        i: usize,
        dx: f64,
        dy: f64,
        dz: f64,
        shadows: &mut [f32],
    ) {
        let row = self.row(i);
        let nb = self.b_count();
        let add = |v: &mut f32, d: f64| *v = (f64::from(*v) + d) as f32;
        for b in 0..nb {
            let o = row + b * BONE_FLOATS;
            add(&mut self.data[o + 3], dx);
            add(&mut self.data[o + 7], dy);
            add(&mut self.data[o + 11], dz);
        }
        rig.x += dx;
        rig.z += dz;
        rig.floor_y += dy;
        add(&mut self.posed_at[i * 2], dx);
        add(&mut self.posed_at[i * 2 + 1], dz);
        let m = i * 16;
        if shadows[m + 15] != 0.0 {
            add(&mut shadows[m + 12], dx);
            add(&mut shadows[m + 13], dy);
            add(&mut shadows[m + 14], dz);
        }
        for h in [&mut self.heads, &mut self.head_joints] {
            add(&mut h[i * 3], dx);
            add(&mut h[i * 3 + 1], dy);
            add(&mut h[i * 3 + 2], dz);
        }
        for slot in CARRIED_SLOTS {
            let key = self.slot(slot)[i];
            if key == NONE {
                continue;
            }
            if let Some(p) = self.props.built(&self.prop_keys[key as usize]) {
                let mut p = p.prop.borrow_mut();
                let mm = p.matrices();
                add(&mut mm[m + 12], dx);
                add(&mut mm[m + 13], dy);
                add(&mut mm[m + 14], dz);
            }
        }
    }

    /// The bones of the set (`set.bones.len()`), known while posing.
    fn b_count(&self) -> usize {
        self.q_a.len() / 4
    }

    /// Moves this frame's placement by `ride`, a seat's move from rest in world space (`math`'s `compose` and
    /// `multiply` and the rig's `rotation_of`, step for step in the same float32 matrices).
    fn riding(&mut self, pl: &mut Placement, ride: &[f32; 16]) {
        let mut m = [0f64; 16];
        crate::math::compose(
            1.0,
            1.0,
            1.0,
            &[pl.qx, pl.qy, pl.qz, pl.qw],
            pl.x,
            pl.y,
            pl.z,
            &mut m,
        );
        let m32: [f32; 16] = m.map(|v| v as f32);
        let a: [f64; 16] = m32.map(f64::from);
        let b: [f64; 16] = ride.map(f64::from);
        let mut out = [0f64; 16];
        crate::math::multiply(&a, &b, &mut out);
        self.ride_m = out.map(|v| v as f32);
        let q = crate::characters::rig::rotation_of(&self.ride_m);
        (pl.qx, pl.qy, pl.qz, pl.qw) = (q[0], q[1], q[2], q[3]);
        pl.x = f64::from(self.ride_m[12]);
        pl.y = f64::from(self.ride_m[13]);
        pl.z = f64::from(self.ride_m[14]);
    }

    /// Cuddles (`CUDDLE`), carrying and changing a baby: who holds which baby, how far each grown-up's pick-up, hold
    /// and put-back have got, and the rows' order (a held baby posed after the one holding them).
    fn cuddles(
        &mut self,
        frame: &ResidentFrame,
        count: usize,
        dt: f64,
        play_rate: f64,
        anim_rate: f64,
    ) {
        use crate::characters::actions::{CARRY_LIFT, CUDDLE};
        use crate::characters::rig::ramp;
        let (curr, layout) = (frame.curr, frame.layout);
        let hl = layout.header_len;
        let ss = layout.sim_stride;
        let k = &layout.sim;
        let has = !k.action.is_nan() && !k.object.is_nan();
        let act = if has { self.cuddle_action } else { -1 };
        let changing = if has { self.change_action } else { -1 };
        let step = dt * anim_rate;
        let minutes_per_second =
            play_rate * game_minutes_per_second(layout.ticks_per_second, layout.ticks_per_minute);
        let per_minute = if minutes_per_second > 0.0 {
            anim_rate / minutes_per_second
        } else {
            f64::INFINITY
        };
        self.held_by.fill(-1);
        self.on_pad_of.fill(None);
        let o_of = |j: usize| hl + j as f64 * ss;
        let is_baby = |s: &Vec<Option<Box<SimRig>>>, b: usize| {
            s.get(b)
                .and_then(|r| r.as_ref())
                .is_some_and(|r| r.body.stage == "baby")
        };
        for j in 0..count {
            let Some(mut rig) = self.sims.get_mut(j).and_then(Option::take) else {
                continue;
            };
            let o = o_of(j);
            let obj = int(curr, o + k.object);
            let moving = at(curr, o + k.moving) > 0.0;
            rig.face_x = f64::NAN;
            let away =
                |c: &[f32], oo: f64| at(c, oo + k.away) != 0.0 && !at(c, oo + k.away).is_nan();
            // Carrying a baby (`CARRY`).
            let carried = k.carry.map_or(-1, |c| int(curr, o + c) - 1);
            if carried >= 0
                && (carried as usize) < count
                && carried as usize != j
                && is_baby(&self.sims, carried as usize)
                && !away(curr, o)
                && self.force.is_none()
            {
                if rig.carry_t < 0.0 || rig.cuddle_baby != carried {
                    rig.carry_t = 0.0;
                    rig.put_t = -1.0;
                    rig.carry_rate =
                        clamp((CUDDLE.pick + 0.4) / (CARRY_LIFT * per_minute), 1.0, 6.0);
                    rig.cuddle_t = -1.0;
                    rig.cuddle_out = -1.0;
                }
                rig.cuddle_baby = carried;
                rig.carry_t += step * rig.carry_rate;
                let t = if moving {
                    rig.carry_t.max(CUDDLE.pick + 1.0)
                } else {
                    rig.carry_t
                };
                rig.reach_w = ramp(t, 0.15, 0.9) * (1.0 - ramp(t, 1.5, 0.9));
                rig.hold_w = ramp(t, 1.5, 0.9);
                rig.lift_w = clamp((t - 1.35) / 1.05, 0.0, 1.0);
                let ob = o_of(carried as usize);
                if moving {
                    rig.cuddle_step = 0.0;
                } else {
                    let d = (at(curr, ob + k.x) - at(curr, o + k.x)).hypot(
                        self.ground_row(at(curr, ob + k.z)) - self.ground_row(at(curr, o + k.z)),
                    );
                    rig.cuddle_step = lerp(
                        (d - CUDDLE.rail - CUDDLE.reach).max(0.0) * ramp(t, 0.0, 0.7),
                        0.0,
                        ramp(t, 1.9, 0.7),
                    );
                    if rig.lift_w < 1.0 {
                        (rig.face_x, rig.face_z) =
                            (at(curr, ob + k.x), self.ground_row(at(curr, ob + k.z)));
                    }
                }
                self.held_by[carried as usize] = j as i16;
                self.sims[j] = Some(rig);
                continue;
            }
            if rig.carry_t >= 0.0 && rig.cuddle_baby >= 0 {
                // Put down where they go (the high chair, the crib): laid there from the arms.
                if rig.put_t < 0.0 {
                    rig.put_t = 0.0;
                }
                rig.put_t += step * rig.carry_rate;
                let u = rig.put_t;
                rig.reach_w = ramp(u, 0.1, 0.9) * (1.0 - ramp(u, 1.4, 0.8));
                rig.hold_w = 1.0 - ramp(u, 0.1, 0.9);
                rig.lift_w = if moving {
                    0.0
                } else {
                    1.0 - clamp((u - 0.1) / 1.05, 0.0, 1.0)
                };
                rig.cuddle_step = 0.0;
                if rig.lift_w > 0.0 {
                    self.held_by[rig.cuddle_baby as usize] = j as i16;
                } else {
                    rig.carry_t = -1.0;
                    rig.put_t = -1.0;
                    rig.cuddle_baby = -1;
                }
                self.sims[j] = Some(rig);
                continue;
            }
            // Changing the baby at the changing table (`CHANGE`).
            let mut changed: i32 = -1;
            if changing >= 0
                && int(curr, o + k.action) == changing
                && at(curr, o + k.pose) == STAND
                && !moving
                && !away(curr, o)
                && self.force.is_none()
            {
                let mut b = 0;
                while b < count && changed < 0 {
                    let ob = o_of(b);
                    if b != j
                        && is_baby(&self.sims, b)
                        && at(curr, ob + k.pose) == LIE
                        && int(curr, ob + k.object) == obj
                        && !away(curr, ob)
                    {
                        changed = b as i32;
                    }
                    b += 1;
                }
            }
            let crib = if changed >= 0 {
                self.object_by_id.get(&i64::from(obj)).cloned()
            } else {
                None
            };
            if let Some(crib) = crib {
                let minutes = self.use_length(&crib.def, "change", 10.0);
                let t_all = CUDDLE.pick + CUDDLE.put;
                if rig.change_t < 0.0 || rig.cuddle_baby != changed {
                    rig.change_t = 0.0;
                    rig.change_out = -1.0;
                    rig.change_min = 0.0;
                    rig.change_rate = clamp((2.0 * t_all + 1.5) / (minutes * per_minute), 1.0, 6.0);
                    rig.cuddle_t = -1.0;
                }
                rig.cuddle_baby = changed;
                rig.change_t += step * rig.change_rate;
                rig.change_min += dt * minutes_per_second;
                if rig.change_out >= 0.0 {
                    rig.change_out += step * rig.change_rate;
                } else if rig.change_t >= t_all
                    && (minutes - rig.change_min) * per_minute * rig.change_rate <= t_all
                {
                    rig.change_out = 0.0;
                }
                let out = rig.change_out >= 0.0;
                let t = if out { rig.change_out } else { rig.change_t };
                let lifting = t < CUDDLE.pick;
                let u = if lifting { t } else { t - CUDDLE.pick };
                if lifting {
                    rig.reach_w = ramp(u, 0.15, 0.9) * (1.0 - ramp(u, 1.5, 0.9));
                    rig.hold_w = ramp(u, 1.5, 0.9);
                    rig.lift_w = clamp((u - 1.35) / 1.05, 0.0, 1.0);
                } else {
                    rig.reach_w = ramp(u, 0.1, 0.9) * (1.0 - ramp(u, 1.4, 0.8));
                    rig.hold_w = 1.0 - ramp(u, 0.1, 0.9);
                    rig.lift_w = 1.0 - clamp((u - 0.1) / 1.05, 0.0, 1.0);
                }
                rig.cuddle_step = 0.0;
                let pad = if out { lifting } else { !lifting };
                if pad {
                    self.on_pad_of[changed as usize] = Some(crib);
                } else {
                    let ob = o_of(changed as usize);
                    (rig.face_x, rig.face_z) =
                        (at(curr, ob + k.x), self.ground_row(at(curr, ob + k.z)));
                }
                if rig.lift_w > 0.0 {
                    self.held_by[changed as usize] = j as i16;
                }
                self.sims[j] = Some(rig);
                continue;
            }
            if rig.change_t >= 0.0 {
                // Cut short: the baby back in the cot at once.
                rig.change_t = -1.0;
                rig.change_out = -1.0;
                rig.lift_w = 0.0;
                rig.hold_w = 0.0;
                rig.reach_w = 0.0;
                rig.cuddle_baby = -1;
            }
            let mut baby: i32 = -1;
            if act >= 0
                && int(curr, o + k.action) == act
                && at(curr, o + k.pose) == STAND
                && !moving
                && !away(curr, o)
                && self.force.is_none()
            {
                let mut b = 0;
                while b < count && baby < 0 {
                    let ob = o_of(b);
                    if b != j
                        && is_baby(&self.sims, b)
                        && at(curr, ob + k.pose) == LIE
                        && int(curr, ob + k.object) == obj
                        && !away(curr, ob)
                    {
                        baby = b as i32;
                    }
                    b += 1;
                }
            }
            if baby >= 0 {
                let crib = self.object_by_id.get(&i64::from(obj)).cloned();
                let minutes = self.cuddle_length(crib.as_ref().map_or("", |o| o.def.as_str()));
                if rig.cuddle_t < 0.0 || rig.cuddle_baby != baby {
                    rig.cuddle_t = 0.0;
                    rig.cuddle_out = -1.0;
                    rig.cuddle_min = 0.0;
                    rig.cuddle_rate = clamp(
                        (CUDDLE.pick + CUDDLE.put + 1.5) / (minutes * per_minute),
                        1.0,
                        6.0,
                    );
                }
                rig.cuddle_baby = baby;
                rig.cuddle_t += step * rig.cuddle_rate;
                rig.cuddle_min += dt * minutes_per_second;
                if rig.cuddle_out >= 0.0 {
                    rig.cuddle_out += step * rig.cuddle_rate;
                } else if rig.cuddle_t >= CUDDLE.pick
                    && (minutes - rig.cuddle_min) * per_minute * rig.cuddle_rate <= CUDDLE.put
                {
                    rig.cuddle_out = 0.0;
                }
                let t = rig.cuddle_t;
                let u = rig.cuddle_out;
                let ob = o_of(baby as usize);
                let d = (at(curr, ob + k.x) - at(curr, o + k.x)).hypot(
                    self.ground_row(at(curr, ob + k.z)) - self.ground_row(at(curr, o + k.z)),
                );
                let at_rail = (d - CUDDLE.rail - CUDDLE.reach).max(0.0);
                let clear = (d - CUDDLE.rail - CUDDLE.clear).max(0.0);
                if u < 0.0 {
                    rig.reach_w = ramp(t, 0.15, 0.9) * (1.0 - ramp(t, 1.5, 0.9));
                    rig.hold_w = ramp(t, 1.5, 0.9);
                    rig.lift_w = clamp((t - 1.35) / 1.05, 0.0, 1.0);
                    rig.cuddle_step = lerp(at_rail * ramp(t, 0.0, 0.7), clear, ramp(t, 1.9, 0.7));
                } else {
                    rig.reach_w = ramp(u, 0.1, 0.9) * (1.0 - ramp(u, 1.4, 0.8));
                    rig.hold_w = 1.0 - ramp(u, 0.1, 0.9);
                    rig.lift_w = 1.0 - clamp((u - 0.1) / 1.05, 0.0, 1.0);
                    rig.cuddle_step = lerp(
                        lerp(clear, at_rail, ramp(u, 0.0, 0.6)),
                        0.0,
                        ramp(u, 1.5, 0.7),
                    );
                }
            } else {
                // Not (or no longer) cuddling: cut short, the arms come down and the baby settles back into the crib.
                rig.cuddle_t = -1.0;
                rig.cuddle_out = -1.0;
                rig.cuddle_step = 0.0;
                rig.reach_w = (rig.reach_w - step * 3.0).max(0.0);
                rig.hold_w = (rig.hold_w - step * 1.6).max(0.0);
                rig.lift_w = (rig.lift_w - step * 1.6).max(0.0);
                let held_baby =
                    rig.cuddle_baby >= 0 && is_baby(&self.sims, rig.cuddle_baby as usize);
                let baby_pose = if rig.cuddle_baby >= 0 {
                    at(curr, o_of(rig.cuddle_baby as usize) + k.pose)
                } else {
                    f64::NAN
                };
                if at(curr, o + k.moving) > 0.0 || !held_baby || baby_pose != LIE {
                    rig.lift_w = 0.0;
                }
                if rig.lift_w <= 0.0 {
                    rig.cuddle_baby = -1;
                }
            }
            if rig.cuddle_baby >= 0 && rig.lift_w > 0.0 {
                self.held_by[rig.cuddle_baby as usize] = j as i16;
            }
            self.sims[j] = Some(rig);
        }
        let mut n = 0;
        for i in 0..count {
            if self.held_by[i] < 0 {
                self.order[n] = i as i16;
                n += 1;
            }
        }
        for i in 0..count {
            if self.held_by[i] >= 0 {
                self.order[n] = i as i16;
                n += 1;
            }
        }
    }

    /// How long the use shown as `anim` at an object of def `def` lasts (game minutes; `fallback` without one).
    fn use_length(&mut self, def: &str, anim_: &str, fallback: f64) -> f64 {
        let key = format!("{def}:{anim_}");
        if let Some(&m) = self.cuddle_minutes.get(&key) {
            return m;
        }
        let m = self
            .content
            .as_ref()
            .and_then(|c| c.object(def))
            .and_then(|d| {
                d.interactions
                    .iter()
                    .find(|it| it.anim.as_deref() == Some(anim_))
            })
            .map_or(fallback, |it| it.minutes);
        self.cuddle_minutes.insert(key, m);
        m
    }

    /// How long a cuddle at an object of def `def` lasts (game minutes; its interaction shown as `cuddle`).
    fn cuddle_length(&mut self, def: &str) -> f64 {
        if let Some(&m) = self.cuddle_minutes.get(def) {
            return m;
        }
        let m = self
            .content
            .as_ref()
            .and_then(|c| c.object(def))
            .and_then(|d| {
                d.interactions
                    .iter()
                    .find(|it| it.anim.as_deref() == Some("cuddle"))
            })
            .map_or(15.0, |it| it.minutes);
        self.cuddle_minutes.insert(def.to_string(), m);
        m
    }
}
