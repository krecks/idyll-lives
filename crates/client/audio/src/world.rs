//! Sounds of the world, synthesised like the interface sounds (no sound files):
//! - ambience by the game clock: a soft outdoor bed, crickets at night, and by day a few neighbourhood birds of
//!   different species, each with its own song, singing in bouts (most in the dawn chorus: `birds.rs`);
//! - the street and the weather (`outside.rs`): the cars driving past, the town from above as the camera zooms out,
//!   the wind in the leaves by the gusts the grass shows;
//! - things in use on the lot being looked at: one loop per kind of sound, louder the more residents make it, placed
//!   left or right like voices. What a use sounds like comes from the thing (content `sound` and `sounds`), else
//!   from its animation (`ACTION_SOUNDS`; eating, by what's on the plate): `client_media::world_sound_of`;
//! - things that sound by themselves (content `ambient`: a fountain; a machine running on its own, its
//!   `runs.sound`), while their lot is looked at, some only while a use under them sounds (`ambientWhile`);
//! - sounds as something happens: a fridge door as its use starts, a toilet's flush as its use ends, a visitor's
//!   knock, a door or a gate opening and falling shut, curtains drawn, the post in a letterbox, a car's door;
//! - the footsteps of the residents in view (`footsteps.rs`).
//!
//! A thing's sound is placed: left or right by where it is on screen, in the reverb of the room it is made in (dry
//! outdoors), behind a wall when the camera is in on another room, and further off as the camera zooms out. The
//! outdoors (the bed, crickets, birds) is all round. Presentation only: reads the snapshot about ten times a
//! second; residents the renderer doesn't draw (other lots, at work) make no sound.

use crate::Rand;
use crate::birds::Birds;
use crate::commands::{EASE, Mixer, ONCE, Place, Port, Sound, WORLD as POOL};
use crate::feed::{Frame, Game, View, WorldView};
use crate::footsteps::Footsteps;
use crate::lifecycle::Lifecycle;
use crate::made::{Maker, Want};
use crate::outside::{LEAVES, Look, Outside, TOWN};
use crate::wire;
use client_base::content_index::Content;
use client_base::protocol_build::ObjectPlacement;
use client_base::render_types::{DoorSound, STOREY_HEIGHT, ViewRect};
use client_base::settings::Settings;
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row, storey_shown};
use client_media::acoustics::{Acoustics, RoomMap, distance_cutoff, distance_gain};
use client_media::audio_catalog::{
    AMBIENCE, EVENTS, LOOPS, LoopDef, once_kinds, once_level, piece_at,
};
use client_media::audio_events::{changed, door_may};
use client_media::audio_kinds::{MUSIC, ROOM_SIZES, WATER};
use client_media::world_sound_of::{
    BATH_FILL, end_sound_of, knocks, once_kind, shut_sound_of, sound_kind, sound_of,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

const TICK_MS: f64 = 100.0;
/// Updates come with drawn frames: this long without one (the picture stopped), everything fades out.
pub const STALE_MS: f64 = 2000.0;
/// Seconds for a loop to fade in or out.
pub const FADE: f64 = 0.4;
/// The sounds of things happening made before they're wanted (doors and curtains: any moment); made while the game
/// loads too (`Hub::warm`).
pub const AHEAD: [&str; 3] = ["doorOpen", "doorClose", "curtain"];
const BED: &str = "bed";
const CRICKETS: &str = "crickets";
const RAIN: &str = "rain";
const ROOM_TONE: &str = "roomTone";
/// The loops a lot is heard with from its first frame (the outdoors' bed and crickets, the rain, the room tone, the
/// town, the leaves): made while the game loads (`Hub::warm`).
pub const FIRST: [&str; 6] = [BED, CRICKETS, RAIN, ROOM_TONE, TOWN, LEAVES];
/// Seconds into `doorClose` it is started: its leaf meets the frame 0.2 s in (after the swing's air), as the drawn leaf comes shut.
const DOOR_SHUT_AT: f64 = 0.18;

/// 0 before `a`, 1 after `b`, a smooth step between.
pub fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let u = ((x - a) / (b - a)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// How much of a bird day it is: up at dawn, gone after dusk.
pub fn daylight(hour: f64) -> f64 {
    smooth(4.5, 6.0, hour) * (1.0 - smooth(19.0, 20.5, hour))
}

/// Stereo position from where something is on screen (`x`, px), `scale` of the way to the sides.
pub fn screen_pan(x: f64, width: f64, scale: f64) -> f64 {
    let pan = ((x / width.max(1.0)) * 2.0 - 1.0).clamp(-1.0, 1.0) * scale;
    if pan.is_finite() { pan } else { 0.0 }
}

/// Something that happened, to be heard on the next update: curtains drawn or opened, the post in a letterbox.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Curtain,
    Letterbox,
}

struct Happened {
    kind: Kind,
    id: i64,
}

/// An object's tiles (rows as the world's, so storeys apart don't overlap).
#[derive(Clone, Copy)]
struct Tiles {
    x: f64,
    z: f64,
    w: f64,
    d: f64,
}

fn overlaps(a: &Tiles, b: &Tiles) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.z < b.z + b.d && b.z < a.z + a.d
}

/// Something that sounds by itself (content `ambient`), where it stands (`row`: its z in the world's rows, its storey's).
struct Ambient {
    kind: &'static str,
    x: f64,
    y: f64,
    z: f64,
    row: f64,
    /// Only while a use under it (on these tiles) sounds like this (content `ambientWhile`); and whether one does now.
    when: Option<(&'static str, Tiles, bool)>,
}

/// Who makes a loop in one room this tick: how many, and where they are on average.
#[derive(Default, Clone, Copy)]
struct Users {
    n: f64,
    pan: f64,
    muffle: f64,
    rooms: [f64; 3],
}

impl Users {
    fn add(&mut self, pan: f64, muffle: f64, room_size_idx: Option<usize>) {
        self.pan = (self.pan * self.n + pan) / (self.n + 1.0);
        self.muffle = (self.muffle * self.n + muffle) / (self.n + 1.0);
        self.n += 1.0;
        if let Some(i) = room_size_idx {
            self.rooms[i] += 1.0;
        }
    }

