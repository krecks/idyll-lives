//! What a new world costs. The simulation sends a world for every opened door and every growth stage, so most are
//! patched into what is on screen: no build. One whose residents alone differ has them built again and the rest
//! patched. Anything else is built. Builds run one after the other and only the newest world waits; a build the
//! roaming camera has left for another lot is given up.
//!
//! A world that waited behind a build is looked at again when its turn comes, against what that
//! build put on screen: often it differs only by a door (a build is the whole lot). And a build given up leaves the
//! last lot whole on screen
//! (it is replaced only when the next is made), so the camera coming back to it finds it built.
//!
//! `Builds` keeps what was built and what waits. `W` is the owner's world (its `Rc`), handed back when its build
//! starts; `Seen` is what of it the ladder compares, its parts shared with it, so a part that did not change is
//! the same allocation and is passed over.

use client_base::protocol_build::{ObjectPlacement, SimInfo};
use client_base::protocol_town::{RoadPlan, WorldMeta};
use client_base::protocol_world::{GarageInfo, PorchInfo, PorchPieceInfo};
use client_base::render_types::ViewRect;
use std::fmt;
use std::rc::Rc;

use super::jobs::ROAM_SLICE_MS;

/// Whether two resident rosters draw identically (`SimCount`, `Sim`, `SimLook`).
fn same_sims(a: &Rc<Vec<SimInfo>>, b: &Rc<Vec<SimInfo>>) -> bool {
    if Rc::ptr_eq(a, b) {
        return true;
    }
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).all(|(sa, sb)| {
        sa.id == sb.id
            && sa.gender == sb.gender
            && sa.stage == sb.stage
            && sa.name == sb.name
            && sa.appearance == sb.appearance
    })
}

/// Whether two placements draw the same: everything a thing is drawn from but its open state and growth (drawn
/// without a build: `Step::Patch`). Wear, quality and what it is worth do not change the model.
pub fn same_object(a: &ObjectPlacement, b: &ObjectPlacement) -> bool {
    a.id == b.id
        && a.def == b.def
        && a.x == b.x
        && a.z == b.z
        && a.rot == b.rot
        && a.turn == b.turn
        && a.offset == b.offset
        && a.size == b.size
        && a.tall == b.tall
        && a.lift == b.lift
        && a.w == b.w
        && a.d == b.d
        && a.colors == b.colors
}

/// Whether two worlds' garages are the same (none and none are; none and an empty list are not).
fn same_garages(a: Option<&Rc<Vec<GarageInfo>>>, b: Option<&Rc<Vec<GarageInfo>>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b) || a == b,
        _ => false,
    }
}

/// Whether two lists of records are the same (the porches, their pieces); none is an empty one.
fn same_list<T: PartialEq>(a: Option<&Rc<Vec<T>>>, b: Option<&Rc<Vec<T>>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if Rc::ptr_eq(a, b) => true,
        _ => a.map_or(&[][..], |l| &l[..]) == b.map_or(&[][..], |l| &l[..]),
    }
}

/// The same part of the town in view.
pub fn same_view(a: Option<&ViewRect>, b: Option<&ViewRect>) -> bool {
    a == b
}

/// What the ladder reads of a world (`WorldStructure`), its parts shared with the owner's.
#[derive(Clone, Debug)]
pub struct Seen {
    pub width: f64,
    pub depth: f64,
    pub storeys: Option<f64>,
    pub storey_depth: Option<f64>,
    pub basement: Option<f64>,
    /// Changes whenever the lot (walls, floors, fences, coverings) does; not with furniture.
    pub lot_version: f64,
    pub objects: Rc<Vec<Rc<ObjectPlacement>>>,
    pub sims: Rc<Vec<SimInfo>>,
    pub garages: Option<Rc<Vec<GarageInfo>>>,
    pub porches: Option<Rc<Vec<PorchInfo>>>,
    pub porch_pieces: Option<Rc<Vec<PorchPieceInfo>>>,
    pub meta: Option<Rc<WorldMeta>>,
}

