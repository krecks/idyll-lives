//! Carried things, tools, props in the hand and the things ridden (residents.ts `prop`, `writeHeld`, `writeHand`,
//! `writeMount`, `writeProp`, `writeCarried`, `writeSetDown`, `writeTool`), and the props' builds (`build_props`).

use super::frame::{LIE, SIT};
use super::*;
use crate::char_vehicles::{MOST_CADENCE, Mount};
use crate::characters::actions::{
    GUITAR, HOLD_DROP, HandProp, PropGrip, SET_DOWN_SIDE, set_down_spots, spot_on, station_prop,
    station_spots,
};
use crate::characters::clips::shot::rim_of;
use crate::characters::props::{BallRound, Hands, palm_at, place_frame, place_hand, place_prop};
use crate::characters::rig::{lerp_angle, set_frame, unit};
use client_base::content_types_a::{Grip, Hold, ItemDef};
use client_base::noise::{clamp, lerp, smooth};

/// How far (m) to `station`'s right of its middle Sim `rig` stands (in its own frame): the half of it they cook at.
fn station_side(rig: &SimRig, station: &PlacedObject) -> f64 {
    let f = station.yaw;
    (rig.x - station.cx) * f.cos() - (rig.z - station.cz) * f.sin()
}

impl<V: ResidentView> Characters<V> {
    /// The id of prop key `key` (interned once).
    pub(crate) fn intern(&mut self, key: &str) -> u32 {
        if let Some(&id) = self.prop_ids.get(key) {
            return id;
        }
        let id = self.prop_keys.len() as u32;
        self.prop_keys.push(key.to_string());
        self.prop_ids.insert(key.to_string(), id);
        self.prop_uses.push(0);
        id
    }

    pub(crate) fn slot(&self, slot: Slot) -> &Vec<u32> {
        match slot {
            Slot::Held => &self.held_prop,
            Slot::Tool => &self.tool_prop,
            Slot::Left => &self.left_prop,
            Slot::Right => &self.right_prop,
            Slot::Hand => &self.hand_prop,
            Slot::Mount(k) => &self.mount_props[k],
        }
    }
    fn slot_mut(&mut self, slot: Slot) -> &mut Vec<u32> {
        match slot {
            Slot::Held => &mut self.held_prop,
            Slot::Tool => &mut self.tool_prop,
            Slot::Left => &mut self.left_prop,
            Slot::Right => &mut self.right_prop,
            Slot::Hand => &mut self.hand_prop,
            Slot::Mount(k) => &mut self.mount_props[k],
        }
    }

    /// Whether prop `id` is built (a template with matrices); starts building it the first time (`build_props`).
    fn prop(&mut self, id: u32) -> bool {
        let key = &self.prop_keys[id as usize];
        if self.props.built(key).is_some() {
            return true;
        }
        if let Some(token) = self.props.begin(key) {
            self.props_wanted.push(id);
            self.props_tokens.push(token);
        }
        false
    }

