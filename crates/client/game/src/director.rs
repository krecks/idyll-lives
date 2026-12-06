//! The watching director (`game/director.ts`): while the player leaves the game alone it picks what's worth seeing
//! at home (a conversation, a fight, a first kiss, someone carrying in and setting up something new, someone trying
//! out what was just built, a guest arriving, a story event) and frames it; when nothing is going on it looks
//! around the house. Any input hands the camera back (the session's `take_back`). It reads the newest snapshot
//! (`Snap`, shared with the app, which copies the rows each frame) and asks for shots (`Effect::Shot`) and walls.
//!
//! Held to the TS by golden runs (`goldens/director.ts` → `director.json`): two homes, 1,166 steps, every shot.

use crate::bridge::World;
use crate::session::{Effect, Seen};
use client_base::pmath;
use client_base::protocol_town::{FlatInfo, LotsAndFlats, PlotInfo, flat_of, lot_of};
use client_base::protocol_ui::SocialEvent;
use client_base::render_types::{GameShot, GameShotTarget, WallMode};
use client_base::settings::{DirectorPace, Settings};
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{StoreyLayout, ground_depth, storey_of_row};
use std::cell::RefCell;
use std::collections::HashSet;
use std::f64::consts::PI;
use std::rc::Rc;

/// The newest snapshot's header and residents' rows as the frame has them, with their layout: copied once a frame
/// by the app (`Play::keep`) and read by the director and walk mode, which the session calls without a picture.
#[derive(Debug, Default)]
pub struct Snap {
    pub rows: RefCell<Vec<f32>>,
    pub layout: SnapshotLayout,
}

impl Snap {
    pub fn new(layout: SnapshotLayout) -> Rc<Snap> {
        Rc::new(Snap {
            rows: RefCell::default(),
            layout,
        })
    }

    /// The rows the frame's snapshot `curr` has (its header and its residents').
    pub fn keep(&self, curr: &[f32]) {
        let l = &self.layout;
        let count = curr
            .get(l.header.sim_count as usize)
            .copied()
            .unwrap_or(0.0);
        let mut used = (l.header_len + f64::from(count) * l.sim_stride) as usize;
        // (The cars' rows too, for the street's sound: they start after room for every resident's.)
        if let (Some(base), Some(stride), Some(cars)) =
            (l.car_base, l.car_stride, l.header.car_count)
        {
            let cars = curr.get(cars as usize).copied().unwrap_or(0.0);
            if cars > 0.0 {
                used = used.max((base + f64::from(cars) * stride) as usize);
            }
        }
        let mut rows = self.rows.borrow_mut();
        rows.clear();
        rows.extend_from_slice(&curr[..used.min(curr.len())]);
    }
}

/// A float of the rows (NaN past them, as a typed array's `undefined` reads in arithmetic).
fn at(rows: &[f32], i: f64) -> f64 {
    if i >= 0.0 {
        rows.get(i as usize).map_or(f64::NAN, |v| f64::from(*v))
    } else {
        f64::NAN
    }
}

/// Hold times per pace (seconds): at least, at most.
fn hold(pace: DirectorPace) -> (f64, f64) {
    match pace {
        DirectorPace::Calm => (12.0, 30.0),
        DirectorPace::Lively => (7.0, 18.0),
    }
}
/// A moment this much more important than the current one may cut in early.
const CUT_IN: f64 = 30.0;
/// But never before this (seconds).
const MIN_CUT: f64 = 4.0;
/// How long a placed object counts as new (ms of real time).
const NEW_OBJECT_MS: f64 = 10.0 * 60_000.0;
/// How long a story event stays worth showing (ms).
const EVENT_MS: f64 = 20_000.0;
const SCAN_MS: f64 = 250.0;

/// What a moment is (the TS's string keys: two moments are the same moment when their keys are).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Talk(usize, f64),
    Setup(usize),
    Use(f64),
    Guest(usize),
    Event(f64),
    Near(f64),
    Outside(u32),
    House(u32),
}

