//! The birds heard: those the renderer draws near the camera (each sings from where it
//! sits, louder nearer, and lifts its head as it does) and a few unseen ones further off, the same every time. Each
//! sings its song a few times with pauses, then rests; when one sings, another sometimes answers. Busiest in the
//! dawn chorus, quieter around midday, some evening song, none at night (the drawn birds roost then).

use crate::Rand;
use crate::commands::{BIRDS, Mixer, Port};
use crate::feed::View;
use crate::made::{Maker, Want};
use crate::wire;
use crate::world::{FADE, daylight, screen_pan, smooth};
use client_base::render_types::bird_activity;
use client_media::audio_catalog::AMBIENCE;
use client_media::audio_events::random;
use client_media::audio_kinds::{SPECIES, Species, VERSIONS, Voice};

/// The unseen birds further off: their species, where they are left to right, and the three that only join the dawn chorus.
const FLOCK: [(&str, f64, bool); 7] = [
    ("tit", -0.55, false),
    ("finch", 0.5, false),
    ("warbler", -0.15, false),
    ("dove", 0.3, false),
    ("blackbird", -0.7, true),
    ("tit", 0.8, true),
    ("warbler", -0.8, true),
];
/// A bird in view sings only this near the camera (m); its level falls off with distance.
const HEARD_RANGE: f64 = 45.0;
/// A bird whose song is still being made tries again after this long (ms).
const SONG_WAIT_MS: f64 = 250.0;

/// One of the birds heard.
struct Bird {
    species: &'static Species,
    voice: Voice,
    dawn: bool,
    pan: f64,
    /// Songs left in its bout, when it sings next and when its song ends (ms, 0 = not yet set).
    left: f64,
    next: f64,
    until: f64,
    /// The voice its song plays on, and its un-ducked level while singing.
    on: Option<u16>,
    base_level: f64,
    /// A bird in view (the renderer's `SeenBird.id`): its level by distance, whether it may sing now, and the tick it was last in view.
    id: Option<u32>,
    near: f64,
    free: bool,
    seen_at: u64,
}

fn between(r: &mut impl FnMut() -> f64, [a, b]: [f64; 2]) -> f64 {
    a + r() * (b - a)
}

fn species(name: &str) -> Option<&'static Species> {
    SPECIES.iter().find(|s| s.name == name)
}

/// A bird of `species` heard, its songs its own (pitch and pace from `r`, made from `seed`); not yet placed.
fn hear(species: &'static Species, seed: f64, r: &mut impl FnMut() -> f64) -> Bird {
    let voice = Voice {
        species: species.name.to_string(),
        seed,
        pitch: between(r, species.pitch),
        pace: 0.92 + r() * 0.16,
        near: 1.0,
    };
    Bird {
        species,
        voice,
        dawn: false,
        pan: 0.0,
        left: 0.0,
        next: 0.0,
        until: 0.0,
        on: None,
        base_level: 0.0,
        id: None,
        near: 1.0,
        free: false,
        seen_at: 0,
    }
}

pub struct Birds {
    /// The unseen birds first, then those in view in the order they came.
    all: Vec<Bird>,
    flock: usize,
    tick: u64,
}

impl Default for Birds {
    fn default() -> Self {
        Self::new()
    }
}

impl Birds {
    pub fn new() -> Birds {
        let mut r = random(f64::from(0x5eed1e55_u32));
        let all: Vec<Bird> = FLOCK
            .iter()
            .enumerate()
            .map(|(i, &(name, pan, dawn))| {
                let mut b = hear(species(name).unwrap_or(&SPECIES[0]), i as f64, &mut r);
                b.pan = pan + (r() - 0.5) * 0.15;
                b.voice.near = if dawn {
                    0.3 + r() * 0.15
                } else {
                    0.45 + r() * 0.25
                };
                b.dawn = dawn;
                b
            })
            .collect();
        Birds {
            flock: all.len(),
            all,
            tick: 0,
        }
    }