    /// The built prop `id` (its matrices written in place).
    pub(crate) fn built(&self, id: u32) -> Option<std::cell::RefMut<'_, V::Prop>> {
        if id == NONE {
            return None;
        }
        self.props
            .built(&self.prop_keys[id as usize])
            .map(|p| p.prop.borrow_mut())
    }

    /// Builds the props asked for since (the owner awaits this between frames; the TS's view promise), then fetches
    /// the beds' bedding colours asked for.
    pub async fn build_props(&mut self) {
        while let Some(id) = self.props_wanted.pop() {
            let token = self.props_tokens.pop().unwrap();
            let key = self.prop_keys[id as usize].clone();
            let built = self.view.build_prop(&key).await;
            self.props.finish(&key, token, built.map(PropCell::new));
            // (Built, paused: those holding it are posed again, in its matrices.)
            self.still_key += 1.0;
        }
        while let Some((key, entry, part)) = self.bedding_wanted.pop() {
            let c = self.view.file_colour(entry.as_deref(), &part).await;
            self.bedding_colours.insert(key, c);
        }
    }

    /// Whether props are waiting to be built (`build_props`).
    pub fn props_pending(&self) -> bool {
        !self.props_wanted.is_empty() || !self.bedding_wanted.is_empty()
    }

    /// A model file that failed has come: the props drawn without it are built again (`refresh_props` only).
    pub fn model_file_arrived(&mut self, url: &str) {
        if !self.refresh_props {
            return;
        }
        let keys = self.props.invalidate(url);
        if keys.is_empty() {
            return;
        }
        self.props.hide_stale(None);
        for k in keys {
            let id = self.intern(&k);
            self.prop(id);
        }
        self.props.dispose_stale(None);
        self.still_key += 1.0;
    }

    /// Per frame: a prop nobody holds or works with isn't drawn.
    pub(crate) fn show_props(&mut self) {
        let count = self.sims.len().min(MAX_CHARACTERS);
        let (props, ids, uses, view) =
            (&self.props, &self.prop_ids, &self.prop_uses, &mut self.view);
        props.for_each_built(|p, key| {
            let used = ids.get(key).is_some_and(|&id| uses[id as usize] > 0);
            view.show_prop(&mut p.prop.borrow_mut(), if used { count } else { 0 });
        });
    }

    /// Sim row `i` draws prop `key` (NONE: none) in `slot`; the old one's matrix is cleared. Whether its matrices are there.
    pub(crate) fn write_prop(&mut self, slot: Slot, i: usize, key: u32) -> bool {
        let old = self.slot(slot)[i];
        if old != NONE
            && old != key
            && let Some(mut p) = self.built(old)
        {
            p.matrices()[i * 16..i * 16 + 16].fill(0.0);
        }
        if old != key {
            if old != NONE {
                self.prop_uses[old as usize] = self.prop_uses[old as usize].saturating_sub(1);
            }
            if key != NONE {
                self.prop_uses[key as usize] += 1;
            }
        }
        self.slot_mut(slot)[i] = key;
        key != NONE && self.prop(key)
    }

    /// What Sim row `i` holds of the object it uses (content `held`), placed by the hands as just posed.
    pub(crate) fn write_held(&mut self, rig: &SimRig, i: usize, pose: f64, moving: bool) {
        let obj = if !moving && rig.tag_known && pose != SIT && !self.is_rising(&rig.cur.key) {
            rig.use_obj.clone()
        } else {
            None
        };
        let held = obj.as_ref().and_then(|o| o.held.as_ref());
        let grip = held
            .as_ref()
            .map(|h| h.grip)
            .filter(|&g| (g == Grip::Bar) == (pose == LIE));
        let left_key = if grip == Some(Grip::Pair) {
            self.intern(&held.as_ref().unwrap().keys[0])
        } else {
            NONE
        };
        let left = self.write_prop(Slot::Left, i, left_key);
        let right_key = match grip {
            Some(g) => held
                .as_ref()
                .unwrap()
                .keys
                .get(if g == Grip::Pair { 1 } else { 0 })
                .map_or(NONE, |k| self.intern(k)),
            None => NONE,
        };
        let right = self.write_prop(Slot::Right, i, right_key);
        let (Some(grip), Some(held)) = (grip, held) else {
            return;
        };
        let b = self.b;
        let s = rig.scale;
        let size = s.min(1.0);
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        if grip == Grip::Pair {
            // A dumbbell in each fist, lying across it, level.
            for (on, bone, side, slot) in [
                (left, b.hand_l, -1.0, left_key),
                (right, b.hand_r, 1.0, right_key),
            ] {
                if !on {
                    continue;
                }
                palm_at(&self.scratch, rig, bone, side, &mut self.palm);
                let pl = self.palm.map(f64::from);
                set_frame(
                    &mut self.frame3,
                    fz,
                    0.0,
                    -fx,
                    0.0,
                    1.0,
                    0.0,
                    fx,
                    0.0,
                    fz,
                    pl[0],
                    pl[1],
                    pl[2],
                );
                if let Some(mut p) = self.built(slot) {
                    place_frame(p.matrices(), i, &self.frame3, size);
                }
            }
            return;
        }
        if !right {
            return;
        }
        palm_at(&self.scratch, rig, b.hand_l, -1.0, &mut self.palm);
        let [lx, ly, lz] = self.palm.map(f64::from);
        palm_at(&self.scratch, rig, b.hand_r, 1.0, &mut self.palm);
        let pl = self.palm.map(f64::from);
        if grip == Grip::Bar {
            // Across both palms, level.
            let [x, y, z] = unit(pl[0] - lx, pl[1] - ly, pl[2] - lz).map(f64::from);
            let [ux, uy, uz] = unit(-x * y, 1.0 - y * y, -z * y).map(f64::from);
            set_frame(
                &mut self.frame3,
                x,
                y,
                z,
                ux,
                uy,
                uz,
                y * uz - z * uy,
                z * ux - x * uz,
                x * uy - y * ux,
                (pl[0] + lx) / 2.0,
                (pl[1] + ly) / 2.0,
                (pl[2] + lz) / 2.0,
            );
            if let Some(mut p) = self.built(right_key) {
                place_frame(p.matrices(), i, &self.frame3, 1.0);
            }
            return;
        }
        let top_id = self.intern(&held.keys[0]);
        let Some(top) = self.built(top_id).map(|p| p.top()) else {
            return;
        };
        if grip == Grip::Guitar {
            // Upright along its neck from where its body rests against the belly to the left hand; its face to the front.
            let reach_g = self.guitar_reach(rig);
            let t = &self.scratch.world_t;
            let g = GUITAR;
            let k = s * rig.size;
            let sp = b.spine_01 * 3;
            let bx = f64::from(t[sp]) + (fx * g.out + fz * g.right) * k;
            let by = f64::from(t[sp + 1]) + (g.up + g.up_short * (1.0 - reach_g)) * k;
            let bz = f64::from(t[sp + 2]) + (fz * g.out - fx * g.right) * k;
            let [yx, yy, yz] = unit(lx - bx, ly - by, lz - bz).map(f64::from);
            let d = fx * yx + fz * yz;
            let [zx, zy, zz] = unit(fx - yx * d, -yy * d, fz - yz * d).map(f64::from);
            let along = top[1] * g.body * size;
            set_frame(
                &mut self.frame3,
                yy * zz - yz * zy,
                yz * zx - yx * zz,
                yx * zy - yy * zx,
                yx,
                yy,
                yz,
                zx,
                zy,
                zz,
                bx - yx * along,
                by - yy * along,
                bz - yz * along,
            );
            if let Some(mut p) = self.built(right_key) {
                place_frame(p.matrices(), i, &self.frame3, size);
            }
            return;
        }
        // A pole: its top in the hands, its foot on the floor ahead, as far as it reaches; turned only up and down.
        let both = (pl[0] - lx).hypot(pl[1] - ly).hypot(pl[2] - lz) < 0.35 * s;
        let gx = if both { (pl[0] + lx) / 2.0 } else { pl[0] };
        let gy = if both { (pl[1] + ly) / 2.0 } else { pl[1] };
        let gz = if both { (pl[2] + lz) / 2.0 } else { pl[2] };
        let reach = top[1].hypot(top[2]) * size;
        let high = (gy - rig.floor_y).min(reach * 0.99);
        let ahead = (reach * reach - high * high).sqrt();
        let turn = (-ahead).atan2(high) - top[2].atan2(top[1]);
        let c = turn.cos();
        let n = turn.sin();
        set_frame(
            &mut self.frame3,
            fz,
            0.0,
            -fx,
            fx * n,
            c,
            fz * n,
            fx * c,
            -n,
            fz * c,
            gx + fx * ahead,
            rig.floor_y,
            gz + fz * ahead,
        );
        if let Some(mut p) = self.built(right_key) {
            place_frame(p.matrices(), i, &self.frame3, size);
        }
    }

    /// How long the guitar Sim `rig` plays is for its size: 0 short (a ukulele) to 1 long (a guitar; also while it loads).
    pub(crate) fn guitar_reach(&mut self, rig: &SimRig) -> f64 {
        let key = rig
            .use_obj
            .as_ref()
            .and_then(|o| o.held.as_ref())
            .and_then(|h| h.keys.first())
            .map_or("", String::as_str);
        let id = self.intern(key);
        match self.built(id).map(|p| p.top()) {
            Some(top) => clamp(
                (top[1] * rig.scale.min(1.0) / rig.scale - GUITAR.short)
                    / (GUITAR.long - GUITAR.short),
                0.0,
                1.0,
            ),
            None => 1.0,
        }
    }

    /// The prop in a Sim's hand for what they do (`ACTIONS[tag].prop`); none while walking, talking, lying, sitting
    /// down or getting up.
    pub(crate) fn hand_prop_of(
        &mut self,
        rig: &SimRig,
        pose: f64,
        busy: bool,
        tag: &str,
        plate: &str,
        carried: bool,
    ) -> Option<&'static HandProp> {
        let still = !busy
            && rig.tag_known
            && rig.walk_t < 0.0
            && pose != LIE
            && !self.is_rising(&rig.cur.key);
        if !still {
            return None;
        }
        let height = rig.body.height * rig.scale;
        let how = rig.use_obj.as_ref().map_or("", |o| o.how(tag));
        self.actions
            .get(tag, how, height, plate, pose == SIT, carried)
            .and_then(|a| a.prop)
    }

    /// Prop `p` in Sim row `i`'s hand, placed by the hands as just posed; not outside the clips it is held in.
    pub(crate) fn write_hand(&mut self, rig: &SimRig, i: usize, p: Option<&'static HandProp>) {
        let shown = p.filter(|p| hand_shown(rig, p));
        if shown.is_some_and(|s| s.rest) && rig.use_id >= 0 {
            self.rest_taken.insert(i64::from(rig.use_id));
        }
        if shown.is_some_and(|s| s.feeds) {
            // (Thrown out a metre or so in front of them.)
            let k = self.seed_count * 3;
            self.seed_count += 1;
            self.seed[k] = (rig.x + rig.yaw.sin() * 1.1) as f32;
            self.seed[k + 1] = (rig.z + rig.yaw.cos() * 1.1) as f32;
            self.seed[k + 2] = i as f32;
        }
        let key = shown.map_or(NONE, |s| self.intern(s.key));
        let has = self.write_prop(Slot::Hand, i, key);
        let Some(shown) = shown else { return };
        if !has {
            return;
        }
        let b = self.b;
        let mut palms = [0f32; 6];
        let mut quats = [0f32; 8];
        let mut head = [0f32; 3];
        palm_at(&self.scratch, rig, b.hand_r, 1.0, &mut self.palm);
        palms[..3].copy_from_slice(&self.palm);
        palm_at(&self.scratch, rig, b.hand_l, -1.0, &mut self.palm);
        palms[3..].copy_from_slice(&self.palm);
        let q = &self.scratch.world_q;
        let t = &self.scratch.world_t;
        for k in 0..4 {
            quats[k] = q[b.hand_r * 4 + k];
            quats[4 + k] = q[b.hand_l * 4 + k];
            self.head_q[k] = q[b.head * 4 + k];
        }
        for k in 0..3 {
            head[k] = t[b.head * 3 + k];
        }
        let ball = if shown.grip == PropGrip::Ball {
            self.ball_round(rig)
        } else {
            false
        };
        // (The baby fed: their mouth, a little up from the head joint as last posed; they're posed after the one holding them.)
        let baby = if shown.grip == PropGrip::Aim {
            rig.cuddle_baby
        } else {
            -1
        };
        let aim = if baby >= 0 && self.head_joints[baby as usize * 3 + 1] != 0.0 {
            let bb = baby as usize;
            self.aim_at
                .copy_from_slice(&self.head_joints[bb * 3..bb * 3 + 3]);
            let sc = self
                .sims
                .get(bb)
                .and_then(|r| r.as_ref())
                .map_or(1.0, |r| r.scale);
            self.aim_at[1] = (f64::from(self.aim_at[1]) + 0.026 * sc) as f32;
            true
        } else {
            false
        };
        let clip = rig.cur.key.as_str();
        let h = Hands {
            palms: &palms,
            quats: &quats,
            head: &head,
            yaw: rig.yaw,
            floor_y: rig.floor_y,
            scale: rig.scale,
            size: rig.scale.min(1.0),
            ball: if ball {
                Some(BallRound {
                    clip,
                    t: self.ball_t,
                    rim: &self.ball_rim,
                    feet: &self.ball_feet,
                })
            } else {
                None
            },
            aim: if aim { Some(&self.aim_at) } else { None },
            head_q: Some(&self.head_q),
        };
        if let Some(mut p) = self.built(key) {
            place_hand(p.matrices(), i, shown, &h);
        }
    }

    /// The basketball's round: the shot clip playing and how far into it, the rim, and where they stand.
    fn ball_round(&mut self, rig: &SimRig) -> bool {
        let Some(rim) = rim_of(&rig.cur.key) else {
            return false;
        };
        let (Some(obj), Some(clip)) = (&rig.use_obj, &rig.cur.clip) else {
            return false;
        };
        let d = clip.duration;
        let f = (f64::from(obj.rot) * std::f64::consts::PI) / 2.0;
        self.ball_rim = [
            (obj.cx + f.sin() * rim.z) as f32,
            (rig.floor_y + rim.y) as f32,
            (obj.cz + f.cos() * rim.z) as f32,
        ];
        self.ball_feet = [rig.x as f32, rig.z as f32];
        self.ball_t = ((rig.cur.time % d) + d) % d;
        true
    }

    /// The thing Sim row `i` rides, drawn by its nodes: under them as they ride, its wheels turned by the way they've
    /// gone and a bike's cranks with its back wheel; between its place and there as they get on or off.
    pub(crate) fn write_mount(&mut self, rig: &SimRig, i: usize, dt: f64) {
        let id = self.mount_id[i];
        let obj = if id >= 0 {
            self.object_by_id.get(&i64::from(id)).cloned()
        } else {
            None
        };
        let on = f64::from(self.mount_on[i]);
        let ride = obj.as_ref().and_then(|o| o.ride.clone());
        let (Some(obj), Some(ride)) = (obj, ride) else {
            for k in 0..4 {
                self.write_prop(Slot::Mount(k), i, NONE);
            }
            return;
        };
        if on <= 0.0 {
            for k in 0..4 {
                self.write_prop(Slot::Mount(k), i, NONE);
            }
            return;
        }
        let m: Mount = ride.mount;
        // The way gone (m), and the cranks round with the back wheel (no quicker than `MOST_CADENCE`).
        let way = if self.mounting.is_some() {
            rig.speed * dt
        } else {
            0.0
        };
        self.wheel_turn[i] = ((f64::from(self.wheel_turn[i]) + way) % 1e4) as f32;
        let back = m.wheels[m.wheels.len() - 1].r;
        if let Some(c) = m.cranks {
            self.crank_turn[i] = ((f64::from(self.crank_turn[i])
                + (way / back / c.gear).min(MOST_CADENCE * std::f64::consts::PI * 2.0 * dt))
                % (std::f64::consts::PI * 2.0)) as f32;
        }
        let e = smooth(on);
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        let park = self.park_at[i];
        let x = lerp(park.map_or(obj.cx, |p| p.x), rig.x - fx * m.seat.0, e);
        let z = lerp(park.map_or(obj.cz, |p| p.z), rig.z - fz * m.seat.0, e);
        let yaw = lerp_angle(
            park.map_or(ride.yaw, |p| p.yaw),
            rig.yaw - std::f64::consts::PI / 2.0,
            e,
        );
        let mut base = [0f64; 16];
        crate::math::compose(
            1.0,
            1.0,
            1.0,
            &[0.0, (yaw / 2.0).sin(), 0.0, (yaw / 2.0).cos()],
            x,
            rig.floor_y * e,
            z,
            &mut base,
        );
        let base32 = base.map(|v| v as f32);
        self.mount_m[0] = base32;
        let nodes = ride.keys.len();
        for k in 0..nodes.min(4) {
            let key = self.intern(&ride.keys[k]);
            let has = self.write_prop(Slot::Mount(k), i, key);
            let pivot = self.built(key).and_then(|p| {
                p.pivot()
                    .map(|v| [f64::from(v[12]), f64::from(v[13]), f64::from(v[14])])
            });
            let (true, Some([px, py, pz])) = (has, pivot) else {
                continue;
            };
            // Each node turned about its axle: the wheels forward as they roll, the cranks round to where the feet are.
            let w = k as i64 - m.still.len() as i64;
            let wheel = if w >= 0 && (w as usize) < m.wheels.len() {
                Some(m.wheels[w as usize])
            } else {
                None
            };
            let angle = match (wheel, m.cranks) {
                (Some(wh), _) => -f64::from(self.wheel_turn[i]) / wh.r,
                (None, Some(c)) if w as usize == m.wheels.len() => {
                    -(c.rest + f64::from(self.crank_turn[i]))
                }
                _ => 0.0,
            };
            let out = if angle != 0.0 {
                let mut turn = [0f64; 16];
                crate::math::compose(
                    1.0,
                    1.0,
                    1.0,
                    &[0.0, 0.0, (angle / 2.0).sin(), (angle / 2.0).cos()],
                    0.0,
                    0.0,
                    0.0,
                    &mut turn,
                );
                // (Through float32, as the TS's scratch matrices.)
                let mut t32 = turn.map(|v| v as f32);
                let tf = |i: usize| f64::from(t32[i]);
                let (a, bb, c) = (
                    px - (tf(0) * px + tf(4) * py + tf(8) * pz),
                    py - (tf(1) * px + tf(5) * py + tf(9) * pz),
                    pz - (tf(2) * px + tf(6) * py + tf(10) * pz),
                );
                t32[12] = a as f32;
                t32[13] = bb as f32;
                t32[14] = c as f32;
                let mut o = [0f64; 16];
                crate::math::multiply(&t32.map(f64::from), &base32.map(f64::from), &mut o);
                o.map(|v| v as f32)
            } else {
                base32
            };
            if let Some(mut p) = self.built(key) {
                p.matrices()[i * 16..i * 16 + 16].copy_from_slice(&out);
            }
        }
        for k in nodes..4 {
            self.write_prop(Slot::Mount(k), i, NONE);
        }
    }

    /// The model key of item `item` (`item.model ?? item.<id>`), interned.
    fn item_key(&mut self, item: &ItemDef) -> u32 {
        if let Some(&k) = self.item_keys.get(&item.id) {
            return k;
        }
        let key = item
            .model
            .clone()
            .unwrap_or_else(|| format!("item.{}", item.id));
        let k = self.intern(&key);
        self.item_keys.insert(item.id.clone(), k);
        k
    }

    /// What Sim row `i` carries (`item`): on the right palm (`side` -1: the left), or held in front between both palms.
    pub(crate) fn write_carried(
        &mut self,
        rig: &SimRig,
        i: usize,
        item: Option<&ItemDef>,
        side: f64,
    ) {
        let key = item.map_or(NONE, |it| self.item_key(it));
        let has = self.write_prop(Slot::Held, i, key);
        let Some(item) = item else { return };
        if !has {
            return;
        }
        let b = self.b;
        let both = item.hold == Some(Hold::Both);
        let (bone, s) = if side > 0.0 || both {
            (b.hand_r, 1.0)
        } else {
            (b.hand_l, -1.0)
        };
        palm_at(&self.scratch, rig, bone, s, &mut self.palm);
        let [mut x, mut y, mut z] = self.palm.map(f64::from);
        if both {
            palm_at(&self.scratch, rig, b.hand_l, -1.0, &mut self.palm);
            x = (x + f64::from(self.palm[0])) / 2.0;
            y = (y + f64::from(self.palm[1])) / 2.0;
            z = (z + f64::from(self.palm[2])) / 2.0;
        }
        if let Some(mut p) = self.built(key) {
            place_prop(
                p.matrices(),
                i,
                x,
                y - HOLD_DROP * rig.scale,
                z,
                rig.yaw,
                rig.scale.min(1.0),
            );
        }
    }

    /// What Sim row `i` carried in, put down on the station it works at: at its place there, else beside the tool.
    pub(crate) fn write_set_down(
        &mut self,
        rig: &SimRig,
        i: usize,
        item: Option<&ItemDef>,
        tag: &str,
        station: Option<&Rc<PlacedObject>>,
    ) {
        let key = match (item, station) {
            (Some(it), Some(_)) => self.item_key(it),
            _ => NONE,
        };
        let has = self.write_prop(Slot::Held, i, key);
        let Some(station) = station else { return };
        if !has {
            return;
        }
        let f = station.yaw;
        let side = station_side(rig, station);
        let at = spot_on(set_down_spots(&station.def, tag), side);
        let spot = self.tool_spot(rig, station, tag);
        let surface = self
            .content
            .as_ref()
            .and_then(|c| c.object(&station.def))
            .and_then(|d| d.surface.as_ref())
            .map(|s| s.height);
        let fallback = self
            .content
            .as_ref()
            .and_then(|c| c.cooking.default_surface_height)
            .unwrap_or(0.9);
        let top = at
            .map(|a| a[2])
            .or(surface)
            .or(spot.map(|s| s[2]))
            .unwrap_or(fallback);
        let sgn = |v: f64| {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        };
        let x = match (at, spot) {
            (Some(a), _) => a[0],
            (None, Some(s)) => {
                s[0] + sgn(if s[0] == 0.0 || s[0].is_nan() {
                    1.0
                } else {
                    s[0]
                }) * SET_DOWN_SIDE
            }
            _ => SET_DOWN_SIDE,
        };
        let z = match (at, spot) {
            (Some(a), _) => a[1],
            (None, Some(s)) => s[1],
            _ => 0.0,
        };
        if let Some(mut p) = self.built(key) {
            place_prop(
                p.matrices(),
                i,
                station.cx + x * f.cos() + z * f.sin(),
                rig.floor_y + top,
                station.cz - x * f.sin() + z * f.cos(),
                f,
                1.0,
            );
        }
    }

    /// The tool on the station Sim row `i` cooks at (by action tag): at its place (`tool_spot`).
    pub(crate) fn write_tool(
        &mut self,
        rig: &SimRig,
        i: usize,
        tag: &str,
        station: Option<&Rc<PlacedObject>>,
    ) {
        let prop = station_prop(tag);
        let spot = match (station, prop) {
            (Some(s), Some(_)) => self.tool_spot(rig, s, tag),
            _ => None,
        };
        let key = match (spot, prop) {
            (Some(_), Some(p)) => self.intern(p),
            _ => NONE,
        };
        let has = self.write_prop(Slot::Tool, i, key);
        let (Some(station), Some([x, z, y])) = (station, spot) else {
            return;
        };
        if !has {
            return;
        }
        let f = station.yaw;
        if let Some(mut p) = self.built(key) {
            place_prop(
                p.matrices(),
                i,
                station.cx + x * f.cos() + z * f.sin(),
                rig.floor_y + y,
                station.cz - x * f.sin() + z * f.cos(),
                rig.yaw,
                1.0,
            );
        }
    }

    /// Where on `station` (its own frame) the tool of Sim `rig`'s step `tag` goes; None: done inside it, not drawn.
    pub(crate) fn tool_spot(
        &self,
        rig: &SimRig,
        station: &PlacedObject,
        tag: &str,
    ) -> Option<[f64; 3]> {
        let side = station_side(rig, station);
        let spots = station_spots(&station.def, tag);
        if spots.is_some() {
            return spot_on(spots, side);
        }
        let def = self.content.as_ref().and_then(|c| c.object(&station.def));
        let top = def
            .and_then(|d| d.surface.as_ref())
            .map(|s| s.height)
            .or_else(|| {
                self.content
                    .as_ref()
                    .and_then(|c| c.cooking.default_surface_height)
            })
            .unwrap_or(0.9);
        let width = def
            .and_then(|d| d.surface.as_ref())
            .and_then(|s| s.size)
            .map(|s| s.0)
            .or_else(|| def.and_then(|d| d.footprint).map(|f| f.0))
            .unwrap_or(1.0);
        let mid = def
            .and_then(|d| d.surface.as_ref())
            .and_then(|s| s.at)
            .map_or(0.0, |a| a.0);
        let half = (width / 2.0 - TOOL_END_MARGIN).max(0.0);
        let f = station.yaw;
        let ahead = (rig.x - station.cx) * f.sin() + (rig.z - station.cz) * f.cos();
        let sgn = if ahead > 0.0 {
            1.0
        } else if ahead < 0.0 {
            -1.0
        } else {
            0.0
        };
        Some([
            (mid + half).min((mid - half).max(side)),
            sgn * 0.15f64.min(ahead.abs() * 0.3),
            top + 0.005,
        ])
    }

    /// How far (m) Sim `rig` steps in from where it stands, and across, to work at the tool on `station`.
    pub(crate) fn station_reach(
        &self,
        rig: &SimRig,
        station: &PlacedObject,
        tag: &str,
    ) -> (f64, f64) {
        let Some(spot) = self.tool_spot(rig, station, tag) else {
            return (0.0, 0.0);
        };
        let fx = rig.yaw.sin();
        let fz = rig.yaw.cos();
        let f = station.yaw;
        let sx = station.cx + spot[0] * f.cos() + spot[1] * f.sin();
        let sz = station.cz - spot[0] * f.sin() + spot[1] * f.cos();
        let ahead = (sx - rig.x) * fx + (sz - rig.z) * fz;
        let across = (sx - rig.x) * fz - (sz - rig.z) * fx;
        let slots = self
            .content
            .as_ref()
            .and_then(|c| c.object(&station.def))
            .and_then(|d| d.slots)
            .unwrap_or(1.0);
        let along = if slots > 1.0 {
            STATION_ALONG_SHARED
        } else {
            STATION_ALONG_MAX
        };
        (
            STATION_STEP_MAX.min((ahead - STATION_REACH * rig.scale).max(0.0)),
            along.min((-along).max(across)),
        )
    }
}

/// Whether prop `p` is in the hand now: while one of its clips plays (or, seated, its upper layer), in its `during`.
fn hand_shown(rig: &SimRig, p: &HandProp) -> bool {
    if p.clips.is_empty() {
        return true;
    }
    let on = if p.clips.contains(&rig.cur.key) {
        Some(&rig.cur)
    } else if rig.upper_w > 0.5 && p.clips.contains(&rig.upper.key) {
        Some(&rig.upper)
    } else {
        None
    };
    let Some(on) = on else { return false };
    let Some(clip) = &on.clip else { return false };
    if p.during.is_empty() {
        return true;
    }
    let d = clip.duration;
    let f = if clip.looped {
        ((on.time % d) + d) % d / d
    } else {
        on.time / d
    };
    p.during.iter().any(|[a, b]| f >= *a && f <= *b)
}