/// Something worth looking at, with how much it's worth.
#[derive(Clone, Debug)]
struct Moment {
    key: Key,
    priority: f64,
    /// Residents (snapshot indices) to keep in frame; empty for a place.
    sims: Vec<f64>,
    shot: GameShot,
    walls: WallMode,
}

/// What the director reads of the world: the lots and flats, the storeys' rows, whose household each resident is
/// and each household's home.
#[derive(Debug, Clone, Default)]
pub struct Home {
    pub plots: Rc<Vec<PlotInfo>>,
    pub flats: Option<Rc<Vec<FlatInfo>>>,
    pub rows: StoreyLayout,
    /// Each resident's household (by the snapshot's index), and each household's plot.
    pub sims: Vec<(f64, f64)>,
    pub households: Vec<Option<f64>>,
}

impl Home {
    pub fn of(w: &World) -> Home {
        Home {
            plots: w.plots.clone(),
            flats: w.flats.clone(),
            rows: StoreyLayout {
                depth: w.depth,
                storey_depth: w.storey_depth,
                storeys: w.storeys,
                basement: w.basement,
            },
            sims: w.sims.iter().map(|s| (s.id, s.household)).collect(),
            households: w.households.iter().map(|h| h.plot).collect(),
        }
    }

    fn lots(&self) -> LotsAndFlats<'_> {
        LotsAndFlats {
            plots: &self.plots,
            flats: self.flats.as_deref().map(Vec::as_slice),
        }
    }

    fn household_plot(&self, household: f64) -> Option<Option<f64>> {
        (household >= 0.0)
            .then(|| self.households.get(household as usize).copied())
            .flatten()
    }
}

pub struct Director {
    snap: Rc<Snap>,
    /// Each social's category and whether it is the fight (`content.social(i)`).
    socials: Vec<(String, bool)>,
    world: Option<Home>,
    home: Option<f64>,
    running: bool,
    current: Option<Moment>,
    since: f64,
    last_scan: f64,
    last_sims: Vec<f64>,
    /// Objects placed recently (id, when), until they've been shown in use.
    fresh: Vec<(f64, f64)>,
    /// Story events at home still worth a look (in the order they came, as a `Map` keeps them), with when.
    events: Vec<(SocialEvent, f64)>,
    /// Guests seen on the lot (snapshot indices), so each arrival is shown once.
    guests: HashSet<usize>,
    ambient: u32,
    pace: DirectorPace,
    still: bool,
    random: Box<dyn FnMut() -> f64>,
    /// The shot the last cut asked for (given out with the next `update` or `show`), and its walls.
    shot: Option<GameShot>,
    walls: Option<WallMode>,
    /// Scans of the snapshot made (4 Hz while watching: the cost rule's count).
    pub scans: u32,
}

impl Director {
    /// `socials`: the content's, by index; `random`: `Math.random` (the ambient shot of someone at home).
    pub fn new(
        snap: Rc<Snap>,
        socials: &[client_base::content_types_b::SocialDef],
        random: Box<dyn FnMut() -> f64>,
    ) -> Director {
        Director {
            snap,
            socials: socials
                .iter()
                .map(|s| (s.category.clone(), s.id == "fight"))
                .collect(),
            world: None,
            home: None,
            running: false,
            current: None,
            since: 0.0,
            last_scan: 0.0,
            last_sims: Vec::new(),
            fresh: Vec::new(),
            events: Vec::new(),
            guests: HashSet::new(),
            ambient: 0,
            pace: DirectorPace::Calm,
            still: false,
            random,
            shot: None,
            walls: None,
            scans: 0,
        }
    }

    pub fn set_home(&mut self, world: Home, home: Option<f64>) {
        self.world = Some(world);
        self.home = home;
    }

    /// The pace and reduced motion (the settings).
    pub fn set_pace(&mut self, pace: DirectorPace, still: bool) {
        (self.pace, self.still) = (pace, still);
    }

    /// The cut's shot and walls not yet given out.
    pub fn take_cut(&mut self) -> Option<(GameShot, WallMode)> {
        let shot = self.shot.take()?;
        Some((shot, self.walls.take().unwrap_or(WallMode::Cutaway)))
    }

