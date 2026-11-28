//! Faces: blinks, gaze, expressions and the mouth speaking (residents.ts `animateFace`, `speak`, `babble`).

use super::frame::LIE;
use super::*;
use crate::char_socials::anim;
use crate::characters::actions::is_lying;
use crate::characters::expressions::{
    ASLEEP, COLD, FRIENDLY, HUG, KISS, LAUGH, NONE, PartialFace, expression_of, social_face,
};
use crate::characters::face::{FACE_KEYS, Face};
use crate::characters::pose::add_local;
use crate::characters::rig::{BABBLE, eyes_below_top, speaking, wrap_angle};
use client_base::noise::{clamp, hash_int, smooth};
use client_media::visemes::{ENERGY_RATE, VisemeTrack};

/// `?debug`'s expression override: face numbers set over a neutral face, its eyes closed, talking, raw morph channels,
/// a viseme held.
#[derive(Clone, Debug, Default)]
pub struct FaceDebug {
    pub face: Vec<(&'static str, f64)>,
    pub mood: Option<String>,
    pub closed: Option<f64>,
    pub talk: bool,
    pub channels: Vec<(String, f64)>,
    pub viseme: Option<usize>,
}

/// `face[key]` of a partial face (None: not set).
fn part(p: &PartialFace, key: &str) -> Option<f64> {
    match key {
        "smile" => p.smile,
        "frown" => p.frown,
        "browDown" => p.brow_down,
        "browUp" => p.brow_up,
        "browIn" => p.brow_in,
        "lidL" => p.lid_l,
        "gazeDown" => p.gaze_down,
        "press" => p.press,
        _ => None,
    }
}
/// `Object.assign(face, p)`, its mood written into the face's own string (no allocation).
fn assign(face: &mut Face, p: &PartialFace) {
    for k in FACE_KEYS {
        if let Some(v) = part(p, k) {
            face.set(k, v);
        }
    }
    if let Some(m) = p.mood {
        set_mood(face, m);
    }
}
fn set_mood(face: &mut Face, m: &str) {
    match &mut face.mood {
        Some(s) => {
            s.clear();
            s.push_str(m);
        }
        None => face.mood = Some(m.to_string()),
    }
}
/// `Object.assign(face, NEUTRAL)`.
fn neutral_into(face: &mut Face) {
    for k in FACE_KEYS {
        face.set(k, 0.0);
    }
    set_mood(face, "");
}

impl<V: ResidentView> Characters<V> {
    /// Face: blinks at irregular intervals, eyes that look at the conversation partner (or now and then at the camera
    /// / around), an expression from the Sim's emotion and conversation, and the mouth moving while it speaks.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn animate_face(
        &mut self,
        set: &CharacterSet,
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
        let (Some(eye_l), Some(eye_r)) = (b.eye_l, b.eye_r) else {
            return;
        };
        let Some(mut mixer) = self.mixer.take() else {
            return;
        };
        let partner_rig = partner
            .and_then(|p| self.sims.get(p))
            .and_then(|r| r.as_deref());
        let pair = partner_rig.map_or(i as i32, |p| (i as i32).min(p.id));
        let asleep = pose == LIE
            && is_lying(&rig.cur.key)
            && (!rig.tag_known || rig.tag == "sleep" || rig.tag == "nap");

