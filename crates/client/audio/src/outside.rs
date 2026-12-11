//! The street and the weather as the camera has them (the loops are made in
//! `crates/sound/src/outdoors.rs`):
//! - the cars driving near where the camera looks (the households' and the work taxi: the snapshot's car rows): each
//!   an engine and its tyres, higher and louder the faster it goes on screen, louder the nearer it passes the middle
//!   of the picture, left or right by where it is, the nearest few at once;
//! - a car's door shut and a parked car setting off, near the middle of the picture, a couple a look;
//! - the town from above: a bed that comes in as the camera zooms out into the town view;
//! - the wind in the leaves and the grass, by the gust rolling over the ground the camera looks at.
//!
//! The rules are in `client_media::outside_rules` (`car_sound`, `nearness`, `town_level`, `leaves_level`).

use crate::Rand;
use crate::commands::{Mixer, ONCE, OUTSIDE as POOL, Place, Port};
use crate::feed::{Frame, View};
use crate::made::{Maker, Want};
use crate::wire;
use crate::world::FADE;
use client_media::acoustics::Acoustics;
use client_media::audio_catalog::{EVENTS, OUTSIDE, once_level};
use client_media::audio_events::{CarLook, car_events};
use client_media::outside_rules::{car_sound, leaves_level, nearness, town_level};
use client_scene::object_motion::playback_rate;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The town's and the leaves' loops (`world::FIRST`, made while the game loads).
pub const TOWN: &str = "town";
pub const LEAVES: &str = "leaves";

/// A car as last looked at: where, when (the snapshot's tick) and how fast it went (m/s on screen, smoothed).
struct Seen {
    x: f64,
    z: f64,
    at: f64,
    speed: f64,
    look: u64,
}

/// A car being heard: its two loops at its place.
struct CarVoice {
    engine: u16,
    tyres: u16,
}

/// What was heard on the last look (`Outside.heard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// The cars sounding: row, speed (m/s on screen) and how near.
    pub cars: Vec<(i32, f64, f64)>,
    pub driving: i32,
    pub town: f64,
    pub leaves: f64,
    pub gust: f64,
    pub events: u32,
}

impl Said {
    pub fn json(&self) -> Value {
        json!({
            "cars": self.cars.iter().map(|(row, speed, near)| json!({"row": row, "speed": speed, "near": near})).collect::<Vec<_>>(),
            "driving": self.driving,
            "town": self.town,
            "leaves": self.leaves,
            "gust": self.gust,
            "events": self.events,
        })
    }
}

/// What the look is told besides the frame: `still` (the game is paused, or the town's map is up: no cars), `fast`
/// (it runs too fast for car doors and starts), `day` (0 at night .. 1 by day).
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub still: bool,
    pub fast: bool,
    pub day: f64,
    /// The share the town and the leaves keep (`AMBIENCE.under_music`, or 1).
    pub under: f64,
}

#[derive(Default)]
pub struct Outside {
    town: Option<u16>,
    leaves: Option<u16>,
    voices: BTreeMap<i32, CarVoice>,
    cars: BTreeMap<i32, Seen>,
    /// Every car row as last looked at, by row: in sight or not (`shown`) and its open doors.
    rows: BTreeMap<i32, CarLook>,
    /// Fading out, to be stopped at audio time.
    retiring: Vec<(u16, f64)>,
    events: u32,
    look: u64,
    said: Said,
}

impl Outside {
    pub fn heard(&self) -> &Said {
        &self.said
    }

    /// A car's place at town point (`x`, `z`): left or right by where it is on screen, behind a wall from a room in
    /// view; dry.
    fn place(view: &dyn View, acoustics: &Acoustics, x: f64, z: f64) -> Place {
        let (w, _) = view.screen();
        let pan = view.project(x, 0.7, z).map_or(0.0, |s| {
            ((s[0] / w.max(1.0)) * 2.0 - 1.0).clamp(-1.0, 1.0) * 0.8
        });
        Place {
            pan: if pan.is_finite() { pan } else { 0.0 },
            muffle: acoustics.muffle_at(x, z),
            rooms: [0.0; 3],
        }
    }