    fn merge(&mut self, other: &Users) {
        let total = self.n + other.n;
        if total <= 0.0 {
            return;
        }
        self.pan = (self.pan * self.n + other.pan * other.n) / total;
        self.muffle = (self.muffle * self.n + other.muffle * other.n) / total;
        self.n = total;
        for i in 0..3 {
            self.rooms[i] += other.rooms[i];
        }
    }

    /// Where a loop's users are on average, as its place: the share of them in rooms of each size (the rest outdoors).
    fn place(&self) -> Place {
        Place {
            pan: self.pan,
            muffle: self.muffle,
            rooms: if self.n > 0.0 {
                self.rooms.map(|r| r / self.n)
            } else {
                [0.0; 3]
            },
        }
    }
}

/// At most this many distinct spatial voices per loop kind (e.g. showers in separate rooms).
const MAX_LOOP_ROOMS: usize = 3;

/// What sounded on an update (`WorldSound.playing`).
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// Residents and things per loop, and where each loop is heard from.
    pub loops: BTreeMap<&'static str, f64>,
    pub places: BTreeMap<&'static str, Place>,
    /// The piece of music playing or last played.
    pub piece: Option<&'static str>,
    pub once: Vec<(&'static str, f64)>,
    pub radius: f64,
    pub steps: Value,
    pub outside: Value,
}

impl Heard {
    /// `__osw.sound()`'s answer.
    pub fn json(&self) -> Value {
        let places: serde_json::Map<String, Value> = self
            .places
            .iter()
            .map(|(k, p)| {
                (
                    (*k).to_string(),
                    json!({"pan": p.pan, "muffle": p.muffle, "rooms": {"small": p.rooms[0], "medium": p.rooms[1], "large": p.rooms[2]}}),
                )
            })
            .collect();
        let loops: serde_json::Map<String, Value> = self
            .loops
            .iter()
            .map(|(k, n)| ((*k).to_string(), json!(n)))
            .collect();
        json!({
            "loops": loops,
            "places": places,
            "piece": self.piece,
            "once": self.once.iter().map(|(kind, at)| json!({"kind": kind, "at": at})).collect::<Vec<_>>(),
            "radius": self.radius,
            "steps": self.steps,
            "outside": self.outside,
        })
    }
}

/// A loop playing: its voice, and how far its speed wanders.
struct Loop {
    voice: u16,
    drift: Option<f64>,
}

pub struct WorldSound {
    content: Rc<Content>,
    pub acoustics: Acoustics,
    pub steps: Footsteps,
    pub outside: Outside,
    birds: Birds,
    rand: Rand,
    last_tick: f64,
    loops: BTreeMap<(&'static str, u32), Loop>,
    /// The piece of music playing.
    piece: Option<&'static str>,
    storeys: Option<StoreyLayout>,
    /// The lot in view (None: none): curtains are heard only in it.
    view: Option<ViewRect>,
    bed: Option<u16>,
    crickets: Option<u16>,
    rain: Option<u16>,
    room_tone: Option<u16>,
    /// Build mode's music playing (`under_music`): the outdoor beds kept down under it.
    scored: bool,
    /// Whether diegetic world music (stereo/radio/gramophone) is currently audible (not paused or hushed).
    music_audible: bool,
    /// Loops fading out, to be stopped at audio time.
    retiring: Vec<(u16, f64)>,
    /// Residents knocking last tick (by id), and when each knocks again (ms).
    knocking: HashMap<i64, f64>,
    /// Residents in the bath (by id), and when they got in (ms).
    bathers: HashMap<i64, f64>,
    /// Residents in a use with an `endSound` (by id): the use (`def:interaction`) and the sound.
    ending: HashMap<i64, (i64, &'static str)>,
    /// What each resident was doing (by id: the object, use and animation), to play a sound once as something starts.
    doing: HashMap<i64, String>,
    ambient: Vec<Ambient>,
    /// The sounds played once by the things on the lot in view: made before they're wanted.
    once_here: HashSet<&'static str>,
    def_of: HashMap<i64, i64>,
    tiles_of: HashMap<i64, Tiles>,
    /// The audio times of the doors heard lately.
    door_times: Vec<f64>,
    /// The curtains drawn shut as last told (None: not yet).
    curtains_were: Option<HashSet<i32>>,
    letterboxes: HashMap<i64, bool>,
    letterbox_defs: Option<HashSet<String>>,
    happened: Vec<Happened>,
    heard: Heard,
    hushed: bool,
    water_asked: bool,
    objects_index: HashMap<String, usize>,
    /// The things `def_of`, `tiles_of` and `letterboxes` were made of.
    objects_seen: Vec<Rc<ObjectPlacement>>,
}

/// Where a sound made at tile point (`x`, `z`) is, on screen at `pan`.
pub fn place_at(ac: &Acoustics, pan: f64, x: f64, z: f64) -> Place {
    let mut rooms = [0.0; 3];
    if let Some(i) = ac
        .size_at(x, z)
        .and_then(|s| ROOM_SIZES.iter().position(|r| *r == s))
    {
        rooms[i] = 1.0;
    }
    Place {
        pan,
        muffle: ac.muffle_at(x, z),
        rooms,
    }
}

/// The name of a sound played once as the `&'static str` the lists hold.
fn kind_of(name: &str) -> &'static str {
    once_kinds().into_iter().find(|k| *k == name).unwrap_or("")
}

/// A pan from where a point is on screen; off screen counts as the middle.
fn pan_at(view: &dyn View, p: [f64; 3]) -> f64 {
    view.project(p[0], p[1], p[2])
        .map_or(0.0, |s| screen_pan(s[0], view.screen().0, 0.7))
}

impl WorldSound {
    pub fn new(content: Rc<Content>, seed: u32) -> WorldSound {
        let finishes = content
            .floor_coverings
            .iter()
            .map(|c| c.finish.clone())
            .collect();
        let objects_index = content
            .object_list
            .iter()
            .enumerate()
            .map(|(i, o)| (o.id.clone(), i))
            .collect();
        WorldSound {
            content,
            acoustics: Acoustics::new(),
            steps: Footsteps::new(finishes),
            outside: Outside::default(),
            birds: Birds::new(),
            rand: Rand::new(seed),
            last_tick: f64::NEG_INFINITY,
            loops: BTreeMap::new(),
            piece: None,
            storeys: None,
            view: None,
            bed: None,
            crickets: None,
            rain: None,
            room_tone: None,
            scored: false,
            music_audible: false,
            retiring: Vec::new(),
            knocking: HashMap::new(),
            bathers: HashMap::new(),
            ending: HashMap::new(),
            doing: HashMap::new(),
            ambient: Vec::new(),
            once_here: HashSet::new(),
            def_of: HashMap::new(),
            tiles_of: HashMap::new(),
            door_times: Vec::new(),
            curtains_were: None,
            letterboxes: HashMap::new(),
            letterbox_defs: None,
            happened: Vec::new(),
            heard: Heard::default(),
            hushed: false,
            water_asked: false,
            objects_index,
            objects_seen: Vec::new(),
        }
    }