        // Target expression: the friendly resting face, then the emotion, then the conversation / activity on top.
        let mut tgt = std::mem::take(&mut self.face_tmp);
        let emotion = usize::try_from(rig.emotion - 1)
            .ok()
            .and_then(|e| self.emotion_ids.get(e))
            .map_or("", String::as_str);
        neutral_into(&mut tgt);
        let warmth = if COLD.contains(&emotion) {
            0.0
        } else {
            rig.warmth
        };
        if warmth > 0.0 {
            for k in FACE_KEYS {
                tgt.set(k, tgt.get(k) + part(&FRIENDLY, k).unwrap_or(0.0) * warmth);
            }
        }
        assign(&mut tgt, &expression_of(emotion).unwrap_or(NONE));
        let mut eyes_closed = 0.0;
        let mut talking = false;
        let reaction = if social != 0 {
            social_face(&rig.cur.key)
        } else {
            None
        };
        if let Some(r) = reaction {
            assign(&mut tgt, &r);
        } else if social != 0 {
            let me = speaking(pair, role, time);
            match social as u32 {
                anim::LAUGH => {
                    if rig.cur.key == "laugh" {
                        assign(&mut tgt, &LAUGH);
                        tgt.jaw = 0.1 + 0.2 * (time * 11.0 + i as f64).sin().abs();
                    } else {
                        tgt.smile = tgt.smile.max(0.5);
                        talking = me;
                    }
                }
                anim::FLIRT => {
                    assign(&mut tgt, &expression_of("flirty").unwrap_or(NONE));
                    talking = me;
                }
                anim::ARGUE | anim::FIGHT => {
                    assign(&mut tgt, &expression_of("angry").unwrap_or(NONE));
                    talking = me || social as u32 == anim::FIGHT;
                }
                anim::KISS => {
                    assign(&mut tgt, &KISS);
                    eyes_closed = 1.0;
                }
                anim::HUG => {
                    assign(&mut tgt, &HUG);
                    eyes_closed = 0.85;
                }
                _ => {
                    talking = me;
                    if !me {
                        tgt.smile = tgt.smile.max(0.35);
                    }
                }
            }
        } else if rig.tag == "sing" || (rig.tag == "talk" && rig.cur.key == "talk") {
            talking = true;
            tgt.smile = tgt.smile.max(0.4);
        }
        if rig.tag == "meditate" {
            eyes_closed = 1.0;
        }
        if ["read", "type", "write", "paint", "cook", "wash"].contains(&rig.tag.as_str()) {
            tgt.gaze_down = tgt.gaze_down.max(0.55);
        }
        if asleep {
            eyes_closed = 1.0;
            neutral_into(&mut tgt);
            assign(&mut tgt, &ASLEEP);
        }
        let dir = rig.dir.clone();
        let still = dir.as_ref().is_some_and(|d| d.still);
        if let Some(f) = dir.as_ref().and_then(|d| d.face.as_ref()) {
            assign(&mut tgt, f);
        }
        let dbg = self.face_debug.clone();
        if let Some(d) = &dbg {
            neutral_into(&mut tgt);
            for (k, v) in &d.face {
                tgt.set(k, *v);
            }
            if let Some(m) = &d.mood {
                set_mood(&mut tgt, m);
            }
            eyes_closed = d.closed.unwrap_or(0.0);
            talking = d.talk;
        }
        let f = if still { 1.0 } else { 1.0 - (-dt * 6.0).exp() };
        for k in FACE_KEYS {
            let v = rig.face.get(k);
            rig.face.set(k, v + (tgt.get(k) - v) * f);
        }

        // A voice line takes over from the conversation's turn-taking.
        let now = self.clock_ms / 1000.0;
        let voiced = rig.speech.as_ref().is_some_and(|s| {
            now - rig.speech_start < s.times.last().map_or(0.0, |&t| f64::from(t)) + 0.3
        });
        if voiced {
            talking = true;
        }

        // Blinks: every 1.5 - 6 s at rest, more often while talking (sometimes twice), ~0.17 s each.
        if time >= rig.next_blink {
            rig.blink_at = time;
            let r = hash_int((time * 10.0).floor() + i as f64 * 7919.0);
            let gap = if talking {
                1.0 + 2.6 * hash_int((time * 13.0).floor() + i as f64 * 31.0)
            } else {
                1.5 + 4.5 * hash_int((time * 13.0).floor() + i as f64 * 31.0)
            };
            rig.next_blink = time + if r < 0.15 { 0.32 } else { gap };
        }
        let bt = (time - rig.blink_at) / 0.17;
        let blink = if !still && (0.0..1.0).contains(&bt) {
            if bt < 0.4 {
                bt / 0.4
            } else {
                1.0 - (bt - 0.4) / 0.6
            }
        } else {
            0.0
        };
        let closed = eyes_closed.max(smooth(blink.min(1.0)));