    /// A lot row on the ground's rows (residents upstairs are framed where they stand).
    fn ground_row(&self, z: f64) -> f64 {
        let d = self.world.as_ref().map_or(0.0, |w| ground_depth(&w.rows));
        if d > 0.0 { z - (z / d).floor() * d } else { z }
    }

    /// Forgets what's no longer new (also while not watching, so nothing piles up).
    fn prune(&mut self, now: f64) {
        self.fresh.retain(|(_, at)| now - at <= NEW_OBJECT_MS);
        self.events.retain(|(_, at)| now - at <= EVENT_MS);
    }

    pub fn begin(&mut self, now: f64) {
        if self.running {
            return;
        }
        self.running = true;
        self.current = None;
        self.scan(now, true);
    }

    pub fn end(&mut self) {
        self.running = false;
        self.current = None;
        (self.shot, self.walls) = (None, None);
    }

    /// Asks for a look at a story event (the journal); false when its people aren't at home.
    pub fn show_event(&mut self, e: &SocialEvent, now: f64) -> bool {
        let sims = self.at_home_of(e);
        if sims.is_empty() {
            return false;
        }
        self.running = true;
        let m = self.people_moment(Key::Event(e.id), 100.0, sims, None);
        self.cut(m, now);
        true
    }

    /// The event's people (once each) who are at home.
    fn at_home_of(&self, e: &SocialEvent) -> Vec<f64> {
        let mut sims = vec![e.a];
        if e.b != e.a {
            sims.push(e.b);
        }
        sims.retain(|s| self.at_home(*s));
        sims
    }

    /// Looks for moments a few times a second (`force`: now).
    pub fn scan(&mut self, now: f64, force: bool) {
        if !self.running || (!force && now - self.last_scan < SCAN_MS) {
            return;
        }
        self.scans += 1;
        self.last_scan = now;
        self.prune(now);
        let (min_hold, max_hold) = hold(self.pace);
        let held = (now - self.since) / 1000.0;
        let moments = self.moments();
        let current_key = self.current.as_ref().map(|c| c.key);
        let best = moments
            .iter()
            .find(|m| Some(m.key) != current_key && !self.same_sims(m))
            .or(moments.first())
            .cloned();
        let next = match self.current.take() {
            None => best.or_else(|| self.ambient_moment()),
            Some(current) => {
                let still_on =
                    current.sims.is_empty() || moments.iter().any(|m| m.key == current.key);
                let cuts_in = best
                    .as_ref()
                    .is_some_and(|b| b.priority >= current.priority + CUT_IN && held >= MIN_CUT);
                let longest = if current.sims.is_empty() {
                    min_hold * 1.5
                } else {
                    max_hold
                };
                let next = if cuts_in {
                    best
                } else if !still_on && held >= MIN_CUT {
                    best.or_else(|| self.ambient_moment())
                } else if held >= longest {
                    match best {
                        Some(b) if held >= min_hold => Some(b),
                        _ => self.ambient_moment(),
                    }
                } else if held >= min_hold
                    && best.as_ref().is_some_and(|b| b.priority > current.priority)
                {
                    best
                } else {
                    None
                };
                self.current = Some(current);
                next
            }
        };
        if let Some(next) = next
            && Some(next.key) != current_key
        {
            self.cut(next, now);
        }
    }

    fn cut(&mut self, m: Moment, now: f64) {
        self.since = now;
        self.last_sims.clone_from(&m.sims);
        match m.key {
            Key::Use(object) => self.fresh.retain(|(id, _)| *id != object),
            Key::Event(id) => self.events.retain(|(e, _)| e.id != id),
            _ => {}
        }
        let mut shot = m.shot.clone();
        if self.still {
            (shot.drift, shot.duration) = (shot.drift.map(|_| 0.0), shot.duration.map(|_| 0.0));
        }
        (self.shot, self.walls) = (Some(shot), Some(m.walls));
        self.current = Some(m);
    }

    fn same_sims(&self, m: &Moment) -> bool {
        !m.sims.is_empty()
            && m.sims.len() == self.last_sims.len()
            && m.sims.iter().all(|s| self.last_sims.contains(s))
    }