    /// How many birds in view are heard.
    pub fn in_view(&self) -> usize {
        self.all.len() - self.flock
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        rand: &mut Rand,
        now: f64,
        hour: f64,
        outdoors: f64,
        under: f64,
        view: &mut dyn View,
    ) {
        let day = daylight(hour);
        let chorus = smooth(4.5, 5.5, hour) * (1.0 - smooth(7.0, 8.5, hour));
        // How busy the birds are (as the birds drawn): most at dawn and in the early evening, least around midday.
        let busy = day * bird_activity(hour);
        let heard = self.look(mixer, view, now);
        // Birds mostly take turns; in the dawn chorus up to three sing at once.
        let crowd = 1 + (2.0 * chorus).round() as usize;
        let mut singing = self
            .all
            .iter()
            .filter(|b| b.species.turns && b.until > now)
            .count();
        let far = if heard { AMBIENCE.far } else { 1.0 };
        for i in 0..self.all.len() {
            let sp = self.all[i].species;
            let in_view = self.all[i].id.is_some();
            let active = if in_view {
                if self.all[i].free { busy } else { 0.0 }
            } else if self.all[i].dawn {
                day * chorus
            } else {
                busy
            };
            // One that flies off (or out of view) stops singing.
            if in_view && !self.all[i].free && self.all[i].until > now {
                self.fade(mixer, i);
                self.all[i].until = now;
            } else if self.all[i].until > now
                && let Some(v) = self.all[i].on.filter(|v| mixer.on(*v))
            {
                // Keep any bird already mid-song ducked under the soundtrack (or back up after).
                mixer.level(v, self.all[i].base_level * under, FADE);
            }
            if now < self.all[i].next {
                continue;
            }
            if active < 0.05 || outdoors < 0.05 || self.all[i].next == 0.0 {
                // Silent for now; when it may sing again, it starts after a while.
                self.all[i].left = 0.0;
                self.all[i].next =
                    now + rand.float() * sp.rest[0] * if in_view { 100.0 } else { 300.0 };
                continue;
            }
            if sp.turns && singing >= crowd {
                self.all[i].next = now + 300.0 + rand.float() * 1200.0;
                continue;
            }
            // A version of its song (made off the main thread the first time: it sings once that's done).
            let version = (rand.float() * f64::from(VERSIONS)).floor() as u32;
            let Some(song) = mixer.sound(&Want::song(&self.all[i].voice, version)) else {
                self.all[i].next = now + SONG_WAIT_MS;
                continue;
            };
            if self.all[i].left <= 0.0 {
                let mut r = || rand.float();
                self.all[i].left = (between(&mut r, sp.bout) * (1.0 + 0.5 * chorus)).round();
            }
            let b = &self.all[i];
            let base_level = AMBIENCE.birds
                * sp.level
                * b.voice.near
                * (0.5 + 0.5 * day)
                * outdoors
                * if in_view { b.near } else { far };
            let level = base_level * under;
            let ahead = 0.03 + rand.float() * 0.05;
            let Some(v) = mixer.play(
                &BIRDS,
                song,
                wire::WORLD,
                wire::PANNED,
                false,
                ahead,
                0.0,
                1.0,
            ) else {
                self.all[i].next = now + SONG_WAIT_MS;
                continue;
            };
            mixer.set(v, wire::LEVEL, level, 0.0);
            mixer.set(v, wire::PAN, self.all[i].pan, 0.0);
            let b = &mut self.all[i];
            b.on = Some(v);
            b.base_level = base_level;
            b.until = now + song.secs * 1000.0;
            if let Some(id) = b.id {
                view.bird_sings(id, song.secs + 0.08);
            }
            if sp.turns {
                singing += 1;
            }
            b.left -= 1.0;
            if b.left > 0.0 {
                let mut r = || rand.float();
                let pause = between(&mut r, sp.pause);
                b.next = b.until + pause * b.voice.pace * (1.4 - 0.4 * active) * 1000.0;
            } else {
                let mut r = || rand.float();
                b.next = b.until + between(&mut r, sp.rest) * 1000.0 / active;
            }
            let until = b.until;
            // Sometimes another bird answers.
            let oi = (rand.float() * self.all.len() as f64).floor() as usize;
            let last = self.all.len() - 1;
            let other = &mut self.all[oi.min(last)];
            if sp.turns
                && oi != i
                && other.species.turns
                && other.left <= 0.0
                && rand.float() < 0.15 + 0.25 * active
            {
                other.next = other.next.min(until + 500.0 + rand.float() * 1500.0);
            }
        }
    }

    fn fade<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, i: usize) {
        if let Some(v) = self.all[i].on.filter(|v| mixer.on(*v)) {
            mixer.level(v, 0.0, FADE);
        }
    }

    /// Fades out whoever is singing.
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        for i in 0..self.all.len() {
            self.fade(mixer, i);
        }
    }

    /// The birds in view near the camera, as the renderer draws them now: a new one gets a voice of its own (from its
    /// id), one gone is forgotten once its song has faded; each one's place left to right and its level by distance.
    /// Whether any is in view.
    fn look<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        view: &mut dyn View,
        now: f64,
    ) -> bool {
        let (width, height) = view.screen();
        let (width, height) = (width.max(1.0), height.max(1.0));
        self.tick += 1;
        let tick = self.tick;
        let mut here = 0;
        for s in view.birds() {
            let spot = if s.distance < HEARD_RANGE {
                view.project(s.x, s.y, s.z)
            } else {
                None
            };
            let Some([px, py]) =
                spot.filter(|p| p[0] >= 0.0 && p[0] <= width && p[1] >= 0.0 && p[1] <= height)
            else {
                continue;
            };
            let id = s.id as u32;
            let at = match self.all[self.flock..].iter().position(|b| b.id == Some(id)) {
                Some(k) => self.flock + k,
                None => {
                    let Some(species) = species(&s.song) else {
                        continue;
                    };
                    // (Seeds past the unseen birds': songs of its own.)
                    let mut r = random(s.id);
                    let mut b = hear(species, 1000.0 + (s.id % 1_000_000.0), &mut r);
                    b.voice.near = 0.9;
                    b.id = Some(id);
                    self.all.push(b);
                    self.all.len() - 1
                }
            };
            let b = &mut self.all[at];
            b.seen_at = tick;
            here += 1;
            b.free = s.perched;
            b.pan = screen_pan(px, width, 0.8);
            b.near = (8.0 / (s.distance + 4.0)).min(1.3);
            let _ = py;
        }
        let mut i = self.flock;
        while i < self.all.len() {
            let b = &mut self.all[i];
            if b.seen_at == tick {
                i += 1;
                continue;
            }
            b.free = false;
            if b.until > now - 2000.0 {
                i += 1;
                continue;
            }
            self.fade(mixer, i);
            self.all.remove(i);
        }
        here > 0
    }
}