    /// The world's objects, and the lot in view (None: none): the ones there that sound by themselves.
    pub fn set_world(&mut self, w: &WorldView, view: Option<ViewRect>) {
        self.ambient.clear();
        self.once_here.clear();
        self.storeys = Some(w.layout);
        self.view = view;
        // (The room map made again only when the rooms changed: the ground compares them.)
        if self.steps.ground().set_world(Some(w)) {
            self.acoustics.set_world(
                Some(RoomMap {
                    width: w.width,
                    depth: w.depth,
                    rooms: w.rooms.iter().map(|r| u32::from(*r)).collect(),
                }),
                w.version as u64,
            );
        }
        let content = self.content.clone();
        // (Not every definition has uses: the countryside's walls and stiles have none.)
        let letterbox_defs = self.letterbox_defs.get_or_insert_with(|| {
            content
                .object_list
                .iter()
                .filter(|o| {
                    o.interactions
                        .iter()
                        .any(|i| i.sound.as_deref() == Some("letterbox"))
                })
                .map(|o| o.id.clone())
                .collect()
        });
        // (A list of the same length is taken in by what changed in it, a thing at a time: a door opened in a town of
        // thousands of things. The letterboxes as they were are read for the post just in.)
        let was = std::mem::take(&mut self.letterboxes);
        let in_place = self.objects_seen.len() == w.objects.len();
        let mut letterboxes = if in_place {
            was.clone()
        } else {
            HashMap::new()
        };
        if in_place {
            for (old, o) in self.objects_seen.iter().zip(w.objects) {
                if !Rc::ptr_eq(old, o) && old.id != o.id {
                    let id = old.id as i64;
                    self.def_of.remove(&id);
                    self.tiles_of.remove(&id);
                    letterboxes.remove(&id);
                }
            }
        } else {
            self.def_of.clear();
            self.tiles_of.clear();
        }
        for (i, o) in w.objects.iter().enumerate() {
            if in_place && Rc::ptr_eq(&self.objects_seen[i], o) {
                continue;
            }
            let id = o.id as i64;
            self.def_of
                .insert(id, self.objects_index.get(&o.def).map_or(-1, |i| *i as i64));
            self.tiles_of.insert(
                id,
                Tiles {
                    x: o.x,
                    z: o.z,
                    w: o.w,
                    d: o.d,
                },
            );
            if !letterbox_defs.contains(&o.def) {
                letterboxes.remove(&id);
                continue;
            }
            // The morning's post just in (none on the first sight of a letterbox; the whole street's comes at once,
            // and the one nearest the middle of the picture is heard: `happen`).
            let open = o.open.unwrap_or(false);
            if was.get(&id) == Some(&false) && open {
                self.happened.push(Happened {
                    kind: Kind::Letterbox,
                    id,
                });
            }
            letterboxes.insert(id, open);
        }
        self.letterboxes = letterboxes;
        self.objects_seen = w.objects.to_vec();
        let Some(view) = &self.view else { return };
        for o in w.objects {
            let storey = storey_of_row(&w.layout, o.z);
            let x = o.x + o.w / 2.0;
            let z = o.z - storey_row(&w.layout, storey) + o.d / 2.0;
            if x < view.x || x > view.x + view.w || z < view.z || z > view.z + view.d {
                continue;
            }
            let Some(def) = content.object(&o.def) else {
                continue;
            };
            let mut keys: Vec<&str> = def
                .sounds
                .iter()
                .flat_map(|m| m.values().map(String::as_str))
                .collect();
            for i in &def.interactions {
                keys.extend(i.sound.as_deref());
                keys.extend(i.end_sound.as_deref());
                keys.extend(i.self_serve.as_ref().and_then(|s| s.end_sound.as_deref()));
            }
            for key in keys {
                if let Some(k) = once_kind(key) {
                    self.once_here.insert(k);
                }
            }
            let runs = if o.running.unwrap_or(false) {
                def.runs.as_ref().and_then(|r| r.sound.as_deref())
            } else {
                None
            };
            let key = def.ambient.as_deref().or(runs);
            // Broken (worn out), it's still.
            let Some(kind) = key
                .and_then(sound_kind)
                .filter(|k| once_kind(k).is_none() && o.wear.unwrap_or(0.0) < 1.0)
            else {
                continue;
            };
            let under = def.ambient_while.as_deref().and_then(sound_kind);
            let tiles = Tiles {
                x: o.x,
                z: o.z,
                w: o.w,
                d: o.d,
            };
            self.ambient.push(Ambient {
                kind,
                x,
                y: storey * STOREY_HEIGHT + if under.is_some() { 1.8 } else { 0.6 },
                z,
                row: o.z + o.d / 2.0,
                when: under.map(|k| (k, tiles, false)),
            });
        }
    }