    /// Everything worth seeing right now, best first.
    fn moments(&mut self) -> Vec<Moment> {
        let (Some(world), Some(home)) = (self.world.as_ref(), self.home) else {
            return Vec::new();
        };
        let snap = self.snap.clone();
        let rows = snap.rows.borrow();
        let l = &snap.layout;
        let count = at(&rows, l.header.sim_count);
        let parcel = self.parcel_held();
        let mut out = Vec::new();
        let mut i = 0usize;
        while (i as f64) < count {
            if !self.at_home(i as f64) {
                self.guests.remove(&i);
                i += 1;
                continue;
            }
            let o = l.header_len + i as f64 * l.sim_stride;
            let read = |field: f64| at(&rows, o + field);
            // Conversations, seen from the one who started them.
            let social = read(l.sim.social);
            if social > 0.0 && read(l.sim.role) == 1.0 {
                let partner = read(l.sim.partner);
                if partner >= 0.0 && self.at_home(partner) {
                    let def = self.socials.get(social as usize - 1);
                    let priority = match def.map(|(c, fight)| (c.as_str(), *fight)) {
                        Some(("romantic", _)) => 60.0,
                        Some(("mean", true)) => 70.0,
                        Some(("mean", false)) => 55.0,
                        Some(("makeup", _)) => 40.0,
                        _ => 25.0,
                    };
                    out.push(self.people_moment(
                        Key::Talk(i, partner),
                        priority,
                        vec![i as f64, partner],
                        None,
                    ));
                }
            }
            // Setting up something new (sim-core `setup.rs`): the parcel carried in from the door, then put
            // together where it goes (no object yet: the new thing's type is `objectDef`).
            let object = read(l.sim.object);
            let carrying = parcel > 0.0 && l.sim.held.is_some_and(|h| read(h) == parcel);
            let assembling = object < 0.0
                && l.sim.object_def.is_some_and(|d| read(d) >= 0.0)
                && read(l.sim.action) >= 0.0;
            if carrying || assembling {
                out.push(self.people_moment(Key::Setup(i), 45.0, vec![i as f64], Some(8.5)));
            }
            // Trying out something new.
            if object >= 0.0
                && read(l.sim.action) >= 0.0
                && self.fresh.iter().any(|(id, _)| *id == object)
            {
                out.push(self.people_moment(Key::Use(object), 50.0, vec![i as f64], Some(8.5)));
            }
            // A guest arrives.
            let plot = world
                .sims
                .get(i)
                .and_then(|(_, h)| world.household_plot(*h));
            if let Some(plot) = plot
                && plot != Some(home)
                && !self.guests.contains(&i)
            {
                self.guests.insert(i);
                out.push(self.people_moment(Key::Guest(i), 45.0, vec![i as f64], Some(13.0)));
            }
            i += 1;
        }
        drop(rows);
        for (event, _) in &self.events {
            let sims = self.at_home_of(event);
            if !sims.is_empty() {
                let priority = if event.importance >= 2.0 { 100.0 } else { 40.0 };
                out.push(self.people_moment(Key::Event(event.id), priority, sims, None));
            }
        }
        // (A stable sort, as the TS's.)
        out.sort_by(|a, b| b.priority.total_cmp(&a.priority));
        out
    }

    /// The parcel item as the snapshot's `held` names it (its index + 1), 0 if content has none.
    fn parcel_held(&self) -> f64 {
        let items = self.snap.layout.items.as_deref().unwrap_or_default();
        items
            .iter()
            .position(|i| i == "parcel")
            .map_or(0.0, |p| p as f64 + 1.0)
    }

