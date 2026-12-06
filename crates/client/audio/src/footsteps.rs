//! The residents' footsteps (`audio/footsteps.ts`): each one in view walking, jogging or running is heard putting
//! its feet down, on what it walks on (`ground.rs`: a wooden floor, tiles, carpet, grass, paving) and in what it
//! wears (shoes, or barefoot when the renderer draws it without: asleep, off to the bath).
//!
//! The renderer says how far through its stride a resident is and how fast it goes (`View::sim_stride`: the left
//! heel strikes at 0, the right at 0.5). The world's sound looks ten times a second and starts the heel strikes due
//! before the next look at the time on the audio clock at which they will be heard as the foot lands (by the
//! frames' own clock, the one the stride is drawn by, with the sound card's delay taken off), however the looks fall.
//!
//! Quiet, since they are many: each step is placed like any of the world's sounds (left to right, its room, a wall,
//! the camera's distance), the more walkers the lower each, a few voices at once at most, and none from so far out
//! that they could not be heard anyway.

use crate::Rand;
use crate::commands::{Mixer, Place, Port, STEPS as POOL};
use crate::feed::{Frame, View};
use crate::ground::Ground;
use crate::made::{Maker, Want};
use crate::wire;
use client_media::acoustics::{Acoustics, distance_gain};
use client_media::audio_catalog::STEPS;
use client_media::audio_kinds::{ROOM_SIZES, STEP_VERSIONS};
use client_media::footstep_rules::{Walker, step_due};
use serde_json::{Value, json};
use std::collections::HashMap;

/// A step started: what, on what, when (audio time).
#[derive(Clone, Debug, PartialEq)]
pub struct Stepped {
    pub surface: &'static str,
    pub wear: &'static str,
    pub gear: f64,
    pub at: f64,
}

pub struct Footsteps {
    ground: Ground,
    walkers: HashMap<i32, Walker>,
    look: f64,
    /// Steps started so far, and the last few (what, on what, when: tests and checks).
    count: u32,
    recent: Vec<Stepped>,
    in_view: u32,
}

impl Footsteps {
    pub fn new(finishes: Vec<String>) -> Footsteps {
        Footsteps {
            ground: Ground::new(finishes),
            walkers: HashMap::new(),
            look: 0.0,
            count: 0,
            recent: Vec::new(),
            in_view: 0,
        }
    }

    pub fn ground(&mut self) -> &mut Ground {
        &mut self.ground
    }

    /// What was heard: steps started so far, the walkers in view on the last look, and the last few steps.
    pub fn heard(&self) -> Value {
        json!({
            "steps": self.count,
            "walkers": self.in_view,
            "recent": self.recent.iter().map(|s| json!({"surface": s.surface, "wear": s.wear, "gear": s.gear, "at": s.at})).collect::<Vec<_>>(),
        })
    }

    pub fn steps(&self) -> u32 {
        self.count
    }

    pub fn walkers(&self) -> u32 {
        self.in_view
    }

    pub fn recent(&self) -> &[Stepped] {
        &self.recent
    }