    /// The curtains drawn shut now (object ids, the simulation's `curtains` message): those drawn or opened since
    /// the last are heard on the next update.
    pub fn curtains(&mut self, shut: &HashSet<i32>) {
        for id in changed(self.curtains_were.as_ref(), shut) {
            self.happened.push(Happened {
                kind: Kind::Curtain,
                id: i64::from(id),
            });
        }
        self.curtains_were = Some(shut.clone());
    }

    /// What sounded on the last update: residents and things per loop, and the sounds played once.
    pub fn playing(&self) -> &Heard {
        &self.heard
    }

    /// Whether diegetic world music (stereo/radio/instrument) is currently audible.
    pub fn music_playing(&self) -> bool {
        self.music_audible
    }

    /// Build mode's music playing or not: the outdoor beds kept down under it (`AMBIENCE.under_music`), gliding there.
    pub fn under_music(&mut self, on: bool) {
        self.scored = on;
    }

    /// Whether the storey of a row (the world's) is shown.
    fn shown(&self, row: f64, game: Game) -> bool {
        self.storeys
            .is_some_and(|s| storey_shown(storey_of_row(&s, row), game.storey))
    }

    /// Whether tile point (`x`, `row`: the world's rows) is on a shown storey of the lot in view.
    fn in_view(&self, x: f64, row: f64, game: Game) -> bool {
        let (Some(view), Some(storeys)) = (&self.view, &self.storeys) else {
            return false;
        };
        if !self.shown(row, game) {
            return false;
        }
        let z = row - storey_row(storeys, storey_of_row(storeys, row));
        x >= view.x && x <= view.x + view.w && z >= view.z && z <= view.z + view.d
    }

    /// Where tile point (`x`, `row`), `up` m over its floor, is left to right if it's in the picture (and its pixel).
    fn in_picture(&self, view: &dyn View, x: f64, row: f64, up: f64) -> Option<(f64, [f64; 2])> {
        let storeys = self.storeys?;
        let storey = storey_of_row(&storeys, row);
        let s = view.project(
            x,
            storey * STOREY_HEIGHT + up,
            row - storey_row(&storeys, storey),
        )?;
        let (w, h) = view.screen();
        let (w, h) = (w.max(1.0), h.max(1.0));
        if s[0] < -0.05 * w || s[0] > 1.05 * w || s[1] < -0.05 * h || s[1] > 1.05 * h {
            return None;
        }
        Some((screen_pan(s[0], w, 0.7), s))
    }

    /// Asks a sound by kind (the water's: the one first wanted, then the rest one after another).
    fn made<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, kind: &str) -> Option<Sound> {
        let sound = mixer.sound(&Want::sound(kind));
        if sound.is_none() && WATER.contains(&kind) && !self.water_asked {
            self.water_asked = true;
            for k in WATER.iter().filter(|k| **k != kind) {
                mixer.sound(&Want::sound(k));
            }
        }
        sound
    }

    /// Plays a sound once at `place`; false while it's still being made.
    fn once<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        kind: &'static str,
        place: &Place,
    ) -> bool {
        let Some(s) = self.made(mixer, kind) else {
            return false;
        };
        let rate = 0.95 + 0.10 * self.rand.float();
        let level = once_level(kind).unwrap_or(0.0) * (0.92 + 0.12 * self.rand.float());
        play_once(mixer, s, level, place, rate, 0.0);
        true
    }

    /// One more user of a loop at `pan`, at tile point (`x`, `z`), bucketed per room up to `MAX_LOOP_ROOMS`.
    fn join(
        &self,
        users: &mut BTreeMap<&'static str, Vec<(u32, Users)>>,
        kind: &'static str,
        pan: f64,
        x: f64,
        z: f64,
    ) {
        let room = self.acoustics.room_at(x, z);
        let muffle = self.acoustics.muffle_at(x, z);
        let size_idx = self
            .acoustics
            .size_at(x, z)
            .and_then(|s| ROOM_SIZES.iter().position(|r| *r == s));
        let buckets = users.entry(kind).or_default();
        if let Some((_, u)) = buckets.iter_mut().find(|(r, _)| *r == room) {
            u.add(pan, muffle, size_idx);
        } else if buckets.len() < MAX_LOOP_ROOMS {
            let mut u = Users::default();
            u.add(pan, muffle, size_idx);
            buckets.push((room, u));
        } else {
            buckets[0].1.add(pan, muffle, size_idx);
        }
    }