    /// A shot of residents: from the side of the line between them, close, walls cut away.
    fn people_moment(
        &self,
        key: Key,
        priority: f64,
        sims: Vec<f64>,
        radius: Option<f64>,
    ) -> Moment {
        let radius = radius.unwrap_or(if sims.len() > 1 { 10.5 } else { 9.5 });
        let rows = self.snap.rows.borrow();
        let l = &self.snap.layout;
        let pos = |i: f64| {
            let o = l.header_len + i * l.sim_stride;
            (
                at(&rows, o + l.sim.x),
                self.ground_row(at(&rows, o + l.sim.z)),
            )
        };
        let alpha = (sims.len() > 1).then(|| {
            let (ax, az) = pos(sims[0]);
            let (bx, bz) = pos(sims[1]);
            pmath::atan2(bz - az, bx - ax) + PI / 2.0
        });
        Moment {
            key,
            priority,
            shot: GameShot {
                target: None,
                follow: Some(sims.clone()),
                alpha,
                beta: Some(0.98),
                radius: Some(radius),
                drift: Some(0.015),
                duration: Some(2.6),
            },
            sims,
            walls: WallMode::Cutaway,
        }
    }

    /// Nothing going on: the whole house from above (a flat's whole building), a resident at home, or the outside.
    fn ambient_moment(&mut self) -> Option<Moment> {
        let world = self.world.as_ref()?;
        let plot = world
            .plots
            .get(lot_of(&world.lots(), self.home?) as usize)?;
        let [x0, z0, x1, z1] =
            plot.house
                .unwrap_or([plot.x, plot.z, plot.x + plot.w, plot.z + plot.d]);
        let kind = self.ambient % 4;
        self.ambient += 1;
        let target = GameShotTarget {
            x: (x0 + x1) / 2.0,
            z: (z0 + z1) / 2.0,
        };
        let size = (x1 - x0).max(z1 - z0);
        if kind == 1 {
            let residents = self.residents_at_home();
            if !residents.is_empty() {
                let who = residents[((self.random)() * residents.len() as f64).floor() as usize];
                let mut m = self.people_moment(Key::Near(who), 5.0, vec![who], Some(12.0));
                m.priority = 5.0;
                return Some(m);
            }
        }
        let shot = |beta: f64, radius: f64, drift: f64| GameShot {
            target: Some(target.clone()),
            follow: None,
            alpha: None,
            beta: Some(beta),
            radius: Some(radius),
            drift: Some(drift),
            duration: Some(3.2),
        };
        Some(if kind == 3 {
            Moment {
                key: Key::Outside(self.ambient),
                priority: 5.0,
                sims: Vec::new(),
                walls: WallMode::Up,
                shot: shot(1.12, 70f64.min(size * 1.7 + 12.0), 0.03),
            }
        } else {
            Moment {
                key: Key::House(self.ambient),
                priority: 5.0,
                sims: Vec::new(),
                walls: WallMode::Cutaway,
                shot: shot(0.72, 60f64.min(size * 1.25 + 8.0), 0.025),
            }
        })
    }