/// What keeps a world from being patched into what is on screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    NeverBuilt,
    Building,
    Town,
    Storey { now: f64, built: f64 },
    View,
    Flats,
    Size,
    Storeys,
    Lot,
    Garages,
    Porches,
    ObjectCount,
    Object { id: f64, def: String },
    SimCount,
    Sim(f64),
    SimLook(f64),
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::NeverBuilt => f.write_str("never built"),
            Why::Building => f.write_str("building"),
            Why::Town => f.write_str("town"),
            Why::Storey { now, built } => write!(f, "storey {now} built {built}"),
            Why::View => f.write_str("view"),
            Why::Flats => f.write_str("flats"),
            Why::Size => f.write_str("size"),
            Why::Storeys => f.write_str("storeys"),
            Why::Lot => f.write_str("lot"),
            Why::Garages => f.write_str("garages"),
            Why::Porches => f.write_str("porches"),
            Why::ObjectCount => f.write_str("object count"),
            Why::Object { id, def } => write!(f, "object {id} {def}"),
            Why::SimCount => f.write_str("sim count"),
            Why::Sim(id) => write!(f, "sim {id}"),
            Why::SimLook(id) => write!(f, "sim look {id}"),
        }
    }
}

/// The renderer's own state a world is placed in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now<'a> {
    /// The menus' town is shown.
    pub town: bool,
    /// The storey in view.
    pub storey: f64,
    /// Which parts of the building in view may not be shown open now, as their plot ids joined.
    pub flats: &'a str,
}

/// What became of a world just placed.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Patched in place, now: the things that changed (their clips and picking boxes follow; no build).
    Patch(Vec<Rc<ObjectPlacement>>),
    /// It waits for `Builds::start`; `why`: what kept it from being patched (None: its roads changed, or a build was
    /// asked for).
    Wait(Option<Why>),
}

/// A world waiting for its turn, or running: what it was placed with.
struct Ask<W> {
    world: W,
    seen: Seen,
    view: Option<ViewRect>,
    town: bool,
    storey: f64,
    flats: String,
    /// Built whatever it is (its roads changed, a build was asked for).
    forced: bool,
    sims: bool,
}

/// What `Builds::start` hands out.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// Nothing to build after all: the build before it put on screen all but these things' state. Patched now; the
    /// world is on screen (no `done`).
    Patch(Vec<Rc<ObjectPlacement>>),
    /// Only the residents are built again (one came or went, grew up, looks different): the things that changed
    /// since the last build, to patch first. `done` when they are back.
    Sims(Vec<Rc<ObjectPlacement>>),
    /// Built; `again`: the last build was given up for this one, and what it left half built is built again, the
    /// lot's layer first. `done` when it is on screen.
    Build { again: bool },
}

#[derive(Debug)]
pub struct Started<W> {
    pub world: W,
    pub view: Option<ViewRect>,
    pub work: Work,
}

/// How many worlds went which way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub patched: u32,
    pub sims: u32,
    pub built: u32,
    pub superseded: u32,
}

/// The worlds built and waiting.
pub struct Builds<W> {
    built: Option<Seen>,
    built_storey: f64,
    /// The view being built, else the one built.
    view: Option<ViewRect>,
    /// The closed parts as built.
    closed: String,
    /// The view and closed parts of what is on screen: a build that stops or fails leaves them (here the last lot
    /// stays whole on screen until the next one takes its place).
    shown: (Option<ViewRect>, String),
    next: Option<Ask<W>>,
    running: Option<Ask<()>>,
    /// The next world is built whatever it is (a setting that changes what is drawn).
    pub rebuild_next: bool,
    again: bool,
    pub counts: Counts,
}

impl<W> Default for Builds<W> {
    fn default() -> Builds<W> {
        Builds {
            built: None,
            built_storey: 0.0,
            view: None,
            closed: String::new(),
            shown: (None, String::new()),
            next: None,
            running: None,
            rebuild_next: false,
            again: false,
            counts: Counts::default(),
        }
    }
}

/// The things of `now` that are not the same allocations as `was`' (a thing that did not change is kept); all of
/// them when the lists differ in length.
fn changed(was: Option<&Seen>, now: &Seen) -> Vec<Rc<ObjectPlacement>> {
    match was.filter(|w| w.objects.len() == now.objects.len()) {
        Some(was) if Rc::ptr_eq(&was.objects, &now.objects) => Vec::new(),
        Some(was) => now
            .objects
            .iter()
            .zip(was.objects.iter())
            .filter(|(o, w)| !Rc::ptr_eq(o, w))
            .map(|(o, _)| o.clone())
            .collect(),
        None => now.objects.to_vec(),
    }
}