    /// A loop all round, silent until faded in; None while it is still being made.
    fn bed<P: Port, M: Maker>(mixer: &mut Mixer<P, M>, rand: &mut Rand, kind: &str) -> Option<u16> {
        let s = mixer.sound(&Want::sound(kind))?;
        let v = mixer.play(
            &POOL,
            s,
            wire::WORLD,
            wire::PANNED,
            true,
            0.0,
            rand.float() * s.secs,
            1.0,
        )?;
        mixer.set(v, wire::LEVEL, 0.0, 0.0);
        Some(v)
    }

    /// A look at audio time `t`: the car doors and starts heard on it.
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        rand: &mut Rand,
        acoustics: &Acoustics,
        view: &dyn View,
        frame: Frame,
        o: Look,
    ) -> Vec<&'static str> {
        let t = mixer.now();
        self.retiring.retain(|&(v, at)| {
            if t >= at {
                mixer.stop(v);
                false
            } else {
                true
            }
        });
        let radius = acoustics.radius;
        let (target, _) = view.camera();

        // The town, from above.
        let town = town_level(radius, o.day) * o.under;
        if (town > 0.0 || self.town.is_some()) && self.town.is_none() {
            self.town = Self::bed(mixer, rand, TOWN);
        }
        if let Some(v) = self.town {
            mixer.level(v, town, FADE);
        }

        // The wind, by the gust over what the camera looks at.
        let gust = view.gust(target[0], target[2]);
        let leaves = leaves_level(gust, radius, acoustics.inside()) * o.under;
        if self.leaves.is_none() {
            self.leaves = Self::bed(mixer, rand, LEAVES);
        }
        if let Some(v) = self.leaves {
            mixer.level(v, leaves, FADE);
        }

        // The cars driving, nearest first.
        self.look += 1;
        let look = self.look;
        let (curr, layout) = (frame.curr, frame.layout);
        let at = |i: f64| -> usize { i as usize };
        let car = layout.car.as_ref();
        let count = match (car, layout.header.car_count) {
            (Some(_), Some(h)) => curr.get(at(h)).map_or(0, |v| *v as i32),
            _ => 0,
        };
        // (Timed by the snapshot's tick, not the frames' clock: a look sees whole steps, 50 ms apart, so the frames'
        // time between two looks can be a step off the time the cars drove in, and the engines' pitch wobbled.)
        let tick = curr
            .get(layout.header.tick as usize)
            .map_or(0.0, |&t| f64::from(t));
        let tick_secs = 1.0 / (layout.ticks_per_second * playback_rate(curr, &layout.header));
        let mut near: Vec<(i32, f64, f64, f64, f64)> = Vec::new();
        let mut played: Vec<&'static str> = Vec::new();
        let hears = !o.still && !o.fast;
        let mut driving = 0;
        // (Every row each look, heard or not, so what changed is always since the look before.)
        for i in 0..count {
            let Some(c) = car else { break };
            let base =
                layout.car_base.unwrap_or(0.0) + f64::from(i) * layout.car_stride.unwrap_or(0.0);
            let get = |f: f64| curr.get(at(base + f)).copied().map(f64::from);
            let shown = get(c.shown).unwrap_or(0.0) as i32;
            let doors = c.doors.and_then(get).unwrap_or(0.0) as i32;
            let last = self.rows.get(&i).copied();
            // (A work taxi stands at each stop with its engine running: it never starts.)
            let taxi = match (c.kind, c.kinds.as_ref()) {
                (Some(k), Some(kinds)) => get(k) == Some(kinds.taxi),
                _ => false,
            };
            let happened = car_events(last, shown, doors, taxi);
            self.rows.insert(i, CarLook { shown, doors });
            let (x, z) = (get(c.x).unwrap_or(0.0), get(c.z).unwrap_or(0.0));
            let n = if shown == 0 {
                0.0
            } else {
                nearness((x - target[0]).hypot(z - target[2]), radius)
            };
            if n >= EVENTS.car.near {
                // A car that near may shut a door or set off any moment: its sounds made before they're wanted.
                for (kind, did) in [("carDoor", happened.door), ("carStart", happened.start)] {
                    let sound = mixer.sound(&Want::sound(kind));
                    if let Some(s) = sound
                        && hears
                        && (played.len() as f64) < EVENTS.car.per_look
                        && did
                    {
                        let place = Self::place(view, acoustics, x, z);
                        let level =
                            once_level(kind).unwrap_or(0.0) * n * (0.92 + 0.12 * rand.float());
                        let rate = 0.95 + 0.10 * rand.float();
                        if let Some(v) =
                            mixer.play(&ONCE, s, wire::WORLD, wire::PLACED, false, 0.0, 0.0, rate)
                        {
                            mixer.set(v, wire::LEVEL, level, 0.0);
                            mixer.place(v, &place, true);
                            played.push(kind);
                        }
                    }
                }
            }
            if shown != 2 || o.still {
                continue;
            }
            driving += 1;
            let seen = self.cars.entry(i).or_insert(Seen {
                x,
                z,
                at: tick,
                speed: 0.0,
                look,
            });
            let dt = (tick - seen.at) * tick_secs;
            // (A look long ago, or a car put somewhere else: no speed to read from it.)
            let moved = (x - seen.x).hypot(z - seen.z);
            if dt > 0.02 && dt < 0.5 && moved < 40.0 {
                seen.speed += (moved / dt - seen.speed) * 0.5;
            } else if dt >= 0.5 {
                seen.speed = 0.0;
            }
            (seen.x, seen.z, seen.at, seen.look) = (x, z, tick, look);
            if n >= OUTSIDE.car.drop {
                near.push((i, x, z, seen.speed, n));
            }
        }
        self.rows.retain(|row, _| *row < count);
        self.events += played.len() as u32;
        self.cars.retain(|_, s| s.look == look);
        near.sort_by(|a, b| b.4.total_cmp(&a.4));
        near.truncate(OUTSIDE.car.voices as usize);
        let engine = if near.is_empty() {
            None
        } else {
            mixer.sound(&Want::sound("carEngine"))
        };
        let tyres = if near.is_empty() {
            None
        } else {
            mixer.sound(&Want::sound("carTyres"))
        };
        let gone: Vec<i32> = self
            .voices
            .keys()
            .copied()
            .filter(|row| !near.iter().any(|n| n.0 == *row))
            .collect();
        for row in gone {
            // Gone by (or parked): it fades out and leaves the mix.
            if let Some(v) = self.voices.remove(&row) {
                for id in [v.engine, v.tyres] {
                    mixer.level(id, 0.0, FADE);
                    self.retiring.push((id, t + FADE * 3.0));
                }
            }
        }
        for n in &near {
            let (Some(engine), Some(tyres)) = (engine, tyres) else {
                break;
            };
            let place = Self::place(view, acoustics, n.1, n.2);
            if let std::collections::btree_map::Entry::Vacant(slot) = self.voices.entry(n.0) {
                let mut start = |s: crate::commands::Sound| -> Option<u16> {
                    let at = rand.float() * s.secs;
                    let v = mixer.play(&POOL, s, wire::WORLD, wire::PLACED, true, 0.0, at, 1.0)?;
                    mixer.set(v, wire::LEVEL, 0.0, 0.0);
                    mixer.place(v, &place, true);
                    Some(v)
                };
                let (Some(e), Some(ty)) = (start(engine), start(tyres)) else {
                    continue;
                };
                slot.insert(CarVoice {
                    engine: e,
                    tyres: ty,
                });
            }
            let v = &self.voices[&n.0];
            let s = car_sound(n.3, n.4);
            for id in [v.engine, v.tyres] {
                mixer.place(id, &place, false);
            }
            mixer.level(v.engine, s.engine, FADE);
            mixer.level(v.tyres, s.tyres, FADE);
            mixer.set(v.engine, wire::RATE, s.engine_rate, 0.25 / 3.0);
            mixer.set(v.tyres, wire::RATE, s.tyres_rate, 0.25 / 3.0);
        }
        self.said = Said {
            cars: near.iter().map(|n| (n.0, n.3, n.4)).collect(),
            driving,
            town,
            leaves,
            gust,
            events: self.events,
        };
        played
    }

    /// Forgets the cars' rows as last looked at (nothing is heard for a while): the next look starts afresh, so
    /// nothing that happened meanwhile sounds late.
    pub fn forget(&mut self) {
        self.rows.clear();
    }

    /// Fades everything out (no looks for a while: the picture stopped).
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        self.forget();
        for v in [self.town, self.leaves].into_iter().flatten() {
            mixer.level(v, 0.0, FADE);
        }
        for v in self.voices.values() {
            mixer.level(v.engine, 0.0, FADE);
            mixer.level(v.tyres, 0.0, FADE);
        }
    }
}