        // Gaze: the partner's eyes; otherwise, now and then, the camera or a glance around.
        let mut gy = 0.0;
        let mut gp = 0.35 * rig.face.gaze_down;
        let hd = |k: usize| f64::from(self.heads[k]);
        let ex = hd(i * 3);
        let eye_y = hd(i * 3 + 1) - eyes_below_top(rig);
        let ez = hd(i * 3 + 2);
        if time >= rig.gaze_until {
            let r = hash_int((time * 7.0).floor() + i as f64 * 131.0);
            let mode = if social != 0 && partner_rig.is_some() {
                if r < 0.82 { 1 } else { 3 }
            } else if moving {
                0
            } else if r < 0.3 {
                2
            } else if r < 0.65 {
                3
            } else {
                0
            };
            // A big shift of gaze often comes with a blink.
            if mode != rig.gaze_mode
                && hash_int((time * 11.0).floor() + i as f64 * 3.0) < 0.4
                && time - rig.blink_at > 0.5
            {
                rig.next_blink = time;
            }
            rig.gaze_mode = mode;
            rig.gaze_until = time + 1.2 + 2.8 * hash_int((time * 5.0).floor() + i as f64 * 17.0);
            rig.glance_yaw = (hash_int((time * 3.0).floor() + i as f64) - 0.5) * 0.7;
            rig.glance_pitch = (hash_int((time * 3.0).floor() + i as f64 + 5.0) - 0.6) * 0.3;
        }
        if !asleep && closed < 0.99 {
            let audience = rig
                .audience
                .and_then(|a| self.sims.get(a as usize))
                .and_then(|r| r.as_deref())
                .filter(|a| a.visible);
            let look = audience.or(partner_rig);
            if rig.gaze_mode == 1
                && let Some(l) = look.filter(|l| l.visible)
            {
                let (lx, ly, lz) = (
                    hd(l.id as usize * 3),
                    hd(l.id as usize * 3 + 1) - eyes_below_top(l),
                    hd(l.id as usize * 3 + 2),
                );
                self.gaze_at(rig, ex, eye_y, ez, lx, ly, lz);
                gy = f64::from(self.gaze[0]);
                gp = f64::from(self.gaze[1]);
            } else if rig.gaze_mode == 2 {
                let c = self.cam.map(f64::from);
                if self.has_cam && self.gaze_at(rig, ex, eye_y, ez, c[0], c[1], c[2]) {
                    gy = f64::from(self.gaze[0]);
                    gp = f64::from(self.gaze[1]);
                } else {
                    gy = rig.glance_yaw;
                    gp = rig.glance_pitch;
                }
            } else if rig.gaze_mode == 3 {
                gy = rig.glance_yaw;
                gp = rig.glance_pitch + 0.3 * rig.face.gaze_down;
            }
        }
        if let Some(l) = dir.as_ref().and_then(|d| d.look_at)
            && !asleep
            && closed < 0.99
            && self.gaze_at(rig, ex, eye_y, ez, l.x, l.y, l.z)
        {
            gy = f64::from(self.gaze[0]);
            gp = f64::from(self.gaze[1]);
        } else if still {
            gy = 0.0;
            gp = 0.35 * rig.face.gaze_down;
        }
        gy = clamp(gy, -0.42, 0.42);
        gp = clamp(gp, -0.28, 0.32);
        // Saccades: quick, not smoothed over seconds.
        let fe = if still { 1.0 } else { 1.0 - (-dt * 22.0).exp() };
        rig.eye_yaw += (gy - rig.eye_yaw) * fe;
        rig.eye_pitch += (gp - rig.eye_pitch) * fe;

        // Eye bones (local axes = the head's: x right, y up, z forward).
        add_local(&mut self.add, eye_l, 0.0, 1.0, 0.0, rig.eye_yaw);
        add_local(&mut self.add, eye_l, 1.0, 0.0, 0.0, rig.eye_pitch);
        add_local(&mut self.add, eye_r, 0.0, 1.0, 0.0, rig.eye_yaw);
        add_local(&mut self.add, eye_r, 1.0, 0.0, 0.0, rig.eye_pitch);

        // Morphs: the expression (lids following the eyes), then speech. Faces too small on screen skip their morphs.
        let morph_row = self.row(i) + set.bones.len() * BONE_FLOATS + APPEARANCE_TEXELS * 4;
        if f64::from(self.face_px[i]) < crate::characters::parts::MORPH_PX
            && dir.is_none()
            && dbg.is_none()
        {
            FaceMixer::off(&mut self.data, morph_row);
        } else {
            mixer.begin();
            mixer.mood(tgt.mood.as_deref(), 1.0, rig.face_l, rig.face_r);
            mixer.expression(&tgt, rig.face_l, rig.face_r);
            if !talking && !asleep && !still && dbg.is_none() {
                mixer.micro(time, rig.seed, 1.0);
            }
            mixer.settle(&mut rig.face_state, f);
            mixer.eyes(closed, rig.eye_pitch);
            if voiced {
                mixer.speaking(1.0);
                let speech = rig.speech.take().unwrap();
                speak(&mut mixer, rig, &speech, now - rig.speech_start);
                rig.speech = Some(speech);
            } else if talking {
                mixer.speaking(1.0);
                babble(&mut mixer, rig, i, time);
            } else if let Some(v) = dbg.as_ref().and_then(|d| d.viseme).filter(|&v| v != 0) {
                mixer.viseme(v, 1.0, 1.0);
            }
            if let Some(d) = &dbg
                && !d.channels.is_empty()
            {
                let raw: Vec<(&str, f64)> =
                    d.channels.iter().map(|(k, v)| (k.as_str(), *v)).collect();
                mixer.raw(&raw);
            }
            mixer.write(&mut self.data, morph_row);
        }
        self.mixer = Some(mixer);
        self.face_tmp = tgt;
    }