    fn residents_at_home(&self) -> Vec<f64> {
        let Some(world) = &self.world else {
            return Vec::new();
        };
        world
            .sims
            .iter()
            .filter(|(id, h)| world.household_plot(*h).flatten() == self.home && self.at_home(*id))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether resident `i` is on the home lot (in a flat, in it on its storey; and not away at work).
    fn at_home(&self, i: f64) -> bool {
        let (Some(world), Some(home)) = (&self.world, self.home) else {
            return false;
        };
        let lots = world.lots();
        let flat = flat_of(&lots, home);
        let plot = match flat {
            Some(f) => [f.x, f.z, f.w, f.d],
            None => match (home >= 0.0)
                .then(|| world.plots.get(home as usize))
                .flatten()
            {
                Some(p) => [p.x, p.z, p.w, p.d],
                None => return false,
            },
        };
        let rows = self.snap.rows.borrow();
        let l = &self.snap.layout;
        if i < 0.0 || i >= at(&rows, l.header.sim_count) {
            return false;
        }
        let o = l.header_len + i * l.sim_stride;
        if at(&rows, o + l.sim.away) > 0.0 {
            return false;
        }
        let x = at(&rows, o + l.sim.x);
        let row = at(&rows, o + l.sim.z);
        if let Some(f) = flat
            && storey_of_row(&world.rows, row) != f.storey
        {
            return false;
        }
        let z = self.ground_row(row);
        x >= plot[0] && z >= plot[1] && x < plot[0] + plot[2] && z < plot[1] + plot[3]
    }

    /// Objects the player just placed: their first use is worth a look.
    pub fn built(&mut self, ids: &[f64], now: f64) {
        self.prune(now);
        for id in ids {
            match self.fresh.iter_mut().find(|(f, _)| f == id) {
                Some(f) => f.1 = now,
                None => self.fresh.push((*id, now)),
            }
        }
    }

    /// New story events (any importance; the notable ones about people at home get a shot).
    pub fn heard(&mut self, events: &[SocialEvent], now: f64) {
        self.prune(now);
        for e in events.iter().filter(|e| e.importance >= 1.0) {
            match self.events.iter_mut().find(|(k, _)| k.id == e.id) {
                Some(slot) => *slot = (e.clone(), now),
                None => self.events.push((e.clone(), now)),
            }
        }
    }

    fn flush(&mut self, out: &mut Vec<Effect>) -> Option<WallMode> {
        let (shot, walls) = self.take_cut()?;
        out.push(Effect::Shot(Some(shot)));
        Some(walls)
    }
}

/// The session's director (`parts::Director`). A cut's walls come with the next frame's `update`.
impl crate::session::Director for Director {
    fn active(&self) -> bool {
        self.running
    }
    fn set_world(&mut self, world: &World, home: Option<f64>) {
        self.set_home(Home::of(world), home);
    }
    fn start(&mut self, now: f64) {
        self.begin(now);
    }
    fn stop(&mut self) {
        self.end();
    }
    fn update(&mut self, now: f64, _seen: &dyn Seen, out: &mut Vec<Effect>) -> Option<WallMode> {
        self.scan(now, false);
        self.flush(out)
    }
    fn show(&mut self, event: &SocialEvent, now: f64, out: &mut Vec<Effect>) -> bool {
        let shown = self.show_event(event, now);
        if let Some((shot, walls)) = self.take_cut() {
            out.push(Effect::Shot(Some(shot)));
            self.walls = Some(walls);
        }
        shown
    }
    fn note_built(&mut self, objects: &[f64], now: f64) {
        self.built(objects, now);
    }
    fn note_events(&mut self, events: &[SocialEvent], now: f64) {
        self.heard(events, now);
    }
    fn settings(&mut self, s: &Settings) {
        self.set_pace(s.director_pace, s.reduced_motion);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::content_types_b::SocialDef;
    use serde_json::Value;

    fn num(v: &Value) -> f64 {
        v.as_f64().unwrap_or(f64::NAN)
    }

    /// Every number as a float (the golden's integers are JSON integers).
    fn norm(v: &Value) -> Value {
        match v {
            Value::Number(n) => n.as_f64().into(),
            Value::Array(a) => a.iter().map(norm).collect(),
            Value::Object(o) => {
                Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
            }
            v => v.clone(),
        }
    }

    fn shot_json(s: &GameShot) -> Value {
        let mut o = serde_json::Map::new();
        if let Some(t) = &s.target {
            o.insert("target".into(), serde_json::json!({ "x": t.x, "z": t.z }));
        }
        if let Some(f) = &s.follow {
            o.insert("follow".into(), serde_json::json!(f));
        }
        for (k, v) in [
            ("alpha", s.alpha),
            ("beta", s.beta),
            ("radius", s.radius),
            ("drift", s.drift),
            ("duration", s.duration),
        ] {
            if let Some(v) = v {
                o.insert(k.into(), serde_json::json!(v));
            }
        }
        Value::Object(o)
    }

    fn home_of(w: &Value) -> Home {
        Home {
            plots: Rc::new(serde_json::from_value(w["plots"].clone()).unwrap()),
            flats: w
                .get("flats")
                .map(|f| Rc::new(serde_json::from_value(f.clone()).unwrap())),
            rows: StoreyLayout {
                depth: num(&w["depth"]),
                storey_depth: w.get("storeyDepth").map(num),
                storeys: w.get("storeys").map(num),
                basement: None,
            },
            sims: w["sims"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| (num(&s["id"]), num(&s["household"])))
                .collect(),
            households: w["households"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| h["plot"].as_f64())
                .collect(),
        }
    }

    #[test]
    fn the_director_takes_the_tss_shots() {
        let golden: Value = serde_json::from_str(include_str!("../goldens/director.json")).unwrap();
        let layout: SnapshotLayout = serde_json::from_value(golden["layout"].clone()).unwrap();
        let socials: Vec<SocialDef> = serde_json::from_value(golden["socials"].clone()).unwrap();
        let mut cuts = 0;
        for run in golden["runs"].as_array().unwrap() {
            let snap = Snap::new(layout.clone());
            // `Math.random` as the golden replaced it (Park-Miller from 1).
            let seed = Rc::new(std::cell::Cell::new(1.0f64));
            let s = seed.clone();
            let random = Box::new(move || {
                s.set((s.get() * 16807.0) % 2147483647.0);
                s.get() / 2147483647.0
            });
            let mut d = Director::new(snap.clone(), &socials, random);
            d.set_home(home_of(&run["world"]), Some(num(&run["home"])));
            let width = (layout.header_len + layout.max_sims * layout.sim_stride) as usize;
            let k = &layout.sim;
            for (n, (step, want)) in run["steps"]
                .as_array()
                .unwrap()
                .iter()
                .zip(run["out"].as_array().unwrap())
                .enumerate()
            {
                let t = num(&step["t"]);
                match step["pace"].as_str() {
                    Some("lively") => d.pace = DirectorPace::Lively,
                    Some(_) => d.pace = DirectorPace::Calm,
                    None => {}
                }
                if let Some(still) = step["still"].as_bool() {
                    d.still = still;
                }
                if let Some(rows) = step["rows"].as_array() {
                    let mut f = vec![0f32; width];
                    f[layout.header.sim_count as usize] = rows.len() as f32;
                    for (i, r) in rows.iter().enumerate() {
                        let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
                        let get = |name: &str, or: f64| r.get(name).map_or(or, num) as f32;
                        f[o + k.id as usize] = i as f32;
                        f[o + k.x as usize] = get("x", 0.0);
                        f[o + k.z as usize] = get("z", 0.0);
                        f[o + k.away as usize] = get("away", 0.0);
                        f[o + k.social as usize] = get("social", 0.0);
                        f[o + k.role as usize] = get("role", 0.0);
                        f[o + k.partner as usize] = get("partner", -1.0);
                        f[o + k.object as usize] = get("object", -1.0);
                        f[o + k.action as usize] = get("action", -1.0);
                        f[o + k.object_def.unwrap() as usize] = get("objectDef", -1.0);
                        f[o + k.held.unwrap() as usize] = get("held", 0.0);
                    }
                    snap.rows.replace(f);
                }
                let mut answer = Value::Null;
                match step["call"].as_str().unwrap_or("update") {
                    "update" => d.scan(t, false),
                    "start" => d.begin(t),
                    "stop" => d.end(),
                    "show" => {
                        let e: SocialEvent = serde_json::from_value(step["arg"].clone()).unwrap();
                        answer = d.show_event(&e, t).into();
                    }
                    "built" => {
                        let ids: Vec<f64> = serde_json::from_value(step["arg"].clone()).unwrap();
                        d.built(&ids, t);
                    }
                    "events" => {
                        let es: Vec<SocialEvent> =
                            serde_json::from_value(step["arg"].clone()).unwrap();
                        d.heard(&es, t);
                    }
                    other => panic!("{other}"),
                }
                let shots: Vec<Value> = d
                    .take_cut()
                    .map(|(shot, walls)| {
                        let walls = match walls {
                            WallMode::Up => "up",
                            WallMode::Cutaway => "cutaway",
                            WallMode::Down => "down",
                        };
                        serde_json::json!({ "shot": shot_json(&shot), "walls": walls })
                    })
                    .into_iter()
                    .collect();
                cuts += shots.len();
                assert_eq!(norm(&shots.into()), norm(&want["shots"]), "step {n} at {t}");
                assert_eq!(Value::from(d.running), want["active"], "step {n} at {t}");
                assert_eq!(answer, want["answer"], "step {n} at {t}");
            }
        }
        assert_eq!(cuts, 33);
    }
}