/// A road's bridge decks (none is an empty list).
fn decks(r: &RoadPlan) -> &[[f64; 2]] {
    r.bridges.as_deref().unwrap_or(&[])
}

/// Whether the roads changed under the same town: a road the land's water bridged, or the bridge taken back. Built
/// again (the street laid out on them, the land's surface solved with them), not patched.
fn roads_changed(was: Option<&Seen>, now: &Seen) -> bool {
    let (Some(a), Some(b)) = (was.and_then(|w| w.meta.as_ref()), now.meta.as_ref()) else {
        return false;
    };
    let (Some(was), Some(now)) = (a.roads.as_ref(), b.roads.as_ref()) else {
        return false;
    };
    if Rc::ptr_eq(a, b) {
        return false;
    }
    was.len() != now.len() || was.iter().zip(now).any(|(a, b)| decks(a) != decks(b))
}

impl<W> Builds<W> {
    /// The view being built, else the one built.
    pub fn view(&self) -> Option<&ViewRect> {
        self.view.as_ref()
    }

    /// The world on screen (None: none built yet).
    pub fn built(&self) -> Option<&Seen> {
        self.built.as_ref()
    }

    /// A world is being built.
    pub fn building(&self) -> bool {
        self.running.is_some()
    }

    /// A build runs or waits: held frames and the stream wait for it.
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.next.is_some()
    }

    /// What keeps `world` from being patched into what is on screen (None: nothing); `sims` false: its residents
    /// left out.
    pub fn unpatchable(
        &self,
        world: &Seen,
        view: Option<&ViewRect>,
        now: &Now,
        sims: bool,
    ) -> Option<Why> {
        let Some(built) = &self.built else {
            return Some(Why::NeverBuilt);
        };
        if self.running.is_some() {
            return Some(Why::Building);
        }
        if now.town {
            return Some(Why::Town);
        }
        if now.storey != self.built_storey {
            return Some(Why::Storey {
                now: now.storey,
                built: self.built_storey,
            });
        }
        if !same_view(view, self.view.as_ref()) {
            return Some(Why::View);
        }
        // (A flat of the building in view opened or closed: its things, its residents and its lid.)
        if now.flats != self.closed {
            return Some(Why::Flats);
        }
        if built.width != world.width
            || built.depth != world.depth
            || built.storeys != world.storeys
        {
            return Some(Why::Size);
        }
        if built.storey_depth != world.storey_depth || built.basement != world.basement {
            return Some(Why::Storeys);
        }
        // The lot itself (walls, rooms, floors, fences) is what costs a build; a lean message never has it.
        if built.lot_version != world.lot_version {
            return Some(Why::Lot);
        }
        if !same_garages(built.garages.as_ref(), world.garages.as_ref()) {
            return Some(Why::Garages);
        }
        if !same_list(built.porches.as_ref(), world.porches.as_ref())
            || !same_list(built.porch_pieces.as_ref(), world.porch_pieces.as_ref())
        {
            return Some(Why::Porches);
        }
        if built.objects.len() != world.objects.len() {
            return Some(Why::ObjectCount);
        }
        if !Rc::ptr_eq(&built.objects, &world.objects) {
            for (a, b) in built.objects.iter().zip(world.objects.iter()) {
                if !Rc::ptr_eq(a, b) && !same_object(a, b) {
                    return Some(Why::Object {
                        id: b.id,
                        def: b.def.clone(),
                    });
                }
            }
        }
        if !sims || same_sims(&built.sims, &world.sims) {
            return None;
        }
        if built.sims.len() != world.sims.len() {
            return Some(Why::SimCount);
        }
        for (a, b) in built.sims.iter().zip(world.sims.iter()) {
            if a.id != b.id || a.gender != b.gender || a.stage != b.stage || a.name != b.name {
                return Some(Why::Sim(b.id));
            }
            if a.appearance != b.appearance {
                return Some(Why::SimLook(b.id));
            }
        }
        None
    }

    /// A world from the simulation for `view`. `Step::Patch`: it is on screen once the owner has
    /// patched the things named; else it waits for `start` (only the newest does).
    pub fn place(&mut self, world: W, seen: Seen, view: Option<ViewRect>, now: &Now) -> Step {
        let forced =
            std::mem::take(&mut self.rebuild_next) || roads_changed(self.built.as_ref(), &seen);
        let why = if forced {
            None
        } else {
            let Some(why) = self.unpatchable(&seen, view.as_ref(), now, true) else {
                let things = changed(self.built.as_ref(), &seen);
                self.built = Some(seen);
                self.counts.patched += 1;
                return Step::Patch(things);
            };
            Some(why)
        };
        self.next = Some(Ask {
            world,
            seen,
            view,
            town: now.town,
            storey: now.storey,
            flats: now.flats.to_string(),
            forced,
            sims: false,
        });
        Step::Wait(why)
    }

    /// The next piece of work, when no build runs and a world waits. It is looked at again against what is on
    /// screen now: patched after all, its residents alone built again, or built. The owner does it and says `done`
    /// (or `failed`).
    pub fn start(&mut self) -> Option<Started<W>> {
        if self.running.is_some() {
            return None;
        }
        let ask = self.next.take()?;
        let now = Now {
            town: ask.town,
            storey: ask.storey,
            flats: &ask.flats,
        };
        let patchable = |sims| {
            !ask.forced
                && self
                    .unpatchable(&ask.seen, ask.view.as_ref(), &now, sims)
                    .is_none()
        };
        let (all, but_sims) = (patchable(true), patchable(false));
        let (world, view) = (ask.world, ask.view.clone());
        let work = if all {
            let things = changed(self.built.as_ref(), &ask.seen);
            self.built = Some(ask.seen);
            self.counts.patched += 1;
            return Some(Started {
                world,
                view,
                work: Work::Patch(things),
            });
        } else if but_sims {
            // Only the residents differ: they are built again, the rest patched. (A big world built its lot, street,
            // cars and birds again for it: frames of 70 to 110 ms.)
            Work::Sims(changed(self.built.as_ref(), &ask.seen))
        } else {
            (self.view, self.closed) = (ask.view.clone(), ask.flats.clone());
            Work::Build {
                again: std::mem::take(&mut self.again),
            }
        };
        self.running = Some(Ask {
            world: (),
            seen: ask.seen,
            view: ask.view,
            town: ask.town,
            storey: ask.storey,
            flats: ask.flats,
            forced: ask.forced,
            sims: matches!(work, Work::Sims(_)),
        });
        Some(Started { world, view, work })
    }

    /// The running build is on screen, built with `storey` in view.
    pub fn done(&mut self, storey: f64) {
        let Some(run) = self.running.take() else {
            return;
        };
        if run.sims {
            self.counts.sims += 1;
        } else {
            self.counts.built += 1;
            self.built_storey = storey;
            self.shown = (self.view.clone(), self.closed.clone());
        }
        self.built = Some(run.seen);
    }

    /// The running build failed: what was on screen stays the world built.
    pub fn failed(&mut self) {
        if self.running.take().is_some() {
            (self.view, self.closed) = self.shown.clone();
        }
    }

    /// Asked by a running build after each turn it gives (`pace`), with the slice it ran in: whether the roaming
    /// camera settled on another lot meanwhile. Then the build stops where it is (`give_up`) and the next starts.
    pub fn superseded(&self, slice: f64) -> bool {
        slice == ROAM_SLICE_MS
            && self.running.is_some()
            && self
                .next
                .as_ref()
                .is_some_and(|n| !same_view(n.view.as_ref(), self.view.as_ref()))
    }

    /// The running build stops for a newer lot (`BuildSuperseded`).
    pub fn give_up(&mut self) {
        if self.running.take().is_some() {
            (self.view, self.closed) = self.shown.clone();
            self.again = true;
            self.counts.superseded += 1;
        }
    }

    /// `seen` put on screen without a build (New game's stage's edited town taken on in place): built now.
    pub fn adopt(&mut self, seen: Seen) {
        self.built = Some(seen);
    }

    /// Whether `seen` keeps the currently built resident rosters identical.
    pub fn sims_unchanged(&self, seen: &Seen) -> bool {
        self.built
            .as_ref()
            .is_some_and(|b| same_sims(&b.sims, &seen.sims))
    }

    /// Adopts `seen` after patching placed objects directly onto the existing `Lot` and clears any pending build.
    pub fn finish_object_patch(&mut self, seen: Seen) {
        self.built = Some(seen);
        self.next = None;
        self.counts.patched += 1;
    }

    /// The session ended (`clear`): nothing is built, nothing waits.
    pub fn clear(&mut self) {
        *self = Builds {
            counts: self.counts,
            ..Builds::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn thing(id: u32, more: Value) -> Rc<ObjectPlacement> {
        let mut o = json!({ "id": id, "def": "fridge", "x": 3, "z": 4, "rot": 0, "w": 1, "d": 1, "quality": 0,
            "sellValue": 100 });
        for (k, v) in more.as_object().into_iter().flatten() {
            o[k] = v.clone();
        }
        Rc::new(serde_json::from_value(o).expect("a placement"))
    }

    fn sim(id: u32, name: &str, seed: u32) -> SimInfo {
        serde_json::from_value(json!({ "id": id, "name": name, "household": 0, "gender": "female",
            "attractedTo": [], "appearance": { "seed": seed }, "traits": [], "perks": [], "stage": "adult" }))
        .expect("a resident")
    }

    fn world(objects: Vec<Rc<ObjectPlacement>>) -> Seen {
        Seen {
            width: 64.0,
            depth: 128.0,
            storeys: Some(2.0),
            storey_depth: Some(64.0),
            basement: None,
            lot_version: 7.0,
            objects: Rc::new(objects),
            sims: Rc::new(vec![sim(0, "Ada", 1), sim(1, "Ben", 2)]),
            garages: None,
            porches: None,
            porch_pieces: None,
            meta: None,
        }
    }

    const VIEW: ViewRect = ViewRect {
        x: 8.0,
        z: 8.0,
        w: 16.0,
        d: 20.0,
    };
    const NOW: Now = Now {
        town: false,
        storey: 0.0,
        flats: "",
    };

    /// `b` built for `VIEW` and on screen.
    fn built(b: &mut Builds<u32>, w: &Seen) {
        assert_eq!(
            b.place(1, w.clone(), Some(VIEW), &NOW),
            Step::Wait(Some(Why::NeverBuilt))
        );
        let s = b.start().expect("it waits");
        assert!(s.work == Work::Build { again: false } && b.building());
        b.done(0.0);
        assert!(!b.busy());
    }

    #[test]
    fn the_same_object_is_what_it_is_drawn_from() {
        let a = thing(1, json!({}));
        // Its open state, growth, wear, quality and worth are not what it is drawn from.
        let open = thing(
            1,
            json!({ "open": true, "growth": 2, "wear": 0.5, "quality": 2, "sellValue": 5 }),
        );
        assert!(same_object(&a, &open));
        for more in [
            json!({ "id": 2 }),
            json!({ "def": "stove" }),
            json!({ "x": 5 }),
            json!({ "z": 5 }),
            json!({ "rot": 1 }),
            json!({ "turn": 30 }),
            json!({ "offset": [10, 0] }),
            json!({ "size": [120, 60] }),
            json!({ "tall": 10 }),
            json!({ "lift": 0.75 }),
            json!({ "w": 2 }),
            json!({ "d": 2 }),
            json!({ "colors": { "body": "#FF0000" } }),
        ] {
            assert!(!same_object(&a, &thing(1, more.clone())), "{more}");
        }
        let red = json!({ "colors": { "body": "#FF0000" }, "offset": [10, 0] });
        assert!(same_object(&thing(1, red.clone()), &thing(1, red)));
    }

    #[test]
    fn a_door_opening_is_patched_without_a_build() {
        let (fridge, stove) = (thing(1, json!({})), thing(2, json!({ "def": "stove" })));
        let w = world(vec![fridge.clone(), stove.clone()]);
        let mut b = Builds::default();
        built(&mut b, &w);
        // The fridge opens: a new placement in a new list, the stove the same allocation.
        let open = thing(1, json!({ "open": true }));
        let next = Seen {
            objects: Rc::new(vec![open.clone(), stove]),
            ..w.clone()
        };
        assert_eq!(
            b.place(2, next.clone(), Some(VIEW), &NOW),
            Step::Patch(vec![open])
        );
        assert!(!b.busy() && b.start().is_none());
        // The same world again: nothing to patch. An equal placement in a new allocation is named (its clip follows).
        assert_eq!(
            b.place(3, next.clone(), Some(VIEW), &NOW),
            Step::Patch(vec![])
        );
        let again = thing(1, json!({ "open": true }));
        let third = Seen {
            objects: Rc::new(vec![again.clone(), next.objects[1].clone()]),
            ..next
        };
        assert_eq!(
            b.place(4, third, Some(VIEW), &NOW),
            Step::Patch(vec![again])
        );
        assert_eq!(
            b.counts,
            Counts {
                patched: 3,
                built: 1,
                ..Counts::default()
            }
        );
    }

    #[test]
    fn what_keeps_a_world_from_being_patched() {
        let w = world(vec![thing(1, json!({}))]);
        let mut b = Builds::default();
        assert_eq!(
            b.unpatchable(&w, Some(&VIEW), &NOW, true),
            Some(Why::NeverBuilt)
        );
        built(&mut b, &w);
        let why = |b: &Builds<u32>, w: &Seen, view: Option<&ViewRect>, now: &Now| {
            b.unpatchable(w, view, now, true).map(|w| w.to_string())
        };
        let is = |w: Seen| why(&b, &w, Some(&VIEW), &NOW);
        assert_eq!(is(w.clone()), None);
        assert_eq!(
            why(&b, &w, Some(&VIEW), &Now { town: true, ..NOW }).as_deref(),
            Some("town")
        );
        assert_eq!(
            why(&b, &w, Some(&VIEW), &Now { storey: 1.0, ..NOW }).as_deref(),
            Some("storey 1 built 0")
        );
        assert_eq!(why(&b, &w, None, &NOW).as_deref(), Some("view"));
        assert_eq!(
            why(&b, &w, Some(&ViewRect { x: 9.0, ..VIEW }), &NOW).as_deref(),
            Some("view")
        );
        assert_eq!(
            why(&b, &w, Some(&VIEW), &Now { flats: "12", ..NOW }).as_deref(),
            Some("flats")
        );
        assert_eq!(
            is(Seen {
                width: 65.0,
                ..w.clone()
            })
            .as_deref(),
            Some("size")
        );
        assert_eq!(
            is(Seen {
                storeys: None,
                ..w.clone()
            })
            .as_deref(),
            Some("size")
        );
        assert_eq!(
            is(Seen {
                basement: Some(2.0),
                ..w.clone()
            })
            .as_deref(),
            Some("storeys")
        );
        assert_eq!(
            is(Seen {
                lot_version: 8.0,
                ..w.clone()
            })
            .as_deref(),
            Some("lot")
        );
        // No garages and an empty list of them differ; no porches and an empty list do not.
        assert_eq!(
            is(Seen {
                garages: Some(Rc::new(vec![])),
                ..w.clone()
            })
            .as_deref(),
            Some("garages")
        );
        assert_eq!(
            is(Seen {
                porches: Some(Rc::new(vec![])),
                ..w.clone()
            }),
            None
        );
        let porch =
            serde_json::from_value(json!({ "plot": 0, "axis": "h", "x": 1, "z": 2, "out": 1 }))
                .expect("a porch");
        assert_eq!(
            is(Seen {
                porches: Some(Rc::new(vec![porch])),
                ..w.clone()
            })
            .as_deref(),
            Some("porches")
        );
        assert_eq!(is(world(vec![])).as_deref(), Some("object count"));
        let moved = Seen {
            objects: Rc::new(vec![thing(1, json!({ "x": 9 }))]),
            ..w.clone()
        };
        assert_eq!(is(moved).as_deref(), Some("object 1 fridge"));
        // The residents: one more, another one, another look. Left out when asked without them.
        let sims = |s: Vec<SimInfo>| Seen {
            sims: Rc::new(s),
            ..w.clone()
        };
        assert_eq!(
            is(sims(vec![sim(0, "Ada", 1)])).as_deref(),
            Some("sim count")
        );
        assert_eq!(
            is(sims(vec![sim(0, "Ada", 1), sim(1, "Bea", 2)])).as_deref(),
            Some("sim 1")
        );
        let look = sims(vec![sim(0, "Ada", 1), sim(1, "Ben", 3)]);
        assert_eq!(is(look.clone()).as_deref(), Some("sim look 1"));
        assert_eq!(b.unpatchable(&look, Some(&VIEW), &NOW, false), None);
        // The same residents in a new list: patched.
        assert_eq!(is(sims(vec![sim(0, "Ada", 1), sim(1, "Ben", 2)])), None);
    }

    #[test]
    fn only_the_residents_differ_they_are_built_again() {
        let w = world(vec![thing(1, json!({}))]);
        let mut b = Builds::default();
        built(&mut b, &w);
        let open = thing(1, json!({ "open": true }));
        let grown = Seen {
            sims: Rc::new(vec![sim(0, "Ada", 1), sim(1, "Ben", 9)]),
            objects: Rc::new(vec![open.clone()]),
            ..w.clone()
        };
        let wait = |why| Step::Wait(Some(why));
        assert_eq!(
            b.place(2, grown.clone(), Some(VIEW), &NOW),
            wait(Why::SimLook(1.0))
        );
        let s = b.start().expect("it waits");
        // (The things that changed are patched with it; the view and the lot's layer stay.)
        assert_eq!((s.world, s.work), (2, Work::Sims(vec![open])));
        // While it runs nothing is patched ("building"); a world that differs from the running one by nothing is
        // patched when its turn comes, not built.
        assert_eq!(
            b.place(3, grown.clone(), Some(VIEW), &NOW),
            wait(Why::Building)
        );
        assert!(b.start().is_none());
        b.done(0.0);
        assert_eq!(
            b.start().map(|s| (s.world, s.work)),
            Some((3, Work::Patch(vec![])))
        );
        assert!(!b.busy());
        let counts = Counts {
            sims: 1,
            built: 1,
            patched: 1,
            ..Counts::default()
        };
        assert_eq!(b.counts, counts);
        // Only the newest waits; what else differs is part of its build.
        let other = Seen {
            lot_version: 8.0,
            ..grown.clone()
        };
        assert_eq!(b.place(4, other.clone(), Some(VIEW), &NOW), wait(Why::Lot));
        let third = Seen {
            sims: Rc::new(vec![sim(0, "Ada", 1)]),
            ..other
        };
        assert_eq!(b.place(5, third, Some(VIEW), &NOW), wait(Why::Lot));
        let build = Work::Build { again: false };
        assert_eq!(b.start().map(|s| (s.world, s.work)), Some((5, build)));
    }

    #[test]
    fn a_door_opened_behind_a_build_is_patched_when_its_turn_comes() {
        let w = world(vec![thing(1, json!({}))]);
        let mut b = Builds::default();
        built(&mut b, &w);
        // Another lot comes into view; while it is built a door opens there.
        let there = ViewRect { x: 40.0, ..VIEW };
        b.place(2, w.clone(), Some(there.clone()), &NOW);
        assert_eq!(
            b.start().map(|s| s.work),
            Some(Work::Build { again: false })
        );
        let open = thing(1, json!({ "open": true }));
        let next = Seen {
            objects: Rc::new(vec![open.clone()]),
            ..w.clone()
        };
        let waits = b.place(3, next, Some(there.clone()), &NOW);
        assert_eq!(waits, Step::Wait(Some(Why::Building)));
        b.done(0.0);
        let s = b.start().expect("it waits");
        assert_eq!(
            (s.world, s.work, s.view),
            (3, Work::Patch(vec![open]), Some(there))
        );
        assert!(!b.busy());
        let counts = Counts {
            built: 2,
            patched: 1,
            ..Counts::default()
        };
        assert_eq!(b.counts, counts);
    }

    #[test]
    fn roads_bridged_and_a_build_asked_for_are_built() {
        let road = |bridges: Value| {
            let mut r = json!({ "points": [[0, 0], [10, 0]], "width": 6, "ends": ["out", "dead"] });
            if !bridges.is_null() {
                r["bridges"] = bridges;
            }
            r
        };
        let meta = |roads: Value| -> Option<Rc<WorldMeta>> {
            Some(Rc::new(
                serde_json::from_value(json!({ "roads": roads })).expect("a meta"),
            ))
        };
        let w = Seen {
            meta: meta(json!([road(Value::Null)])),
            ..world(vec![thing(1, json!({}))])
        };
        let mut b = Builds::default();
        built(&mut b, &w);
        // The same roads in a new meta (no decks and an empty list of them are the same): patched.
        let same = Seen {
            meta: meta(json!([road(json!([]))])),
            ..w.clone()
        };
        assert_eq!(b.place(2, same, Some(VIEW), &NOW), Step::Patch(vec![]));
        // A road bridged: built, though nothing else differs.
        let bridged = Seen {
            meta: meta(json!([road(json!([[2, 5]]))])),
            ..w.clone()
        };
        assert_eq!(
            b.place(3, bridged.clone(), Some(VIEW), &NOW),
            Step::Wait(None)
        );
        b.start();
        b.done(0.0);
        assert_eq!(
            b.place(4, bridged.clone(), Some(VIEW), &NOW),
            Step::Patch(vec![])
        );
        // A build asked for (a setting): the next world, once.
        b.rebuild_next = true;
        assert_eq!(
            b.place(5, bridged.clone(), Some(VIEW), &NOW),
            Step::Wait(None)
        );
        b.start();
        b.done(0.0);
        assert_eq!(b.place(6, bridged, Some(VIEW), &NOW), Step::Patch(vec![]));
    }

    #[test]
    fn a_roaming_build_is_given_up_for_a_newer_lot() {
        let w = world(vec![thing(1, json!({}))]);
        let mut b = Builds::default();
        built(&mut b, &w);
        let there = ViewRect { x: 40.0, ..VIEW };
        assert_eq!(
            b.place(2, w.clone(), Some(there.clone()), &NOW),
            Step::Wait(Some(Why::View))
        );
        assert_eq!(b.start().map(|s| s.world), Some(2));
        assert_eq!(b.view(), Some(&there));
        // Nothing newer: it runs on. A newer world for the same lot: it runs on too.
        assert!(!b.superseded(ROAM_SLICE_MS));
        b.place(3, w.clone(), Some(there.clone()), &NOW);
        assert!(!b.superseded(ROAM_SLICE_MS));
        // The camera settled on another lot: given up, but only a build in the roaming slice is.
        b.place(4, w.clone(), Some(VIEW), &NOW);
        assert!(!b.superseded(8.0) && !b.superseded(40.0));
        assert!(b.superseded(ROAM_SLICE_MS));
        b.give_up();
        // What is on screen is still the first lot, whole: the camera back on it, its world is patched, not built.
        let s = b.start().expect("the newer waits");
        assert_eq!((s.world, s.work), (4, Work::Patch(vec![])));
        assert_eq!(b.view(), Some(&VIEW));
        // The next build is told one was given up before it.
        b.place(5, w.clone(), Some(there.clone()), &NOW);
        let s = b.start().expect("it waits");
        assert_eq!((s.world, s.work), (5, Work::Build { again: true }));
        b.done(0.0);
        let counts = Counts {
            built: 2,
            superseded: 1,
            patched: 1,
            ..Counts::default()
        };
        assert_eq!(b.counts, counts);
        // A build that failed leaves the world and the view on screen as they were.
        let newer = Seen {
            lot_version: 9.0,
            ..w.clone()
        };
        b.place(6, newer, Some(VIEW), &NOW);
        assert_eq!(
            b.start().map(|s| s.work),
            Some(Work::Build { again: false })
        );
        b.failed();
        assert_eq!(b.built().map(|s| s.lot_version), Some(7.0));
        assert_eq!(b.view(), Some(&there));
        assert!(!b.busy());
    }

    #[test]
    fn object_patch_adoption_clears_pending_build_and_advances_seen() {
        let fridge = thing(1, json!({}));
        let w = world(vec![fridge.clone()]);
        let mut b = Builds::default();
        built(&mut b, &w);
        // Buying or moving objects waits for ObjectCount / Object; adopting it clears pending work.
        let bought = world(vec![fridge.clone(), thing(2, json!({ "def": "stove" }))]);
        assert_eq!(
            b.place(2, bought.clone(), Some(VIEW), &NOW),
            Step::Wait(Some(Why::ObjectCount))
        );
        assert!(b.sims_unchanged(&bought));
        b.finish_object_patch(bought.clone());
        assert!(!b.busy());
        assert_eq!(b.built().map(|s| s.objects.len()), Some(2));
        assert!(b.start().is_none());
        assert_eq!(b.counts.patched, 1);
    }
}