    /// Head-relative eye yaw / pitch towards a point (into `gaze`, float32); false if it's behind the Sim.
    #[allow(clippy::too_many_arguments)]
    fn gaze_at(
        &mut self,
        rig: &SimRig,
        ex: f64,
        ey: f64,
        ez: f64,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> bool {
        let dx = tx - ex;
        let dz = tz - ez;
        self.gaze[0] = wrap_angle(dx.atan2(dz) - rig.yaw - rig.look_yaw) as f32;
        self.gaze[1] = (-(ty - ey).atan2(dx.hypot(dz)) - rig.look_pitch * 0.7) as f32;
        f64::from(self.gaze[0]).abs() < 1.4
    }

    /// Lip sync: `track` plays on Sim row `index` from `start_time` (s, the owner's clock); None stops it.
    pub fn set_speech(&mut self, index: usize, track: Option<VisemeTrack>, start_time: f64) {
        let Some(rig) = self.sims.get_mut(index).and_then(|r| r.as_deref_mut()) else {
            return;
        };
        rig.speech = track.filter(|t| !t.visemes.is_empty());
        rig.speech_start = start_time;
        rig.speech_seg = 0;
    }
}

/// Visemes of the voice line at `t` (s from its first sample): the mouth a little ahead of the sound, each shape
/// blending in from the last over ~70 ms; quiet stretches open less.
fn speak(mixer: &mut FaceMixer, rig: &mut SimRig, track: &VisemeTrack, t: f64) {
    let times = &track.times;
    let n = track.visemes.len();
    if n == 0 {
        return;
    }
    let tm = |k: usize| times.get(k).map_or(f64::NAN, |&v| f64::from(v));
    let tt = t + 0.04;
    let mut k = rig.speech_seg.max(0) as usize;
    if k >= n || tt < tm(k) {
        k = 0;
    }
    while k < n - 1 && tt >= tm(k + 1) {
        k += 1;
    }
    rig.speech_seg = k as i32;
    if tt < tm(0) - 0.08 || tt > tm(n) + 0.08 {
        return;
    }
    let e = &track.energy;
    let energy = if e.is_empty() {
        1.0
    } else {
        f64::from(e[((t * ENERGY_RATE).floor().max(0.0) as usize).min(e.len() - 1)])
    };
    // Fade in before the first segment and out after the last.
    let edge = 1f64
        .min((tt - tm(0) + 0.08) / 0.08)
        .min((tm(n) + 0.08 - tt) / 0.08);
    let a = smooth(clamp((tt - tm(k)) / 0.07, 0.0, 1.0));
    mixer.viseme(usize::from(track.visemes[k]), a * edge, energy);
    if k > 0 && a < 1.0 {
        mixer.viseme(usize::from(track.visemes[k - 1]), (1.0 - a) * edge, energy);
    }
}

/// Talking without a voice line: syllable-like mouth shapes, in phrases.
fn babble(mixer: &mut FaceMixer, rig: &SimRig, i: usize, time: f64) {
    let rate = 5.5;
    let s = time * rate + rig.seed * 40.0;
    let k = s.floor();
    let f = s - k;
    let phrase = (time * 1.9 + rig.seed * 9.0).sin();
    if phrase < -0.55 {
        return;
    }
    let env = (std::f64::consts::PI * f).sin() * (0.55 + 0.45 * 1f64.min(phrase + 0.55));
    let v = BABBLE[(hash_int(k * 7.0 + i as f64 * 131.0) * BABBLE.len() as f64).floor() as usize];
    mixer.viseme(v, env, 0.6);
}