    /// An ambient bed loop, silent until faded in; it starts somewhere along the loop, so it never sounds the same twice.
    fn bed<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        kind: &str,
        route: u32,
    ) -> Option<u16> {
        let s = mixer.sound(&Want::sound(kind))?;
        let at = self.rand.float() * s.secs;
        let v = mixer.play(&POOL, s, wire::WORLD, route, true, 0.0, at, 1.0)?;
        mixer.set(v, wire::LEVEL, 0.0, 0.0);
        Some(v)
    }

    /// An update (about ten times a second, with drawn frames): the loops, the sounds as things happen, the cars, the
    /// birds, the feet. `running`: the context runs (`Lifecycle::running`).
    #[allow(clippy::too_many_arguments)]
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        running: bool,
        settings: &Settings,
        frame: Frame,
        game: Game,
        view: &mut dyn View,
    ) {
        let now = frame.now;
        if now - self.last_tick < TICK_MS {
            return;
        }
        self.last_tick = now;
        self.hushed = false;
        let t = mixer.now();
        // Where the camera looks from (the voices are placed by it too, with the world's sounds off).
        let (target, radius) = view.camera();
        let row = self.storeys.map_or(0.0, |s| storey_row(&s, game.storey));
        self.acoustics.look(target[0], target[2] + row, radius);
        self.acoustics.set_walls(game.walls);
        // (Read every time, so they don't pile up while nothing is heard.)
        let doors = view.door_sounds();
        let happened = std::mem::take(&mut self.happened);
        let world_on = settings.world_sound && settings.world_volume > 0.0;
        self.retiring.retain(|&(v, at)| {
            if t >= at {
                mixer.stop(v);
                false
            } else {
                true
            }
        });
        if !running || !world_on {
            // (Nothing heard meanwhile: the cars are looked at afresh on the way back, so no door shut long ago sounds then.)
            self.music_audible = false;
            self.outside.forget();
            return;
        }
        let rate = mixer.rate();
        mixer.mix(
            wire::DISTANCE_GAIN,
            distance_gain(self.acoustics.radius),
            EASE / 3.0,
        );
        mixer.mix(
            wire::DISTANCE_CUTOFF,
            distance_cutoff(self.acoustics.radius).min(rate / 2.0),
            EASE / 3.0,
        );

        // Ambience by the time of day.
        let (curr, layout) = (frame.curr, frame.layout);
        let day_count = curr
            .get(layout.header.day as usize)
            .map_or(0.0, |v| f64::from(*v));
        let minute = curr
            .get(layout.header.minute as usize)
            .map_or(0.0, |v| f64::from(*v));
        let hour = (minute / 60.0) % 24.0;
        let day = daylight(hour);
        let night = 1.0 - smooth(4.5, 6.0, hour) * (1.0 - smooth(19.5, 21.0, hour));
        let weather = client_base::weather::weather_at(day_count, minute);
        let under = if self.scored {
            AMBIENCE.under_music
        } else {
            1.0
        };
        let dry = (1.0 - weather.rain * 0.78).max(0.18);
        let indoors = if game.storey < 0.0 {
            1.0
        } else {
            self.acoustics.inside()
        };
        let outdoors = if game.storey < 0.0 {
            0.0
        } else {
            1.0 - self.acoustics.inside() * 0.72
        };
        let outdoor_place = Place {
            pan: 0.0,
            muffle: indoors * 0.85,
            rooms: [0.0; 3],
        };
        if self.bed.is_none() {
            self.bed = self.bed(mixer, BED, wire::PLACED);
        }
        if self.crickets.is_none() {
            self.crickets = self.bed(mixer, CRICKETS, wire::PLACED);
        }
        if weather.rain > 0.01 && self.rain.is_none() {
            self.rain = self.bed(mixer, RAIN, wire::PLACED);
        }
        if self.room_tone.is_none() {
            self.room_tone = self.bed(mixer, ROOM_TONE, wire::PANNED);
        }
        if let Some(v) = self.bed {
            mixer.level(
                v,
                (AMBIENCE.bed.night + AMBIENCE.bed.day * day) * outdoors * under,
                FADE,
            );
            mixer.place(v, &outdoor_place, false);
        }
        if let Some(v) = self.crickets {
            mixer.level(v, AMBIENCE.crickets * night * outdoors * dry * under, FADE);
            mixer.place(v, &outdoor_place, false);
        }
        if let Some(v) = self.rain {
            let level = if game.storey < 0.0 {
                0.0
            } else {
                AMBIENCE.rain * weather.rain * (0.42 + 0.58 * outdoors) * under
            };
            mixer.level(v, level, FADE);
            mixer.place(v, &outdoor_place, false);
        }
        if let Some(v) = self.room_tone {
            mixer.level(v, AMBIENCE.room_tone * indoors * under, FADE);
        }
        self.birds.update(
            mixer,
            &mut self.rand,
            now,
            hour,
            outdoors * dry,
            under,
            view,
        );
        // The street and the weather: the cars passing, the town from above, the wind in the leaves.
        let cars = self.outside.update(
            mixer,
            &mut self.rand,
            &self.acoustics,
            view,
            frame,
            Look {
                still: game.speed == 0.0 || game.town_open,
                fast: game.speed > EVENTS.door.fastest,
                day,
                under,
            },
        );

        // Things in use on the lot in view, and knocks at the door.
        let k = &layout.sim;
        let count = curr
            .get(layout.header.sim_count as usize)
            .map_or(0, |v| *v as usize);
        let paused = game.speed == 0.0;
        let mut users: BTreeMap<&'static str, Vec<(u32, Users)>> = BTreeMap::new();
        let mut seen: HashSet<i64> = HashSet::new();
        let mut bathing: HashSet<i64> = HashSet::new();
        let mut once: Vec<(&'static str, f64)> = Vec::new();
        let mut here: HashSet<i64> = HashSet::new();
        let mut dancing = false;
        for kind in self.once_here.clone() {
            self.made(mixer, kind);
        }
        for kind in AHEAD {
            self.made(mixer, kind);
        }
        for a in &mut self.ambient {
            if let Some(w) = &mut a.when {
                w.2 = false;
            }
        }
        for i in 0..count {
            let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
            let field = |f: f64| {
                curr.get(o + f as usize)
                    .copied()
                    .map_or(f64::NAN, f64::from)
            };
            let action = field(k.action);
            let tag = (action >= 0.0)
                .then(|| layout.actions.get(action as usize).map(String::as_str))
                .flatten();
            let id = field(k.id) as i64;
            here.insert(id);
            // Where they stand (the world's rows: their storey's).
            let (sx, sz) = (field(k.x), field(k.z));
            // Cooking's clearing away and repairs are at an object without a use of it: by what that object is.
            let object = field(k.object) as i64;
            let def = match k.object_def.map(&field) {
                Some(d) if d >= 0.0 => d as i64,
                _ if object >= 0 => self.def_of.get(&object).copied().unwrap_or(-1),
                _ => -1,
            };
            let interaction = k.interaction.map_or(-1, |f| field(f) as i64);
            // A use that sounds as it ends (the flush): heard once they've moved on from it.
            let usage = if tag.is_some() && def >= 0 && interaction >= 0 {
                def * 1024 + interaction
            } else {
                -1
            };
            if let Some((was_use, was_kind)) = self.ending.get(&id).copied()
                && was_use != usage
            {
                self.ending.remove(&id);
                if let Some(head) = view.sim_head(i) {
                    let place = place_at(&self.acoustics, pan_at(view, head), sx, sz);
                    if self.once(mixer, was_kind, &place) {
                        once.push((was_kind, now));
                    }
                }
            }
            let end = match tag {
                Some(tag) if usage >= 0 => {
                    end_sound_of(&self.content, tag, def as i32, interaction as i32)
                }
                _ => None,
            };
            if let Some(end) = end {
                self.ending.insert(id, (usage, end));
                // Made while the use lasts, so it's there as it ends.
                self.made(mixer, end);
            }
            let head = if tag.is_some() {
                view.sim_head(i)
            } else {
                None
            };
            let drawn = head.is_some();
            // What they eat (`items` index + 1): a plate eaten with a fork sounds of cutlery.
            let plate_at = k.plate.map_or(0, |f| field(f) as i64);
            let plate = if plate_at > 0 {
                layout
                    .items
                    .as_ref()
                    .and_then(|items| items.get(plate_at as usize - 1))
                    .map_or("", String::as_str)
            } else {
                ""
            };
            let recipe = k.recipe.map_or(0, |f| field(f) as i32);
            let kind = tag.and_then(|tag| {
                sound_of(
                    &self.content,
                    tag,
                    def as i32,
                    interaction as i32,
                    recipe,
                    plate,
                )
            });
            // A sound played once as they start something (a fridge door): heard if they're drawn, once it's made.
            let doing = tag.map_or(String::new(), |tag| format!("{object}:{interaction}:{tag}"));
            let before = self.doing.get(&id).cloned();
            if before.as_deref() != Some(doing.as_str()) {
                let once_now = kind.filter(|k| once_kind(k).is_some());
                match (&before, once_now) {
                    (Some(_), Some(kind)) if drawn => {
                        if !paused {
                            let pan = pan_at(view, head.unwrap_or_default());
                            let place = place_at(&self.acoustics, pan, sx, sz);
                            if self.once(mixer, kind, &place) {
                                self.doing.insert(id, doing);
                                once.push((kind, now));
                            }
                        }
                    }
                    _ => {
                        self.doing.insert(id, doing);
                    }
                }
            }
            let (Some(tag), Some(head)) = (tag, head) else {
                continue;
            };
            let pan = pan_at(view, head);
            if knocks(&self.content, tag, def as i32, interaction as i32) {
                seen.insert(id);
                let next = self.knocking.get(&id).copied().unwrap_or(0.0);
                if !paused
                    && now >= next
                    && let Some(s) = mixer.sound(&Want::sound("knock"))
                {
                    let place = place_at(&self.acoustics, pan, sx, sz);
                    play_once(mixer, s, AMBIENCE.knock, &place, 1.0, 0.0);
                }
                if now >= next {
                    let wait = 2600.0 + self.rand.float() * 1200.0;
                    self.knocking.insert(id, now + wait);
                }
                continue;
            }
            let Some(mut kind) = kind.filter(|k| once_kind(k).is_none()) else {
                continue;
            };
            // A cooker hood over a hob in use draws the steam off.
            if let Some(tiles) = self.tiles_of.get(&object) {
                for a in &mut self.ambient {
                    if let Some((under, at, on)) = &mut a.when
                        && *under == kind
                        && overlaps(at, tiles)
                    {
                        *on = true;
                    }
                }
            }
            if kind == "bathFill" {
                // The bath runs while they get in, then it's just the water lapping.
                bathing.insert(id);
                let since = *self.bathers.entry(id).or_insert(now);
                if now - since > BATH_FILL * 1000.0 {
                    kind = "bathSoak";
                }
            }
            if kind == "music" && tag == "dance" {
                dancing = true;
            }
            self.join(&mut users, kind, pan, sx, sz);
        }
        // Things sounding by themselves, unless the town is shown instead of the lot.
        if !game.town_open {
            let mut joins = Vec::new();
            for a in &self.ambient {
                if matches!(&a.when, Some((_, _, false))) {
                    continue;
                }
                joins.push((a.kind, pan_at(view, [a.x, a.y, a.z]), a.x, a.row));
            }
            for (kind, pan, x, row) in joins {
                self.join(&mut users, kind, pan, x, row);
            }
        }
        self.ending.retain(|id, _| here.contains(id));
        self.doing.retain(|id, _| here.contains(id));
        // Things happening: doors and gates, curtains and the post, and the cars' (`outside.rs`).
        let hears = !paused
            && !game.town_open
            && game.speed <= EVENTS.door.fastest
            && distance_gain(self.acoustics.radius) >= EVENTS.door.farthest;
        if hears {
            let mut played = Vec::new();
            self.happen(mixer, view, game, t, &doors, &happened, &mut played);
            once.extend(played.into_iter().map(|k| (k, now)));
        }
        once.extend(cars.into_iter().map(|k| (k, now)));
        let kept = self
            .heard
            .once
            .iter()
            .filter(|s| now - s.1 < 10_000.0)
            .copied();
        let once_all: Vec<(&'static str, f64)> = kept.chain(once).collect();
        let mut agg_loops: BTreeMap<&'static str, f64> = BTreeMap::new();
        let mut agg_places: BTreeMap<&'static str, Place> = BTreeMap::new();
        for (&kind, buckets) in &users {
            let mut total = Users::default();
            for (_, u) in buckets {
                total.merge(u);
            }
            agg_loops.insert(kind, total.n);
            agg_places.insert(kind, total.place());
        }
        self.heard = Heard {
            loops: agg_loops,
            places: agg_places,
            piece: self.piece,
            once: once_all,
            radius: self.acoustics.radius,
            steps: Value::Null,
            outside: self.outside.heard().json(),
        };
        // The residents' feet (none while the town is shown instead of the lot).
        self.steps.update(
            mixer,
            &mut self.rand,
            &self.acoustics,
            view,
            frame,
            paused || game.town_open,
        );
        self.heard.steps = self.steps.heard();
        self.knocking.retain(|id, _| seen.contains(id));
        self.bathers.retain(|id, _| bathing.contains(id));
        let music_gain = Lifecycle::music_gain(settings);
        let desired_piece = users.contains_key("music").then(|| piece_at(hour, dancing));
        if let Some(piece) = desired_piece
            && Some(piece) != self.piece
        {
            let stale: Vec<(&'static str, u32)> = self
                .loops
                .keys()
                .filter(|(k, _)| *k == "music")
                .copied()
                .collect();
            for key in stale {
                if let Some(l) = self.loops.remove(&key) {
                    mixer.level(l.voice, 0.0, FADE);
                    self.retiring.push((l.voice, t + FADE * 3.0));
                }
            }
        }
        let mut active: BTreeMap<(&'static str, u32), (&LoopDef, Users)> = BTreeMap::new();
        for (&name, buckets) in &users {
            let Some(def) = LOOPS.iter().find(|(k, _)| *k == name).map(|(_, d)| d) else {
                continue;
            };
            if paused {
                continue;
            }
            for &(room, u) in buckets {
                active.insert((name, room), (def, u));
            }
        }
        let gone: Vec<(&'static str, u32)> = self
            .loops
            .keys()
            .filter(|k| !active.contains_key(k))
            .copied()
            .collect();
        for key in gone {
            // (Paused: silent but kept, so they go on where they were when the game does.)
            if paused {
                mixer.level(self.loops[&key].voice, 0.0, FADE);
                continue;
            }
            if let Some(l) = self.loops.remove(&key) {
                mixer.level(l.voice, 0.0, FADE);
                self.retiring.push((l.voice, t + FADE * 3.0));
            }
        }
        let mut music_audible = false;
        for (&(name, room), &(def, u)) in &active {
            // (The music at its own volume too: the residents playing drums, singing or a cello are the world's.)
            let music = name == "music" || MUSIC.contains(&name);
            let target = def.level * u.n.sqrt().min(1.6) * if music { music_gain } else { 1.0 };
            let piece =
                (name == "music").then(|| desired_piece.unwrap_or_else(|| piece_at(hour, dancing)));
            if !self.loops.contains_key(&(name, room)) {
                if target <= 0.0 {
                    continue;
                }
                // Still being made: it starts when it's ready.
                let Some(s) = self.made(mixer, piece.unwrap_or(name)) else {
                    continue;
                };
                let at = self.rand.float() * s.secs;
                let Some(v) = mixer.play(&POOL, s, wire::WORLD, wire::PLACED, true, 0.0, at, 1.0)
                else {
                    continue;
                };
                mixer.set(v, wire::LEVEL, 0.0, 0.0);
                mixer.place(v, &u.place(), true);
                if piece.is_some() {
                    self.piece = piece;
                }
                if let Some(drift) = def.drift {
                    let r = 1.0 + drift * (self.rand.float() * 2.0 - 1.0);
                    mixer.set(v, wire::RATE, r, 0.0);
                }
                self.loops.insert(
                    (name, room),
                    Loop {
                        voice: v,
                        drift: def.drift,
                    },
                );
            }
            let (voice, drift) = {
                let l = &self.loops[&(name, room)];
                (l.voice, l.drift)
            };
            mixer.level(voice, target, FADE);
            if music && target > 0.0 {
                music_audible = true;
            }
            mixer.place(voice, &u.place(), false);
            if let Some(drift) = drift
                && target > 0.0
                && self.rand.float() < 0.05
            {
                let r = 1.0 + drift * (self.rand.float() * 2.0 - 1.0);
                mixer.set(voice, wire::RATE, r, 1.5);
            }
        }
        self.music_audible = music_audible;
    }

    /// The doors and gates that opened or fell shut (a few at a time: `door_may`), and the curtains drawn and the post
    /// come (the nearest the middle of the picture: `EVENTS.curtain.most` curtains, one letterbox), each at its place
    /// if it's in the picture and its sound is made. A door or curtains on a storey not shown are not heard, nor
    /// curtains off the lot in view (a closed neighbour's house). At audio time `t`.
    #[allow(clippy::too_many_arguments)]
    fn happen<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        view: &dyn View,
        game: Game,
        t: f64,
        doors: &[DoorSound],
        happened: &[Happened],
        played: &mut Vec<&'static str>,
    ) {
        for d in doors {
            let kind = if d.shut { "doorClose" } else { "doorOpen" };
            let made = self.made(mixer, kind);
            let pan = if d.gate || self.shown(d.row, game) {
                self.in_picture(view, d.x, d.row, 1.0)
            } else {
                None
            };
            let (Some(made), Some((pan, _))) = (made, pan) else {
                continue;
            };
            if !door_may(&mut self.door_times, t) {
                continue;
            }
            let level = once_level(kind).unwrap_or(0.0)
                * if d.gate { EVENTS.door.gate } else { 1.0 }
                * (0.85 + 0.15 * self.rand.float());
            let place = place_at(&self.acoustics, pan, d.x, d.row);
            let rate = 0.94 + 0.12 * self.rand.float();
            play_once(
                mixer,
                made,
                level,
                &place,
                rate,
                if d.shut { DOOR_SHUT_AT } else { 0.0 },
            );
            played.push(kind_of(kind));
        }
        if happened.is_empty() {
            return;
        }
        let (w, h) = view.screen();
        let (w, h) = (w.max(1.0), h.max(1.0));
        let mut near: Vec<(Kind, &'static str, f64, f64, f64, f64)> = Vec::new();
        for hp in happened {
            // (Curtains by the object's `sounds.shut`: blinds' slats, an awning silent.)
            let sound = match hp.kind {
                Kind::Curtain => shut_sound_of(
                    &self.content,
                    self.def_of.get(&hp.id).copied().unwrap_or(-1) as i32,
                ),
                Kind::Letterbox => Some("letterbox"),
            };
            let (Some(tiles), Some(sound)) = (self.tiles_of.get(&hp.id).copied(), sound) else {
                continue;
            };
            let (x, row) = (tiles.x + tiles.w / 2.0, tiles.z + tiles.d / 2.0);
            if hp.kind == Kind::Curtain && !self.in_view(x, row, game) {
                continue;
            }
            let Some((pan, px)) = self.in_picture(view, x, row, 1.6) else {
                continue;
            };
            near.push((
                hp.kind,
                sound,
                x,
                row,
                pan,
                (px[0] / w - 0.5).hypot(px[1] / h - 0.5),
            ));
        }
        near.sort_by(|a, b| a.5.total_cmp(&b.5));
        let (mut curtains, mut post) = (0.0, 0);
        for (kind, name, x, row, pan, _) in near {
            let full = if kind == Kind::Curtain {
                curtains >= EVENTS.curtain.most
            } else {
                post >= 1
            };
            if full {
                continue;
            }
            let Some(made) = self.made(mixer, name) else {
                continue;
            };
            if kind == Kind::Curtain {
                curtains += 1.0;
            } else {
                post += 1;
            }
            let place = place_at(&self.acoustics, pan, x, row);
            let rate = 0.95 + 0.10 * self.rand.float();
            let level = once_level(name).unwrap_or(0.0) * (0.92 + 0.12 * self.rand.float());
            play_once(mixer, made, level, &place, rate, 0.0);
            played.push(kind_of(name));
        }
    }

    /// No updates for a while (drawing stopped): loops would hold their last level, so they fade out (back on the
    /// next update). `idle`: how long since the last frame (ms, by a clock that goes on while frames do not).
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, idle: f64, running: bool) {
        if self.hushed || idle < STALE_MS || !running {
            return;
        }
        self.hushed = true;
        self.music_audible = false;
        for l in self.loops.values() {
            mixer.level(l.voice, 0.0, FADE);
        }
        for v in [self.bed, self.crickets, self.rain, self.room_tone]
            .into_iter()
            .flatten()
        {
            mixer.level(v, 0.0, FADE);
        }
        self.outside.hush(mixer);
        self.birds.hush(mixer);
    }
}

/// A sound once at `level` at its place (`rate`: how fast, and with it how high; `offset`:
/// from that many seconds into it).
fn play_once<P: Port, M: Maker>(
    mixer: &mut Mixer<P, M>,
    s: Sound,
    level: f64,
    place: &Place,
    rate: f64,
    offset: f64,
) {
    if let Some(v) = mixer.play(
        &ONCE,
        s,
        wire::WORLD,
        wire::PLACED,
        false,
        0.0,
        offset,
        rate,
    ) {
        mixer.set(v, wire::LEVEL, level, 0.0);
        mixer.place(v, place, true);
    }
}

#[cfg(test)]
mod objects_tests {
    use super::*;
    use crate::tests::scene::content;

    #[test]
    fn the_first_sounds_are_all_made() {
        for kind in FIRST.iter().chain(&AHEAD) {
            assert!(Want::sound(kind).make(8000.0).is_some(), "{kind}");
        }
    }

    fn thing(id: f64, def: &str, x: f64, open: bool) -> Rc<ObjectPlacement> {
        Rc::new(
            serde_json::from_value(
                json!({ "id": id, "def": def, "x": x, "z": 2.0, "rot": 0.0, "w": 1.0, "d": 1.0,
                "quality": 0.0, "open": open }),
            )
            .expect("a thing"),
        )
    }

    fn taken(
        objects: &[Rc<ObjectPlacement>],
        before: Option<&[Rc<ObjectPlacement>]>,
    ) -> WorldSound {
        let rooms = vec![0u16; 64];
        let view = |objects| WorldView {
            version: 1.0,
            width: 8.0,
            depth: 8.0,
            layout: StoreyLayout {
                depth: 8.0,
                ..Default::default()
            },
            rooms: &rooms,
            objects,
            floors: None,
            meta: None,
        };
        let mut w = WorldSound::new(content(), 7);
        if let Some(before) = before {
            w.set_world(&view(before), None);
        }
        w.set_world(&view(objects), None);
        w
    }

    /// A list changed in place (a letterbox opened, a thing swapped for another) is taken in as a fresh one is.
    #[test]
    fn a_list_changed_in_place_is_taken_in_as_a_fresh_one() {
        let c = content();
        let letterbox = c
            .object_list
            .iter()
            .find(|o| {
                o.interactions
                    .iter()
                    .any(|i| i.sound.as_deref() == Some("letterbox"))
            })
            .map(|o| o.id.clone())
            .expect("a letterbox in the content");
        let other = c.object_list[0].id.clone();
        let before = vec![
            thing(1.0, &letterbox, 1.0, false),
            thing(2.0, &other, 2.0, false),
            thing(3.0, &other, 3.0, false),
        ];
        let mut after = before.clone();
        after[0] = thing(1.0, &letterbox, 1.0, true);
        after[2] = thing(4.0, &letterbox, 5.0, false);
        let (fresh, again) = (taken(&after, None), taken(&after, Some(&before)));
        let tiles = |w: &WorldSound| {
            let mut t: Vec<_> = w
                .tiles_of
                .iter()
                .map(|(id, t)| (*id, t.x, t.z, t.w, t.d))
                .collect();
            t.sort_by_key(|a| a.0);
            t
        };
        let mut defs: Vec<_> = again.def_of.iter().collect();
        defs.sort();
        let mut defs_fresh: Vec<_> = fresh.def_of.iter().collect();
        defs_fresh.sort();
        assert_eq!(defs, defs_fresh);
        assert_eq!(tiles(&again), tiles(&fresh));
        assert_eq!(again.letterboxes, fresh.letterboxes);
        assert!(again.letterboxes.len() == 2 && !again.def_of.contains_key(&3));
        // (The post just in: the letterbox that was shut is heard opening.)
        assert_eq!(again.happened.len(), 1);
    }
}