    /// A look at the residents (`frame`): starts the steps due before the next look. `still`: nothing steps (the game
    /// is paused, the town's map is up).
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        rand: &mut Rand,
        acoustics: &Acoustics,
        view: &dyn View,
        frame: Frame,
        still: bool,
    ) {
        self.look += 1.0;
        let look = self.look;
        // From far out no step would be heard: none is made.
        let near = !still && distance_gain(acoustics.radius) >= STEPS.farthest;
        let (curr, layout) = (frame.curr, frame.layout);
        let k = &layout.sim;
        let count = curr
            .get(layout.header.sim_count as usize)
            .map_or(0, |v| *v as usize);
        let (width, height) = view.screen();
        let (width, height) = (width.max(1.0), height.max(1.0));
        let mut walking = 0;
        let mut started = 0.0;
        // The frame's time (the stride is drawn by it), and the audio clock's time at which a sound is heard at one
        // of the frames' times: a step is started further ahead by what the sound card delays it.
        let now = frame.now / 1000.0;
        let t = mixer.now();
        let latency = mixer.latency();
        let heard_at = |at: f64| (t + (at - now) - latency).max(t);
        let horizon = STEPS.ahead + STEPS.ahead.min(latency);
        for i in 0..if near { count } else { 0 } {
            let Some(stride) = view.sim_stride(i) else {
                continue;
            };
            let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
            let field = |f: f64| {
                curr.get(o + f as usize)
                    .copied()
                    .map_or(f64::NAN, f64::from)
            };
            let id = field(k.id) as i32;
            let w = self.walkers.entry(id).or_insert(Walker {
                stepped: -1.0,
                seen: look,
            });
            w.seen = look;
            let due = step_due(w, stride.phase, stride.rate, now, Some(horizon));
            // Only those in the picture are heard.
            let Some([px, py]) = view
                .sim_head(i)
                .and_then(|h| view.project(h[0], h[1], h[2]))
            else {
                continue;
            };
            if px < -0.05 * width || px > 1.05 * width || py < -0.05 * height || py > 1.05 * height
            {
                continue;
            }
            walking += 1;
            let Some(due) = due.filter(|_| started < STEPS.per_look) else {
                continue;
            };
            let (sx, sz) = (field(k.x), field(k.z));
            let pan = ((px / width) * 2.0 - 1.0).clamp(-1.0, 1.0) * 0.7;
            let surface = self.ground.at(sx, sz);
            let wear = if stride.bare { "bare" } else { "shoe" };
            let pan = if pan.is_finite() { pan } else { 0.0 };
            if self.step(
                mixer,
                rand,
                acoustics,
                t,
                heard_at(due.when),
                (surface, wear),
                stride.gear,
                due.foot,
                pan,
                (sx, sz),
                self.in_view,
            ) {
                started += 1.0;
            }
        }
        self.in_view = walking;
        self.walkers.retain(|_, w| w.seen == look);
    }

    /// Starts one step at audio time `when` (it is `t` now); false if every voice is busy.
    #[allow(clippy::too_many_arguments)]
    fn step<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        rand: &mut Rand,
        acoustics: &Acoustics,
        t: f64,
        when: f64,
        (surface, wear): (&'static str, &'static str),
        gear: f64,
        foot: u8,
        pan: f64,
        (x, z): (f64, f64),
        in_view: u32,
    ) -> bool {
        let version = (rand.float() * f64::from(STEP_VERSIONS)).floor() as u32;
        // (A step not made yet goes by unheard, as one too far off does.)
        let Some(sound) = mixer.sound(&Want::step(surface, wear, version)) else {
            return true;
        };
        let rate = (if foot == 1 { 1.02 } else { 0.98 }) * (0.95 + 0.1 * rand.float());
        if mixer.voice(&POOL).is_none() {
            return false;
        }
        let Some(v) = mixer.play(
            &POOL,
            sound,
            wire::WORLD,
            wire::PLACED,
            false,
            (when - t).max(0.0),
            0.0,
            rate,
        ) else {
            return false;
        };
        let mut rooms = [0.0; 3];
        if let Some(size) = acoustics
            .size_at(x, z)
            .and_then(|s| ROOM_SIZES.iter().position(|r| *r == s))
        {
            rooms[size] = 1.0;
        }
        mixer.place(
            v,
            &Place {
                pan,
                muffle: acoustics.muffle_at(x, z),
                rooms,
            },
            true,
        );
        // The more walk, the lower each; a jog and a run land harder; no two steps quite alike.
        let crowd = (STEPS.crowd / f64::from(in_view.max(1)).sqrt()).min(1.0);
        let gear_gain = STEPS.gear.get(gear as usize).copied().unwrap_or(1.0);
        let level = STEPS.level_of(surface, wear) * gear_gain * crowd * (0.8 + 0.2 * rand.float());
        mixer.set(v, wire::LEVEL, level, 0.0);
        self.count += 1;
        let at = when;
        if self.recent.len() >= 8 {
            self.recent.remove(0);
        }
        self.recent.push(Stepped {
            surface,
            wear,
            gear,
            at,
        });
        true
    }

    pub fn forget(&mut self) {
        self.walkers.clear();
    }
}
