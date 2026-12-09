//! Flats: a port of web/src/game/flats.ts (G-05). A building of several homes on one lot, each a plot of its own on
//! one storey: a walk-up of 2 or 3 storeys round a stair hall (`flats:<seed>:<storeys>:<wide>[:p]`), the flats over a
//! named place (`over:<place>:<seed>:<storeys>`) and the real storeys above an office or a hall
//! (`floors:<place>:<seed>:<storeys>:<use>`). Each id is seeded: the same id always gives the same building.
//!
//! Everything is in plot coordinates (its street at z = 0) on the ground's rows, as a house layout is. The TS keeps
//! what it made in module maps (`buildings`, `plans`, `withFloors`, and `flatBases` per config and content); here
//! they are `FlatsCache`, kept with the `Templates` they were made from.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::town_types::HouseTemplate;

use client_base::content_types_a::Layer;
use client_base::js;
use client_base::noise::mulberry32;
use client_base::protocol_town::{BuildingUse, LotLook, RoofShape};
use serde::{Deserialize, Serialize};

use crate::housegen::{
    self, Blind, Edge, FlatBases, FlatFrame, FlatPlan, FloorPlan, Rng, StairHallSpec, Tile,
    beside_tiles, generate_flat, place_floor, shuffle, stair_hall, thing_size, thing_tiles,
    unit_edges, walked, wall_runs,
};
use crate::housegen_types::{Furnishing, HouseGenConfig, ObjectInfoMap, residents_key};
use crate::surfaces::front_tile;
use crate::town_types::{
    Axis, Dims, Door, Placement, PlannedRoom, PublicKind, PublicTemplate, Rect, Templates, Wall,
};

/// A thing a flat keeps though it stands outside it (`unit`: the flat's index in `FlatsTemplate.units`): its letterbox
/// by the street door.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptPlacement {
    #[serde(flatten)]
    pub p: Placement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<f64>,
}

/// A flat's layout in its building (plot coordinates on the ground's rows): its front door first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatLayout {
    pub class: String,
    pub description: String,
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
    pub objects: Vec<Placement>,
    pub rooms: Vec<PlannedRoom>,
}

/// A flat: on `storey`, its rectangle `rect`, `door` the hall's tile before its front door and `inside` the middle of
/// the tile behind it, its bedrooms and its layout, furnished for who lives there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatUnit {
    pub storey: f64,
    pub rect: Rect,
    pub door: [f64; 2],
    pub inside: [f64; 2],
    pub bedrooms: f64,
    pub layout: FlatLayout,
}

/// A parking bay in the front strip, a flat's (`unit`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bay {
    pub rect: Rect,
    pub unit: f64,
}

/// A building of flats on its lot, or the flats over a named place (see the TS's `FlatsTemplate`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatsTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub lot: Dims,
    pub storeys: f64,
    #[serde(rename = "box")]
    pub bx: Rect,
    pub hall: Rect,
    pub front: Door,
    pub entry: [f64; 2],
    pub shell: Vec<FloorPlan>,
    pub units: Vec<FlatUnit>,
    pub bays: Vec<Bay>,
    pub outside: Vec<KeptPlacement>,
    pub paths: Vec<Rect>,
    pub look: LotLook,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<PublicTemplate>,
}

/// A named place with real storeys above its ground floor: its layout as `ground` (the stairs added), and each
/// storey above (`floors[0]` is storey 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceFloors {
    pub id: String,
    pub place: String,
    pub storeys: f64,
    pub ground: PublicTemplate,
    pub floors: Vec<FloorPlan>,
}

/// A flats building as a slot takes it: its template id, its name, its lot's size and its look.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatsSlot {
    pub template: String,
    pub name: String,
    pub w: f64,
    pub d: f64,
    pub dress: LotLook,
}

fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
    Rect {
        x,
        z,
        w,
        d,
        look: None,
    }
}

fn hrect(r: &Rect) -> housegen::Rect {
    housegen::Rect::new(r.x, r.z, r.w, r.d)
}

/// A plot's coordinates onto the town (`town.ts` `turner`): turned to face `facing` (0 north, 1 west, 2 south, 3
/// east), its corner at (`x`, `z`), `width` × `depth` before turning.
#[derive(Clone, Copy, Debug)]
pub struct Turner {
    pub x: f64,
    pub z: f64,
    pub width: f64,
    pub depth: f64,
    pub facing: u8,
}

/// `town.ts` `turner` (G-06 re-exports it from `town.rs`).
pub fn turner(x: f64, z: f64, width: f64, depth: f64, facing: u8) -> Turner {
    Turner {
        x,
        z,
        width,
        depth,
        facing,
    }
}

impl Turner {
    pub fn point(&self, [px, pz]: [f64; 2]) -> [f64; 2] {
        let Turner {
            x, z, width, depth, ..
        } = *self;
        match self.facing {
            0 => [x + px, z + pz],
            1 => [x + pz, z + width - px],
            2 => [x + width - px, z + depth - pz],
            _ => [x + depth - pz, z + px],
        }
    }
    pub fn rect(&self, rc: &Rect) -> Rect {
        let [ax, az] = self.point([rc.x, rc.z]);
        let [bx, bz] = self.point([rc.x + rc.w, rc.z + rc.d]);
        // (Rounded: a driveway's 9.4 m stays 9.4 m turned round.)
        let r = |v: f64| js::round(v * 1e6) / 1e6;
        rect(
            r(ax.min(bx)),
            r(az.min(bz)),
            r((bx - ax).abs()),
            r((bz - az).abs()),
        )
    }
    /// `lift`: rows to the storey.
    pub fn wall(&self, &[x0, z0, x1, z1]: &Wall, lift: f64) -> Wall {
        let (a, b) = (self.point([x0, z0]), self.point([x1, z1]));
        [a[0], a[1] + lift, b[0], b[1] + lift]
    }
    /// Doors and windows sit on tile edges; turning the plot moves an edge's start corner (and turns its axis a quarter).
    pub fn edge(&self, d: &Door, lift: f64) -> Door {
        let [ax, az] = self.point([d.x, d.z]);
        let [bx, bz] = self.point(if d.axis == Axis::X {
            [d.x + 1.0, d.z]
        } else {
            [d.x, d.z + 1.0]
        });
        if az == bz {
            Door {
                x: ax.min(bx),
                z: az + lift,
                axis: Axis::X,
            }
        } else {
            Door {
                x: ax,
                z: az.min(bz) + lift,
                axis: Axis::Z,
            }
        }
    }
    pub fn place(
        &self,
        o: &Placement,
        footprint: &dyn Fn(&str) -> [f64; 2],
        lift: f64,
    ) -> Placement {
        let [fw, fd] = footprint(&o.def);
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        let at = self.rect(&rect(o.x, o.z, w, d));
        // Turned with the plot, a thing set off its tile's middle stands off the other way.
        let off = o.offset.map(|[a, b]| match self.facing {
            0 => [a, b],
            1 => [b, -a],
            2 => [-a, -b],
            _ => [-b, a],
        });
        Placement {
            def: o.def.clone(),
            x: at.x,
            z: at.z + lift,
            rot: (o.rot + self.facing as f64) % 4.0,
            turn: o.turn.filter(|&t| t != 0.0),
            offset: off,
            plot: None,
        }
    }
}

/// The id of a building of flats (see the module's note).
pub fn flats_id(seed: f64, storeys: f64, wide: bool, bays: bool) -> String {
    format!(
        "flats:{}:{}:{}{}",
        js::to_uint32(seed),
        js::number_to_string(storeys),
        wide as u8,
        if bays { ":p" } else { "" }
    )
}

/// The id of the flats over a named place of layout `place`.
pub fn over_id(place: &str, seed: f64, storeys: f64) -> String {
    format!(
        "over:{place}:{}:{}",
        js::to_uint32(seed),
        js::number_to_string(storeys)
    )
}

/// The id of a named place of layout `place` with real storeys above it furnished as a `use`'s.
pub fn floors_id(place: &str, seed: f64, storeys: f64, use_: &str) -> String {
    format!(
        "floors:{place}:{}:{}:{use_}",
        js::to_uint32(seed),
        js::number_to_string(storeys)
    )
}

/// The place layout an `over:` or `floors:` id is built on (None: neither).
pub fn place_of_id(id: &str) -> Option<&str> {
    if id.starts_with("over:") || id.starts_with("floors:") {
        id.split(':').nth(1)
    } else {
        None
    }
}

/// `Number(part) || 1`.
fn number_or_one(part: Option<&str>) -> f64 {
    let n = part.map_or(f64::NAN, js::to_number);
    if n == 0.0 || n.is_nan() { 1.0 } else { n }
}

/// The storeys of a building of flats, the flats over a place or a place with floors above it, by its id (1: none).
pub fn storeys_of_id(id: &str) -> f64 {
    let parts: Vec<&str> = id.split(':').collect();
    match parts[0] {
        "flats" => number_or_one(parts.get(2).copied()),
        "over" | "floors" => number_or_one(parts.get(3).copied()),
        _ => 1.0,
    }
}

/// How many flats a building of flats or the flats over a place have, by its id (0: neither).
pub fn flats_in_id(id: &str) -> f64 {
    let parts: Vec<&str> = id.split(':').collect();
    match parts[0] {
        "flats" => storeys_of_id(id) * if parts.get(3) == Some(&"1") { 2.0 } else { 1.0 },
        "over" => storeys_of_id(id) - 1.0,
        _ => 0.0,
    }
}

/// What the flats of a building are called: `Flat 3, Mill Court`.
pub fn flat_name(building: &str, unit: usize) -> String {
    format!("Flat {}, {building}", unit + 1)
}

/// Where a building of flats goes: the town's centre or the rest of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatsZone {
    Centre,
    Town,
}

/// A building of flats for a lot in `zone`, drawn from `rand`: in the centre mostly three storeys with a flat each
/// side of the hall and no bays, elsewhere mostly two, some narrow, half with bays. None if the content has no flats.
pub fn flats_for(t: &Templates, zone: FlatsZone, rand: &mut Rng) -> Option<FlatsSlot> {
    let centre = zone == FlatsZone::Centre;
    let storeys = if rand() < if centre { 0.75 } else { 0.3 } {
        3.0
    } else {
        2.0
    };
    let wide = rand() < if centre { 0.85 } else { 0.65 };
    let bays = rand() < if centre { 0.2 } else { 0.5 };
    let id = flats_id(
        js::to_uint32(rand() * 2147483648.0) as f64,
        storeys,
        wide,
        bays,
    );
    let b = flats_template(t, &id, &[])?;
    Some(FlatsSlot {
        template: id,
        name: b.name,
        w: b.lot.width,
        d: b.lot.depth,
        dress: b.look,
    })
}

/// The flats over a named place of layout `place`, `storeys` high in all, drawn from `rand`: its id, or None where
/// none fit.
pub fn flats_over_for(t: &Templates, place: &str, storeys: f64, rand: &mut Rng) -> Option<String> {
    let id = over_id(place, js::to_uint32(rand() * 2147483648.0) as f64, storeys);
    flats_template(t, &id, &[]).map(|_| id)
}

/// A named place of layout `place` with real storeys above it, `storeys` high in all, furnished as a `use`'s, drawn
/// from `rand`: its id, or None where none fit.
pub fn floors_for(
    t: &Templates,
    place: &str,
    use_: &str,
    storeys: f64,
    rand: &mut Rng,
) -> Option<String> {
    let id = floors_id(
        place,
        js::to_uint32(rand() * 2147483648.0) as f64,
        storeys,
        use_,
    );
    place_floors(t, &id).map(|_| id)
}

/// The buildings, the flats' plans and the places with floors made so far, each kept till this many more have been
/// asked for (the least lately asked for dropped first: one asked for again is made again, the same).
const KEEP_BUILDINGS: usize = 1024;
const KEEP_PLANS: usize = 4096;

/// A map that keeps the `most` latest asked for (`kept` in the TS).
struct Lru<V> {
    map: HashMap<String, (V, u64)>,
    clock: u64,
    most: usize,
}

impl<V: Clone> Lru<V> {
    fn new(most: usize) -> Self {
        Lru {
            map: HashMap::new(),
            clock: 0,
            most,
        }
    }
    /// The value for `key` (`make` makes it if there is none), kept as the latest asked for.
    fn kept(&mut self, key: String, make: impl FnOnce() -> V) -> V {
        self.clock += 1;
        if let Some(e) = self.map.get_mut(&key) {
            e.1 = self.clock;
            return e.0.clone();
        }
        let v = make();
        self.map.insert(key, (v.clone(), self.clock));
        if self.map.len() > self.most {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
                .unwrap();
            self.map.remove(&oldest);
        }
        v
    }
}

/// What the flats made so far keep (see the module's note).
struct Caches {
    bases: FlatBases,
    buildings: Lru<Option<FlatsTemplate>>,
    plans: Lru<Option<FlatPlan>>,
    floors: Lru<Option<PlaceFloors>>,
    /// `town.ts`'s generated houses (`houseTemplate`), by id and residents.
    houses: Lru<Option<Arc<HouseTemplate>>>,
}

/// The flats a `Templates` has made (its `flats` field): a clone starts with none, as it may be changed.
pub struct FlatsCache(Arc<Mutex<Caches>>);

impl Default for FlatsCache {
    fn default() -> Self {
        FlatsCache(Arc::new(Mutex::new(Caches {
            bases: FlatBases::default(),
            buildings: Lru::new(KEEP_BUILDINGS),
            plans: Lru::new(KEEP_PLANS),
            floors: Lru::new(KEEP_BUILDINGS),
            houses: Lru::new(KEEP_HOUSES),
        })))
    }
}

/// The generated houses kept (`town.ts` `KEEP_HOUSES`): a whole world twice over (empty and lived in).
const KEEP_HOUSES: usize = 2048;

impl FlatsCache {
    /// `town.ts` `houseTemplate`'s cache: the house `key` names, made by `make` if it isn't kept.
    pub fn kept_house(
        &self,
        key: String,
        make: impl FnOnce() -> Option<Arc<HouseTemplate>>,
    ) -> Option<Arc<HouseTemplate>> {
        {
            let mut c = self.0.lock().unwrap();
            if c.houses.map.contains_key(&key) {
                return c.houses.kept(key, || unreachable!("kept"));
            }
        }
        // (Made without the lock held: making a house may ask for flats.)
        let h = make();
        self.0.lock().unwrap().houses.kept(key, || h)
    }
}

impl Clone for FlatsCache {
    fn clone(&self) -> Self {
        FlatsCache::default()
    }
}

impl std::fmt::Debug for FlatsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FlatsCache")
    }
}

/// A building of flats (`flats:`) or the flats over a place (`over:`) by its id, each flat furnished for
/// `residents[i]` (None: nobody lives there yet, furnished as for sale; `Shell`: a shell); the layout is the same for
/// anyone. None if the id makes none.
pub fn flats_template(
    t: &Templates,
    id: &str,
    residents: &[Option<Furnishing>],
) -> Option<FlatsTemplate> {
    let at = format!(
        "{id}#{}",
        residents
            .iter()
            .map(|r| residents_key(r.as_ref()))
            .collect::<Vec<_>>()
            .join("/")
    );
    let mut c = t.flats.0.lock().unwrap();
    let c = &mut *c;
    let (buildings, made) = (&mut c.buildings, (&mut c.bases, &mut c.plans));
    buildings.kept(at, || {
        let parts: Vec<&str> = id.split(':').collect();
        let num = |i: usize| parts.get(i).map_or(f64::NAN, |p| js::to_number(p));
        let mut b = match parts[0] {
            "flats" => flats_building(
                t,
                made,
                num(1),
                num(2),
                parts.get(3) == Some(&"1"),
                parts.get(4) == Some(&"p"),
                residents,
            ),
            "over" => flats_over(
                t,
                made,
                parts.get(1).copied().unwrap_or(""),
                num(2),
                num(3),
                residents,
            ),
            _ => None,
        };
        if let Some(b) = b.as_mut() {
            b.id = id.to_string();
        }
        b
    })
}

/// A named place with real storeys above it (`floors:`) by its id; None if the id makes none.
pub fn place_floors(t: &Templates, id: &str) -> Option<PlaceFloors> {
    let mut c = t.flats.0.lock().unwrap();
    c.floors.kept(id.to_string(), || {
        let parts: Vec<&str> = id.split(':').collect();
        if parts[0] != "floors" {
            return None;
        }
        let num = |i: usize| parts.get(i).map_or(f64::NAN, |p| js::to_number(p));
        floors_above(
            t,
            id,
            parts.get(1).copied().unwrap_or(""),
            num(2),
            num(3),
            parts.get(4).copied().unwrap_or("office"),
        )
    })
}

type Made<'a> = (&'a mut FlatBases, &'a mut Lru<Option<FlatPlan>>);

/// A flat's plan in `frame` (kept: the same seed, frame and furnishing give the same flat).
fn flat_plan(
    t: &Templates,
    made: &mut Made,
    frame: &FlatFrame,
    seed: f64,
    residents: Option<&Furnishing>,
) -> Option<FlatPlan> {
    let at = format!(
        "{}:{:?}#{}",
        js::number_to_string(seed),
        frame,
        residents_key(residents)
    );
    let (bases, plans) = made;
    plans.kept(at, || {
        generate_flat(
            t.r#gen.as_ref()?,
            t.info.as_ref()?,
            frame,
            seed,
            t.lamp_tiles.unwrap_or(10.0),
            t.window_tiles.unwrap_or(6.0),
            residents,
            bases,
        )
    })
}

/// The stairs' length (tiles): a flat's door is on the first row past a stair hall's flights, or behind it.
fn stair_len(cfg: &HouseGenConfig, info: &ObjectInfoMap) -> f64 {
    info.get(&cfg.stairs).map_or(4.0, |o| o.footprint[1])
}

/// What a thing costs, as its object's info has it (0: none given).
fn price_in(info: &ObjectInfoMap, def: &str) -> f64 {
    info.get(def).and_then(|o| o.price).unwrap_or(0.0)
}

/// A flat beside a stair hall, in its building: its rectangle `r` (the hall on its +x side if `left`, else on its -x
/// side), from `plan` laid out in its own frame, turned into the building; its front door's tile in the hall and the
/// middle of the one behind it.
fn place_flat(
    plan: &FlatPlan,
    r: &Rect,
    left: bool,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> (FlatLayout, [f64; 2], [f64; 2]) {
    // Turned as a lot onto a town: its street (the hall) to the east (3) or to the west (1).
    let turn = turner(r.x, r.z, r.d, r.w, if left { 3 } else { 1 });
    let layout = FlatLayout {
        class: plan.class.clone(),
        description: plan.description.clone(),
        walls: plan.walls.iter().map(|w| turn.wall(w, 0.0)).collect(),
        doors: plan.doors.iter().map(|d| turn.edge(d, 0.0)).collect(),
        windows: plan.windows.iter().map(|d| turn.edge(d, 0.0)).collect(),
        objects: plan
            .objects
            .iter()
            .map(|o| turn.place(o, footprint, 0.0))
            .collect(),
        rooms: plan
            .rooms
            .iter()
            .map(|p| {
                let t = turn.rect(&rect(p.x, p.z, p.w, p.d));
                PlannedRoom {
                    kind: p.kind.clone(),
                    x: t.x,
                    z: t.z,
                    w: t.w,
                    d: t.d,
                }
            })
            .collect(),
    };
    let front = &layout.doors[0];
    let (hall_x, home_x) = if left {
        (front.x, front.x - 1.0)
    } else {
        (front.x - 1.0, front.x)
    };
    let (door, inside) = ([hall_x, front.z], [home_x + 0.5, front.z + 0.5]);
    (layout, door, inside)
}

/// One side of a stair hall with a flat on it (per storey).
struct Side {
    x: f64,
    w: f64,
    left: bool,
    seed: f64,
}

/// The flats beside `hall` on `storeys` storeys (from `first` up), one each `sides` gives a storey: the same plan on
/// every storey, furnished per flat. None if a side has no plan.
#[allow(clippy::too_many_arguments)]
fn flats_beside(
    t: &Templates,
    made: &mut Made,
    hall: &Rect,
    sides: &[Side],
    storeys: f64,
    first: f64,
    residents: &[Option<Furnishing>],
) -> Option<Vec<FlatUnit>> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let footprint = |def: &str| info.get(def).map_or([1.0, 1.0], |o| o.footprint);
    let len = stair_len(cfg, info);
    // Its door on the hall's floor past the flights, in the flat's own frame.
    let frame_of = |s: &Side| FlatFrame {
        w: hall.d,
        d: s.w,
        door: if s.left {
            [len + 1.0, hall.d - 1.0]
        } else {
            [0.0, hall.d - len - 2.0]
        },
        blind: Vec::<Blind>::new(),
    };
    // A side's plan: from its seed, else (a frame some seeds lay out no flat in) the next of a few.
    let mut seeds = Vec::new();
    for s in sides {
        let seed = (0..4)
            .map(|k| js::to_uint32(s.seed + k as f64 * 2654435761.0) as f64)
            .find(|&seed| flat_plan(t, made, &frame_of(s), seed, None).is_some())?;
        seeds.push(seed);
    }
    let mut units: Vec<FlatUnit> = Vec::new();
    let mut k = first;
    while k < storeys {
        for (i, s) in sides.iter().enumerate() {
            let r = rect(s.x, hall.z, s.w, hall.d);
            let who = residents.get(units.len()).and_then(|r| r.as_ref());
            let plan = flat_plan(t, made, &frame_of(s), seeds[i], who)?;
            let (layout, door, inside) = place_flat(&plan, &r, s.left, &footprint);
            units.push(FlatUnit {
                storey: k,
                rect: r,
                door,
                inside,
                bedrooms: plan.bedrooms,
                layout,
            });
        }
        k += 1.0;
    }
    Some(units)
}

/// Each flat's letterbox outside, by the street door at (`door_x`, `front`): in a row along the front wall (from
/// `from` to `to`), facing the street with a free tile before it, the nearest to the door first, never on the path.
fn letterboxes(
    cfg: &HouseGenConfig,
    units: usize,
    door_x: f64,
    front: f64,
    from: f64,
    to: f64,
    free: &dyn Fn(f64, f64) -> bool,
) -> Vec<KeptPlacement> {
    let z = front - 1.0;
    let mut spots: Vec<f64> = Vec::new();
    let mut x = from;
    while x < to {
        if x != door_x && z >= 1.0 && free(x, z) && free(x, z - 1.0) {
            spots.push(x);
        }
        x += 1.0;
    }
    spots.sort_by(|a, b| {
        ((a - door_x).abs() - (b - door_x).abs())
            .partial_cmp(&0.0)
            .unwrap()
            .then(a.partial_cmp(b).unwrap())
    });
    let letterbox = &cfg.flats.as_ref().unwrap().letterbox;
    spots
        .into_iter()
        .take(units)
        .enumerate()
        .map(|(unit, x)| KeptPlacement {
            p: Placement {
                def: letterbox.clone(),
                x,
                z,
                rot: 2.0,
                turn: None,
                offset: None,
                plot: None,
            },
            unit: Some(unit as f64),
        })
        .collect()
}

/// Doors with the street door (on the street wall, row `front`) first.
fn front_first(doors: &[Door], front: f64) -> Vec<Door> {
    let mut d = doors.to_vec();
    d.sort_by_key(|d| !(d.axis == Axis::X && d.z == front));
    d
}

/// `between` on a `dyn` draw.
fn between(rng: &mut Rng, [lo, hi]: [f64; 2]) -> f64 {
    lo + (rng() * (hi - lo + 1.0)).floor()
}

fn pick<'a, T>(rng: &mut Rng, list: &'a [T]) -> &'a T {
    &list[(rng() * list.len() as f64).floor() as usize]
}

const WORDS: [&str; 7] = ["no", "one", "two", "three", "four", "five", "six"];

/// `words[n] ?? n` for the first `most` words.
fn word(n: usize, most: usize) -> String {
    if n < most {
        WORDS[n].to_string()
    } else {
        n.to_string()
    }
}

/// A building of flats (see the module's note), furnished per flat for `residents`.
fn flats_building(
    t: &Templates,
    mut made: Made,
    seed: f64,
    storeys: f64,
    wide: bool,
    bays: bool,
    residents: &[Option<Furnishing>],
) -> Option<FlatsTemplate> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let spec = cfg.flats.as_ref()?;
    let cls = cfg.classes.get("flat")?;
    if !(1.0..=3.0).contains(&storeys) {
        return None;
    }
    let mut m = mulberry32((js::to_int32(seed) ^ 0x2c1b3c6d) as f64);
    let rng: &mut Rng = &mut || m.next();
    let depth = between(rng, cls.depth);
    let widths: Vec<f64> = if wide {
        vec![between(rng, cls.width), between(rng, cls.width)]
    } else {
        vec![between(rng, cls.width)]
    };
    let hw = if wide { spec.hall } else { spec.narrow_hall };
    let front = if bays { spec.front_bays } else { spec.front };
    let yard = between(rng, spec.yard);
    // A narrow building's hall on the left of its flat, or on the right.
    let hall_first = !wide && rng() < 0.5;
    let bw = widths.iter().sum::<f64>() + hw;
    let bx = rect(spec.side, front, bw, depth);
    let hx = if hall_first { bx.x } else { bx.x + widths[0] };
    let hall = rect(hx, front, hw, depth);
    let lot = Dims {
        width: bw + 2.0 * spec.side,
        depth: front + depth + yard,
    };
    let side_seed = |i: f64| js::to_uint32(seed * 2.0 + i + 1.0) as f64;
    let sides = if wide {
        vec![
            Side {
                x: bx.x,
                w: widths[0],
                left: true,
                seed: side_seed(0.0),
            },
            Side {
                x: hx + hw,
                w: widths[1],
                left: false,
                seed: side_seed(1.0),
            },
        ]
    } else if hall_first {
        vec![Side {
            x: hx + hw,
            w: widths[0],
            left: false,
            seed: side_seed(0.0),
        }]
    } else {
        vec![Side {
            x: bx.x,
            w: widths[0],
            left: true,
            seed: side_seed(0.0),
        }]
    };
    // The flights: from the ground against the gable (or the left wall of a wide hall), from storey 1 beside it.
    let outer = if wide || hall_first {
        hx
    } else {
        hx + hw - 1.0
    };
    let inner = if wide {
        hx + hw - 1.0
    } else if hall_first {
        hx + 1.0
    } else {
        hx
    };
    let door_x = if wide { hx + (hw / 2.0).floor() } else { inner };
    let units = flats_beside(t, &mut made, &hall, &sides, storeys, 0.0, residents)?;
    let shell = stair_hall(
        cfg,
        info,
        &StairHallSpec {
            rect: hrect(&hall),
            storeys,
            up: [outer, inner],
            door: door_x,
            back: true,
        },
        t.lamp_tiles.unwrap_or(10.0),
    );
    // Bays for some of the flats (at most half, as many as the front has room for beside the path).
    let mut bay_rects: Vec<Bay> = Vec::new();
    if bays {
        let most = ((units.len() / 2) as f64).min(((lot.width - hw) / 3.0).floor());
        let mut starts: Vec<f64> = Vec::new();
        let mut x = hx - 3.0;
        while x >= 0.0 {
            starts.push(x);
            x -= 3.0;
        }
        let mut x = hx + hw;
        while x + 3.0 <= lot.width {
            starts.push(x);
            x += 3.0;
        }
        let mid = hx + hw / 2.0;
        starts.sort_by(|a, b| {
            ((a + 1.5 - mid).abs() - (b + 1.5 - mid).abs())
                .partial_cmp(&0.0)
                .unwrap()
                .then(a.partial_cmp(b).unwrap())
        });
        for x in starts.into_iter().take(most.max(0.0) as usize) {
            let unit = bay_rects.len() as f64;
            bay_rects.push(Bay {
                rect: rect(x, 0.0, 3.0, front),
                unit,
            });
        }
    }
    let in_bay = |x: f64, z: f64| {
        bay_rects.iter().any(|b| {
            x >= b.rect.x && x < b.rect.x + b.rect.w && z >= b.rect.z && z < b.rect.z + b.rect.d
        })
    };
    // (Off the bays, and off the posts of the porch over the street door, a tile either side of it.)
    let mut outside = letterboxes(
        cfg,
        units.len(),
        door_x,
        front,
        bx.x,
        bx.x + bx.w,
        &|x, z| !in_bay(x, z) && (x - door_x).abs() > 1.0,
    );
    if outside.len() < units.len() {
        return None;
    }
    outside.extend(
        yard_things(
            cfg,
            info,
            rng,
            &rect(bx.x, front + depth, bx.w, yard),
            door_x,
        )
        .into_iter()
        .map(|p| KeptPlacement { p, unit: None }),
    );
    let first = pick(rng, &cfg.names.first).clone();
    let name = format!("{first} {}", pick(rng, &spec.names));
    let roof = *pick(
        rng,
        &[
            RoofShape::Flat,
            RoofShape::Hip,
            RoofShape::Mansard,
            RoofShape::Gable,
        ],
    );
    let look = LotLook {
        use_: BuildingUse::Flats,
        storeys,
        roof,
        look: (rng() * 1024.0).floor(),
    };
    let parking = if bay_rects.is_empty() {
        String::new()
    } else {
        format!(
            ", with parking for {}",
            WORDS.get(bay_rects.len()).copied().unwrap_or("undefined")
        )
    };
    let description = format!(
        "A {}-storey building of {} flats round a stair hall{parking}.",
        WORDS.get(storeys as usize).copied().unwrap_or("undefined"),
        word(units.len(), WORDS.len())
    );
    let front_door = shell[0]
        .doors
        .iter()
        .find(|d| d.axis == Axis::X && d.z == front)
        .cloned()
        .expect("a street door");
    let shell: Vec<FloorPlan> = shell
        .into_iter()
        .enumerate()
        .map(|(k, s)| {
            if k == 0 {
                FloorPlan {
                    doors: front_first(&s.doors, front),
                    ..s
                }
            } else {
                s
            }
        })
        .collect();
    Some(FlatsTemplate {
        id: String::new(),
        name,
        description,
        lot,
        storeys,
        bx,
        hall,
        front: front_door,
        entry: [door_x + 0.5, front - 1.5],
        shell,
        units,
        bays: bay_rects,
        outside,
        paths: vec![rect(door_x, 0.0, 1.0, front)],
        look,
        place: None,
        ground: None,
    })
}

/// The yard's things behind a building (`yard`: from its back wall to the lot's back): each of `yardThings` facing
/// the building, a row clear along the back wall to reach them from, none in line with the back door (`door_x`).
fn yard_things(
    cfg: &HouseGenConfig,
    info: &ObjectInfoMap,
    rng: &mut Rng,
    yard: &Rect,
    door_x: f64,
) -> Vec<Placement> {
    let mut out = Vec::new();
    let mut taken: HashSet<(i64, i64)> = HashSet::new();
    for def in cfg.flats.iter().flat_map(|f| f.yard_things.iter()) {
        let Some([w, d]) = info.get(def).map(|o| o.footprint) else {
            continue;
        };
        let xs: Vec<f64> = (0..((yard.w - w + 1.0).max(0.0)) as i64)
            .map(|i| yard.x + i as f64)
            .collect();
        let xs = shuffle(rng, xs);
        let z = yard.z + 1.0;
        if z + d > yard.z + yard.d {
            continue;
        }
        let row = w as i64 + 2;
        let x = xs.into_iter().find(|&x| {
            !(door_x >= x - 1.0 && door_x <= x + w)
                && (0..row * d as i64)
                    .all(|i| !taken.contains(&((x - 1.0) as i64 + i % row, z as i64 + i / row)))
        });
        let Some(x) = x else {
            continue;
        };
        for dz in 0..d as i64 {
            for dx in 0..w as i64 {
                taken.insert((x as i64 + dx, z as i64 + dz));
            }
        }
        out.push(Placement {
            def: def.clone(),
            x,
            z,
            rot: 2.0,
            turn: None,
            offset: None,
            plot: None,
        });
    }
    out
}

// ---- over a place --------------------------------------------------------------------

fn in_rect(r: &Rect, x: f64, z: f64) -> bool {
    x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d
}

/// The box a layout's walls enclose.
fn box_of(walls: &[Wall]) -> Option<Rect> {
    if walls.is_empty() {
        return None;
    }
    let xs = walls.iter().flat_map(|w| [w[0], w[2]]);
    let zs = walls.iter().flat_map(|w| [w[1], w[3]]);
    let (x, z) = (
        xs.clone().fold(f64::INFINITY, f64::min),
        zs.clone().fold(f64::INFINITY, f64::min),
    );
    Some(rect(
        x,
        z,
        xs.fold(f64::NEG_INFINITY, f64::max) - x,
        zs.fold(f64::NEG_INFINITY, f64::max) - z,
    ))
}

/// Place layout `p` (its walls' box `bx`) with `cut` taken out of its ground floor for a stair hall (`cut` against
/// one side wall, the whole depth): what stood there gone, every wall inside it gone, a wall along its inner side, no
/// door or window on its own walls; `add` (stairs) put in, what stood where they go taken away; and what could be used
/// from the place's floor before and no longer can taken away too (with what stood on it). With the price of what the
/// place lost, or None if its front door is in the cut or floor that was reached from it no longer is.
fn cut_out(
    p: &PublicTemplate,
    bx: &Rect,
    cut: Option<&Rect>,
    add: &[Placement],
    info: &ObjectInfoMap,
    clear: &[[f64; 2]],
) -> Option<(PublicTemplate, f64)> {
    let mut walls = unit_edges(p.walls.iter().flatten());
    let mut doors: HashSet<Edge> = p.doors.iter().flatten().map(Edge::of).collect();
    let mut windows: HashSet<Edge> = p.windows.iter().flatten().map(Edge::of).collect();
    let front = p.doors.as_ref()?.first()?;
    let starts: [[f64; 2]; 2] = if front.axis == Axis::X {
        [[front.x, front.z], [front.x, front.z - 1.0]]
    } else {
        [[front.x, front.z], [front.x - 1.0, front.z]]
    };
    let layer = |o: &Placement| info.get(&o.def).and_then(|i| i.shape.layer);
    let blocks = |o: &Placement| {
        !matches!(
            layer(o),
            Some(Layer::Wall | Layer::Ceiling | Layer::Rug | Layer::Surface)
        )
    };
    let indoors = |o: &Placement| {
        thing_tiles(o, info)
            .iter()
            .all(|&(x, z)| in_rect(bx, x as f64, z as f64))
    };
    let blocked_by = |objects: &mut dyn Iterator<Item = &Placement>| -> HashSet<Tile> {
        objects
            .filter(|o| blocks(o) && indoors(o))
            .flat_map(|o| thing_tiles(o, info))
            .collect()
    };
    // What could be used from the floor before: from a tile beside it, walked to from the front door.
    let usable = |o: &Placement, seen: &HashSet<Tile>, open: &dyn Fn(Edge) -> bool| {
        let tiles = thing_tiles(o, info);
        let mine: HashSet<Tile> = tiles.iter().copied().collect();
        tiles.iter().any(|&(x, z)| {
            beside_tiles(x as f64, z as f64).iter().any(|&(nx, nz, e)| {
                let k = (nx as i32, nz as i32);
                !mine.contains(&k) && seen.contains(&k) && open(e)
            })
        })
    };
    let was = blocked_by(&mut p.objects.iter());
    let (before, used_before) = {
        let open_before = |e: Edge| !walls.contains(&e) || doors.contains(&e);
        let floor = |x: f64, z: f64| in_rect(bx, x, z) && !was.contains(&(x as i32, z as i32));
        let before = walked(&starts, &floor, &open_before);
        let used: Vec<usize> = (0..p.objects.len())
            .filter(|&i| {
                let o = &p.objects[i];
                info.get(&o.def).is_some_and(|i| i.used)
                    && blocks(o)
                    && indoors(o)
                    && usable(o, &before, &open_before)
            })
            .collect();
        (before, used)
    };
    if let Some(cut) = cut {
        let within = |e: Edge| {
            let (x, z) = (e.xf(), e.zf());
            if e.h {
                x >= cut.x && x < cut.x + cut.w && z > cut.z && z < cut.z + cut.d
            } else {
                z >= cut.z && z < cut.z + cut.d && x > cut.x && x < cut.x + cut.w
            }
        };
        let rim = |e: Edge| {
            let (x, z) = (e.xf(), e.zf());
            if e.h {
                x >= cut.x && x < cut.x + cut.w && (z == cut.z || z == cut.z + cut.d)
            } else {
                z >= cut.z && z < cut.z + cut.d && (x == cut.x || x == cut.x + cut.w)
            }
        };
        let fe = Edge::of(front);
        if within(fe) || rim(fe) {
            return None;
        }
        walls.retain(|&e| !within(e));
        doors.retain(|&e| !(within(e) || rim(e)));
        windows.retain(|&e| !(within(e) || rim(e)));
        let side = if cut.x == bx.x { cut.x + cut.w } else { cut.x };
        let mut z = cut.z;
        while z < cut.z + cut.d {
            walls.insert(Edge::v(side, z));
            z += 1.0;
        }
    }
    // What stood in the cut, where the stairs go or on `clear` goes, and what was used from there.
    let added: HashSet<Tile> = add
        .iter()
        .flat_map(|o| thing_tiles(o, info))
        .chain(clear.iter().map(|&[x, z]| (x as i32, z as i32)))
        .collect();
    let mut gone: Vec<bool> = vec![false; p.objects.len()];
    let lost_tile = |x: f64, z: f64| {
        cut.is_some_and(|c| in_rect(c, x, z)) || added.contains(&(x as i32, z as i32))
    };
    for (i, o) in p.objects.iter().enumerate() {
        let [w, d] = thing_size(&o.def, o.rot, info);
        let [fx, fz] = front_tile(o.x, o.z, w, d, o.rot);
        if thing_tiles(o, info)
            .iter()
            .any(|&(x, z)| lost_tile(x as f64, z as f64))
            || (blocks(o) && lost_tile(fx, fz))
        {
            gone[i] = true;
        }
    }
    let floor_of = |x: f64, z: f64| in_rect(bx, x, z) && !cut.is_some_and(|c| in_rect(c, x, z));
    let blocked: HashSet<Tile> = added
        .iter()
        .copied()
        .chain(blocked_by(
            &mut p
                .objects
                .iter()
                .enumerate()
                .filter(|(i, _)| !gone[*i])
                .map(|(_, o)| o),
        ))
        .collect();
    let open = |e: Edge| !walls.contains(&e) || doors.contains(&e);
    let after = walked(
        &starts,
        &|x, z| floor_of(x, z) && !blocked.contains(&(x as i32, z as i32)),
        &open,
    );
    // The floor reached before still is (but what the cut and the stairs took).
    for &k in &before {
        if !after.contains(&k) && floor_of(k.0 as f64, k.1 as f64) && !blocked.contains(&k) {
            return None;
        }
    }
    for i in used_before {
        if !gone[i] && !usable(&p.objects[i], &after, &open) {
            gone[i] = true;
        }
    }
    // And the small things that stood on what went.
    let under: HashSet<Tile> = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, o)| gone[i] && blocks(o))
        .flat_map(|(_, o)| thing_tiles(o, info))
        .collect();
    for (i, o) in p.objects.iter().enumerate() {
        if !gone[i] && layer(o) == Some(Layer::Surface) && under.contains(&(o.x as i32, o.z as i32))
        {
            gone[i] = true;
        }
    }
    let lost = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, _)| gone[i])
        .fold(0.0, |n, (_, o)| {
            n + price_in(info, &o.def)
                + if info.get(&o.def).is_some_and(|i| i.used) {
                    1000.0
                } else {
                    0.0
                }
        });
    let mut objects: Vec<Placement> = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, _)| !gone[i])
        .map(|(_, o)| o.clone())
        .collect();
    objects.extend(add.iter().cloned());
    let ground = PublicTemplate {
        walls: Some(wall_runs(&walls)),
        doors: Some(
            p.doors
                .iter()
                .flatten()
                .filter(|d| doors.contains(&Edge::of(d)))
                .cloned()
                .collect(),
        ),
        windows: Some(
            p.windows
                .iter()
                .flatten()
                .filter(|d| windows.contains(&Edge::of(d)))
                .cloned()
                .collect(),
        ),
        objects,
        ..p.clone()
    };
    Some((ground, lost))
}

/// A named place's layout by id (`houses.json` `parks` of kind `place`) and its walls' box.
fn place_layout<'a>(t: &'a Templates, place: &str) -> Option<(&'a PublicTemplate, Rect)> {
    let p = t
        .parks
        .iter()
        .find(|q| q.id == place && q.kind == Some(PublicKind::Place))?;
    let bx = box_of(p.walls.as_deref().unwrap_or(&[]))?;
    if p.upper.is_some() {
        None
    } else {
        Some((p, bx))
    }
}

/// The flats over place `place` (see the module's note): a stair hall `narrowHall` wide cut from the side of its
/// ground floor that costs it least, with a street door and a back door of its own, and a flat beside the hall on
/// every storey above, each with its letterbox in the front strip.
fn flats_over(
    t: &Templates,
    mut made: Made,
    place: &str,
    seed: f64,
    storeys: f64,
    residents: &[Option<Furnishing>],
) -> Option<FlatsTemplate> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let spec = cfg.flats.as_ref()?;
    let (p, bx) = place_layout(t, place)?;
    if !(2.0..=3.0).contains(&storeys) {
        return None;
    }
    let hw = spec.narrow_hall;
    let len = stair_len(cfg, info);
    // Too narrow for a flat and a shop, or too shallow for the stairs and a door past them.
    if bx.w - hw < 6.0 || bx.d < len + 3.0 {
        return None;
    }
    // A flat no wider than the class has them (narrower beside a deep hall): over a wide place, roof beside it.
    let across = (bx.w - hw).min(if bx.d >= 12.0 { 8.0 } else { 9.0 });
    let cuts: Vec<(bool, Rect, PublicTemplate, f64)> = [true, false]
        .into_iter()
        .filter_map(|left| {
            let hall = rect(if left { bx.x } else { bx.x + bx.w - hw }, bx.z, hw, bx.d);
            // (Nothing before its doors, nor on the path from its street door.)
            let door = if left { hall.x + hw - 1.0 } else { hall.x };
            let mut clear: Vec<[f64; 2]> = (0..bx.z as i64).map(|z| [door, z as f64]).collect();
            clear.push([door, bx.z + bx.d]);
            let (ground, lost) = cut_out(p, &bx, Some(&hall), &[], info, &clear)?;
            Some((left, hall, ground, lost))
        })
        .collect();
    if cuts.is_empty() {
        return None;
    }
    let mut m = mulberry32((js::to_int32(seed) ^ 0x5be0cd19) as f64);
    let rng: &mut Rng = &mut || m.next();
    // The cheapest; a tie by a draw (JavaScriptCore's sort asks the comparator `(right, left)` of two).
    let best = if cuts.len() == 2 {
        let d = cuts[1].3 - cuts[0].3;
        let c = if d != 0.0 {
            d
        } else if rng() < 0.5 {
            0.5
        } else {
            -0.5
        };
        if c > 0.0 { &cuts[0] } else { &cuts[1] }
    } else {
        &cuts[0]
    };
    let (left, hall, ground) = (best.0, best.1.clone(), best.2.clone());
    let outer = if left { hall.x } else { hall.x + hw - 1.0 };
    let inner = if left { hall.x + hw - 1.0 } else { hall.x };
    // The flat beside the hall (the hall on its left: it is right of it, `left` false).
    let side = Side {
        x: if left { hall.x + hw } else { hall.x - across },
        w: across,
        left: !left,
        seed: js::to_uint32(seed * 2.0 + 1.0) as f64,
    };
    let units = flats_beside(t, &mut made, &hall, &[side], storeys, 1.0, residents)?;
    let shell = stair_hall(
        cfg,
        info,
        &StairHallSpec {
            rect: hrect(&hall),
            storeys,
            up: [outer, inner],
            door: inner,
            back: true,
        },
        t.lamp_tiles.unwrap_or(10.0),
    );
    // Letterboxes on the front strip's free tiles (not on the place's things, nor before its door or under its porch).
    let taken: HashSet<Tile> = ground
        .objects
        .iter()
        .flat_map(|o| thing_tiles(o, info))
        .collect();
    let place_door = &p.doors.as_ref()?[0];
    let outside = letterboxes(cfg, units.len(), inner, bx.z, bx.x, bx.x + bx.w, &|x, z| {
        !taken.contains(&(x as i32, z as i32)) && (x - place_door.x).abs() > 1.0
    });
    if outside.len() < units.len() {
        return None;
    }
    let lot = p.lot.unwrap_or(t.plot);
    let n = units.len();
    let description = format!(
        "{} with {} flat{} over it, up a stair hall of their own.",
        p.name,
        word(n, 4),
        if n == 1 { "" } else { "s" }
    );
    let front = shell[0]
        .doors
        .iter()
        .find(|d| d.axis == Axis::X && d.z == bx.z)
        .cloned()
        .expect("a street door");
    let shell: Vec<FloorPlan> = shell
        .into_iter()
        .enumerate()
        .map(|(k, s)| {
            if k == 0 {
                FloorPlan {
                    doors: front_first(&s.doors, bx.z),
                    ..s
                }
            } else {
                s
            }
        })
        .collect();
    Some(FlatsTemplate {
        id: String::new(),
        name: p.name.clone(),
        description,
        lot: Dims {
            width: lot.width,
            depth: lot.depth,
        },
        storeys,
        bx: bx.clone(),
        hall,
        front,
        entry: [inner + 0.5, bx.z - 1.5],
        shell,
        units,
        bays: vec![],
        outside,
        paths: vec![rect(inner, 0.0, 1.0, bx.z)],
        look: LotLook {
            use_: BuildingUse::Flats,
            storeys,
            roof: RoofShape::Flat,
            look: (rng() * 1024.0).floor(),
        },
        place: Some(place.to_string()),
        ground: Some(ground),
    })
}

// ---- floors above a place ------------------------------------------------------------

/// Place `place` with real storeys above it: stairs along the side wall where they cost the ground floor least
/// (climbing away from the street from a foot at the front wall; a second flight beside them from storey 1 in a
/// building of three), a hall two tiles wide over them the whole depth on every storey above, and rooms off it
/// furnished as a `use`'s.
fn floors_above(
    t: &Templates,
    id: &str,
    place: &str,
    seed: f64,
    storeys: f64,
    use_: &str,
) -> Option<PlaceFloors> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let (p, bx) = place_layout(t, place)?;
    if !(2.0..=3.0).contains(&storeys) {
        return None;
    }
    let len = stair_len(cfg, info);
    if bx.w < 7.0 || bx.d < len + 3.0 {
        return None;
    }
    let walls = unit_edges(p.walls.iter().flatten());
    struct Choice {
        left: bool,
        inner: f64,
        flight: Placement,
        ground: PublicTemplate,
        lost: f64,
    }
    let mut options: Vec<Choice> = Vec::new();
    for left in [true, false] {
        let outer = if left { bx.x } else { bx.x + bx.w - 1.0 };
        let inner = if left { bx.x + 1.0 } else { bx.x + bx.w - 2.0 };
        // The flight from row `a` (its foot before it), climbing away from the street, in one room.
        let mut a = bx.z + 1.0;
        while a + len < bx.z + bx.d {
            let row = a;
            a += 1.0;
            if (0..len as i64).any(|i| walls.contains(&Edge::h(outer, row + i as f64))) {
                continue;
            }
            let flight = Placement {
                def: cfg.stairs.clone(),
                x: outer,
                z: row,
                rot: 2.0,
                turn: None,
                offset: None,
                plot: None,
            };
            let Some((ground, lost)) =
                cut_out(p, &bx, None, std::slice::from_ref(&flight), info, &[])
            else {
                continue;
            };
            // (Nor anything on its foot.)
            let last = ground.objects.len() - 1;
            let on_foot = ground.objects.iter().enumerate().any(|(i, o)| {
                i != last
                    && info
                        .get(&o.def)
                        .and_then(|i| i.shape.layer)
                        .is_none_or(|l| l == Layer::Floor)
                    && thing_tiles(o, info)
                        .iter()
                        .any(|&(x, z)| x as f64 == outer && z as f64 == row - 1.0)
            });
            if !on_foot {
                options.push(Choice {
                    left,
                    inner,
                    flight,
                    ground,
                    lost,
                });
            }
        }
    }
    if options.is_empty() {
        return None;
    }
    // The cheapest for the ground floor, nearest the front if no dearer.
    options.sort_by(|a, b| {
        let c = a.lost - b.lost;
        let c = if c != 0.0 { c } else { a.flight.z - b.flight.z };
        let c = if c != 0.0 {
            c
        } else {
            b.left as i32 as f64 - a.left as i32 as f64
        };
        c.partial_cmp(&0.0).unwrap()
    });
    for best in options.iter().take(4) {
        let hall = housegen::Rect::new(
            if best.left { bx.x } else { bx.x + bx.w - 2.0 },
            bx.z,
            2.0,
            bx.d,
        );
        let second = Placement {
            def: cfg.stairs.clone(),
            x: best.inner,
            z: best.flight.z,
            rot: 0.0,
            turn: None,
            offset: None,
            plot: None,
        };
        let mut floors = Vec::new();
        let mut k = 1.0;
        while k < storeys {
            let here = if k + 1.0 < storeys {
                Some(&second)
            } else {
                None
            };
            let below = if k == 1.0 { &best.flight } else { &second };
            let Some(f) = place_floor(
                cfg,
                info,
                &hrect(&bx),
                &hall,
                here,
                below,
                use_,
                js::to_uint32(seed * 7.0 + k) as f64,
                t.lamp_tiles.unwrap_or(10.0),
                t.window_tiles.unwrap_or(6.0),
            ) else {
                break;
            };
            floors.push(f);
            k += 1.0;
        }
        if floors.len() as f64 == storeys - 1.0 {
            return Some(PlaceFloors {
                id: id.to_string(),
                place: place.to_string(),
                storeys,
                ground: best.ground.clone(),
                floors,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    // web/tests/flats.test.ts: buildings of flats round a stair hall, the flats over a shop and the real storeys
    // above an office, each laid out the same whoever lives there, every flat behind its own door off the hall, a
    // shell nobody has moved into, and flats the cheapest homes.
    use super::*;
    use crate::housegen::generate_house;
    use crate::housegen::tests::{content, residents, templates};
    use crate::housegen_types::GardenSize;
    use crate::price::{FLAT_FLOOR, flat_price_parts, price_of};
    use client_base::content_types_a::Layer;

    fn inside(r: &Rect, x: f64, z: f64) -> bool {
        x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d
    }
    /// The tiles a thing stands on.
    fn tiles(o: &Placement) -> Vec<[f64; 2]> {
        let (fw, fd) = content()
            .object(&o.def)
            .and_then(|d| d.footprint)
            .unwrap_or((1.0, 1.0));
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        (0..(w * d) as i64)
            .map(|i| [o.x + (i % w as i64) as f64, o.z + (i / w as i64) as f64])
            .collect()
    }
    fn is_bed(def: &str) -> bool {
        content().object(def).and_then(|o| o.group.as_deref()) == Some("beds")
    }
    fn slots(def: &str) -> f64 {
        content().object(def).and_then(|o| o.slots).unwrap_or(1.0)
    }
    /// A flat's layout alone (walls, doors, windows, rooms).
    fn layout_of(l: &FlatLayout) -> String {
        js::stringify(&(&l.walls, &l.doors, &l.windows, &l.rooms))
    }
    fn stairs(t: &Templates) -> String {
        t.r#gen.as_ref().unwrap().stairs.clone()
    }

    #[test]
    fn ids_say_what_they_are() {
        assert_eq!(flats_id(42.0, 3.0, true, true), "flats:42:3:1:p");
        assert_eq!(flats_id(42.0, 2.0, false, false), "flats:42:2:0");
        assert_eq!(storeys_of_id("flats:42:3:1"), 3.0);
        assert_eq!(storeys_of_id(&over_id("shopSmall", 7.0, 2.0)), 2.0);
        assert_eq!(
            place_of_id(&over_id("cafeSmall", 7.0, 2.0)),
            Some("cafeSmall")
        );
        assert_eq!(
            place_of_id(&floors_id("bank", 7.0, 3.0, "office")),
            Some("bank")
        );
        assert_eq!(place_of_id("gen:small:1"), None);
        assert_eq!(storeys_of_id("gen:small:1"), 1.0);
        assert_eq!(flat_name("Mill Court", 2), "Flat 3, Mill Court");
    }

    #[test]
    fn a_lot_for_a_building_of_flats_as_a_slot_takes_it() {
        let t = templates();
        let mut m = mulberry32(5.0);
        let rand: &mut Rng = &mut || m.next();
        for zone in [FlatsZone::Centre, FlatsZone::Town] {
            for _ in 0..10 {
                let s = flats_for(&t, zone, rand).unwrap();
                let p: Vec<&str> = s.template.split(':').collect();
                assert!(
                    p[0] == "flats"
                        && p[1].bytes().all(|b| b.is_ascii_digit())
                        && ["2", "3"].contains(&p[2])
                        && ["0", "1"].contains(&p[3])
                        && (p.len() == 4 || (p.len() == 5 && p[4] == "p")),
                    "{}",
                    s.template
                );
                let b = flats_template(&t, &s.template, &[]).unwrap();
                assert_eq!([s.w, s.d], [b.lot.width, b.lot.depth]);
                assert_eq!(s.dress, b.look);
                assert_eq!(s.dress.use_, BuildingUse::Flats);
                assert_eq!(s.dress.storeys, storeys_of_id(&s.template));
                // A small house's lot or so: room for its flats, a front strip and a yard.
                assert!(
                    (11.0..=23.0).contains(&s.w) && (16.0..=23.0).contains(&s.d),
                    "{} × {}",
                    s.w,
                    s.d
                );
            }
        }
    }

    #[test]
    fn the_same_id_gives_the_same_building() {
        let t = templates();
        let a = js::stringify(&flats_template(&t, "flats:1234:3:1:p", &[]));
        // (Another furnishing, then the first again: generated, not only kept.)
        flats_template(&t, "flats:1234:3:1:p", &[residents("couple")]);
        assert_eq!(
            js::stringify(&flats_template(&t, "flats:1234:3:1:p", &[])),
            a
        );
        assert_eq!(
            js::stringify(&flats_template(&templates(), "flats:1234:3:1:p", &[])),
            a
        );
    }

    #[test]
    fn its_flats_round_the_stair_hall() {
        let t = templates();
        let cfg = t.r#gen.as_ref().unwrap();
        let spec = cfg.flats.as_ref().unwrap();
        let len = content().object(&cfg.stairs).unwrap().footprint.unwrap().1;
        for id in [
            "flats:104729:3:1",
            "flats:209458:2:1:p",
            "flats:314187:3:0",
            "flats:418916:2:0:p",
        ] {
            let b = flats_template(&t, id, &[]).unwrap();
            let parts: Vec<&str> = id.split(':').collect();
            let (storeys, wide, bays) = (js::to_number(parts[2]), parts[3] == "1", parts.len() > 4);
            assert_eq!(b.storeys, storeys);
            assert_eq!(b.shell.len() as f64, b.storeys);
            assert_eq!(
                b.units.len() as f64,
                b.storeys * if wide { 2.0 } else { 1.0 }
            );
            // The lot: the building, a metre each side, a front strip (deep enough for bays with them) and a yard.
            assert_eq!(b.lot.width, b.bx.w + 2.0 * spec.side);
            assert_eq!(b.bx.z, if bays { spec.front_bays } else { spec.front });
            assert!(b.lot.depth - b.bx.z - b.bx.d >= spec.yard[0]);
            // The hall: its street door first on the ground, stairs on every storey but the top.
            assert_eq!(b.front, b.shell[0].doors[0]);
            assert_eq!(b.front.z, b.bx.z);
            assert!(inside(&b.hall, b.front.x, b.front.z));
            for (k, s) in b.shell.iter().enumerate() {
                assert_eq!(
                    s.objects.iter().filter(|o| o.def == cfg.stairs).count(),
                    if (k as f64) + 1.0 < b.storeys { 1 } else { 0 }
                );
            }
            let sides = if wide { 2 } else { 1 };
            for (i, u) in b.units.iter().enumerate() {
                assert_eq!(u.storey, (i / sides) as f64);
                // Beside the hall, the whole depth of the building.
                assert_eq!((u.rect.z, u.rect.d), (b.hall.z, b.hall.d));
                assert!(u.rect.x + u.rect.w == b.hall.x || u.rect.x == b.hall.x + b.hall.w);
                assert!(u.rect.w >= cfg.classes.get("flat").unwrap().width[0]);
                // Its door off the hall's floor past the flights; one at home behind it.
                assert!(inside(&b.hall, u.door[0], u.door[1]));
                assert!(u.door[1] >= b.hall.z + len + 1.0);
                assert!(inside(&u.rect, u.inside[0].floor(), u.inside[1].floor()));
                assert_eq!(
                    (u.inside[0].floor() - u.door[0]).abs()
                        + (u.inside[1].floor() - u.door[1]).abs(),
                    1.0
                );
                // Everything in it inside it; a toilet in a bathroom, a sink and a stove in the kitchen.
                for o in &u.layout.objects {
                    for [x, z] in tiles(o) {
                        assert!(inside(&u.rect, x, z), "{id}: {} at {x},{z}", o.def);
                    }
                }
                let room_of = |def: &str| {
                    u.layout
                        .rooms
                        .iter()
                        .find(|r| {
                            u.layout.objects.iter().any(|o| {
                                o.def == def
                                    && o.x >= r.x
                                    && o.z >= r.z
                                    && o.x < r.x + r.w
                                    && o.z < r.z + r.d
                            })
                        })
                        .map(|r| r.kind.as_str())
                };
                let toilet = &u
                    .layout
                    .objects
                    .iter()
                    .find(|o| o.def.starts_with("toilet"))
                    .unwrap()
                    .def;
                assert_eq!(room_of(toilet), Some("bathroom"));
                assert!(u.layout.rooms.iter().any(|r| r.kind == "kitchen"));
                // No window to the hall: the wall the flat shares with it.
                let hall_side = if u.rect.x == b.hall.x + b.hall.w {
                    u.rect.x
                } else {
                    u.rect.x + u.rect.w
                };
                assert!(
                    !u.layout
                        .windows
                        .iter()
                        .any(|w| w.axis == Axis::Z && w.x == hall_side)
                );
            }
            // The same plan on every storey (furnished for nobody, the same things too).
            for i in sides..b.units.len() {
                assert_eq!(
                    js::stringify(&b.units[i].layout),
                    js::stringify(&b.units[i - sides].layout)
                );
            }
            // A letterbox each, kept by its flat, by the street door; the yard's things behind.
            let boxes: Vec<&KeptPlacement> =
                b.outside.iter().filter(|o| o.unit.is_some()).collect();
            let mut units: Vec<f64> = boxes.iter().map(|o| o.unit.unwrap()).collect();
            units.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(
                units,
                (0..b.units.len()).map(|i| i as f64).collect::<Vec<_>>()
            );
            for o in &boxes {
                assert_eq!(o.p.def, spec.letterbox);
                assert_eq!(o.p.z, b.bx.z - 1.0);
                assert_ne!(o.p.x, b.front.x);
            }
            for o in b.outside.iter().filter(|o| o.unit.is_none()) {
                assert!(o.p.z >= b.bx.z + b.bx.d);
            }
            // Bays for at most half its flats, in the front strip, clear of the path and the letterboxes.
            assert!(b.bays.len() <= b.units.len() / 2);
            if !bays {
                assert!(b.bays.is_empty());
            }
            for bay in &b.bays {
                assert!(bay.unit < b.units.len() as f64);
                assert!(bay.rect.z + bay.rect.d <= b.bx.z);
                assert!(bay.rect.x >= 0.0 && bay.rect.x + bay.rect.w <= b.lot.width);
                assert!(!inside(&bay.rect, b.front.x, b.bx.z - 1.0));
                for o in &boxes {
                    assert!(!inside(&bay.rect, o.p.x, o.p.z));
                }
            }
            assert_eq!(b.paths, vec![rect(b.front.x, 0.0, 1.0, b.bx.z)]);
        }
    }

    #[test]
    fn a_flat_is_laid_out_the_same_whoever_lives_there_and_furnished_for_them() {
        let t = templates();
        let id = "flats:523645:2:1";
        let bare = flats_template(&t, id, &[]).unwrap();
        let lived = flats_template(
            &t,
            id,
            &[
                residents("family"),
                residents("couple"),
                residents("shell"),
                None,
            ],
        )
        .unwrap();
        for (i, u) in lived.units.iter().enumerate() {
            assert_eq!(layout_of(&u.layout), layout_of(&bare.units[i].layout));
        }
        // A family's: beds for all four (two to a room if short of bedrooms), a bed for two among them.
        let beds: Vec<&Placement> = lived.units[0]
            .layout
            .objects
            .iter()
            .filter(|o| is_bed(&o.def))
            .collect();
        let places = beds.iter().fold(0.0, |n, o| n + slots(&o.def));
        assert!(places >= 4f64.min(2.0 * lived.units[0].bedrooms));
        assert!(beds.iter().any(|o| slots(&o.def) >= 2.0));
        // A shell: its fittings and lights, nothing loose.
        let shell = &lived.units[2].layout.objects;
        assert!(!shell.iter().any(|o| is_bed(&o.def)));
        assert!(shell.iter().any(|o| o.def.starts_with("toilet")));
        assert!(shell.iter().any(|o| {
            content()
                .object(&o.def)
                .and_then(|d| d.stations.as_ref())
                .is_some_and(|s| s.iter().any(|s| s == "stove"))
        }));
        let loose: Vec<&Placement> = shell
            .iter()
            .filter(|o| {
                ["sofa", "tv", "tableDining4", "fridge"].contains(&o.def.as_str())
                    || content().object(&o.def).and_then(|d| d.layer) == Some(Layer::Surface)
            })
            .collect();
        assert!(loose.is_empty(), "{loose:?}");
        assert!(shell.len() < bare.units[2].layout.objects.len());
    }

    #[test]
    fn a_house_nobody_has_moved_into_may_be_a_shell() {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
        let mut seen = 0;
        for seed in 1..=12 {
            let make = |who: Option<&Furnishing>| {
                generate_house(
                    cfg,
                    info,
                    lot,
                    t.plot.width,
                    "medium",
                    seed as f64 * 7919.0,
                    t.lamp_tiles.unwrap(),
                    t.window_tiles.unwrap(),
                    who,
                    Some(GardenSize::Roomy),
                )
            };
            let (Some(empty), Some(shell)) = (make(None), make(Some(&Furnishing::Shell))) else {
                continue;
            };
            seen += 1;
            let plan = |h: &crate::town_types::HouseTemplate| {
                js::stringify(&(
                    &h.walls,
                    &h.doors,
                    &h.windows,
                    &h.rooms,
                    h.upper.as_ref().map(|u| &u.walls),
                    h.upper.as_ref().map(|u| &u.doors),
                    h.basement.as_ref().map(|b| &b.walls),
                    &h.lot,
                ))
            };
            assert_eq!(plan(&shell), plan(&empty));
            let all: Vec<&Placement> = shell
                .objects
                .iter()
                .chain(shell.upper.iter().flat_map(|u| &u.objects))
                .chain(shell.basement.iter().flat_map(|b| &b.objects))
                .collect();
            assert!(!all.iter().any(|o| is_bed(&o.def)));
            assert!(all.iter().any(|o| o.def.starts_with("toilet")));
            // Nothing in the garden: everything indoors (within the walls' box).
            let xs = shell.walls.iter().flat_map(|w| [w[0], w[2]]);
            let zs = shell.walls.iter().flat_map(|w| [w[1], w[3]]);
            let (x0, x1) = (
                xs.clone().fold(f64::INFINITY, f64::min),
                xs.fold(f64::NEG_INFINITY, f64::max),
            );
            let (z0, z1) = (
                zs.clone().fold(f64::INFINITY, f64::min),
                zs.fold(f64::NEG_INFINITY, f64::max),
            );
            for o in &shell.objects {
                assert!(
                    o.x >= x0 && o.z >= z0 && o.x < x1 && o.z < z1,
                    "{} at {},{}",
                    o.def,
                    o.x,
                    o.z
                );
            }
        }
        assert!(seen > 8);
    }

    #[test]
    fn flats_over_a_shop_a_stair_hall_of_their_own_cut_from_its_ground_floor() {
        let t = templates();
        for place in ["shopSmall", "cafeSmall", "boutique"] {
            for storeys in [2.0, 3.0] {
                let b = flats_template(&t, &over_id(place, 77.0 + storeys, storeys), &[]).unwrap();
                assert_eq!(b.place.as_deref(), Some(place));
                let p = t.parks.iter().find(|q| q.id == place).unwrap();
                let ground = b.ground.as_ref().unwrap();
                // The place keeps its front door; nothing of it stands in the hall.
                assert_eq!(
                    ground.doors.as_ref().unwrap()[0],
                    p.doors.as_ref().unwrap()[0]
                );
                assert!(inside(&b.hall, b.front.x, b.front.z));
                assert_ne!(b.front.x, p.doors.as_ref().unwrap()[0].x);
                for o in &ground.objects {
                    for [x, z] in tiles(o) {
                        assert!(!inside(&b.hall, x, z));
                    }
                }
                // A wall between the shop and the hall, the whole depth.
                let side = if b.hall.x == b.bx.x {
                    b.hall.x + b.hall.w
                } else {
                    b.hall.x
                };
                assert!(
                    ground
                        .walls
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|&[x0, z0, x1, z1]| x0 == side
                            && x1 == side
                            && z0.min(z1) <= b.bx.z
                            && z0.max(z1) >= b.bx.z + b.bx.d)
                );
                // A flat on every storey above, none on the ground.
                assert_eq!(
                    b.units.iter().map(|u| u.storey).collect::<Vec<_>>(),
                    (1..storeys as usize).map(|k| k as f64).collect::<Vec<_>>()
                );
                for u in &b.units {
                    assert!(inside(&b.hall, u.door[0], u.door[1]));
                    assert!(inside(&b.bx, u.rect.x, u.rect.z));
                    assert!(inside(
                        &b.bx,
                        u.rect.x + u.rect.w - 1.0,
                        u.rect.z + u.rect.d - 1.0
                    ));
                }
                assert_eq!(
                    b.outside.iter().filter(|o| o.unit.is_some()).count(),
                    b.units.len()
                );
            }
        }
    }

    #[test]
    fn real_storeys_above_an_office_up_stairs_along_a_side_wall() {
        let t = templates();
        let mut m = mulberry32(3.0);
        let id = floors_for(&t, "officeSuite", "office", 3.0, &mut || m.next()).unwrap();
        let p: Vec<&str> = id.split(':').collect();
        assert!(
            p.len() == 5
                && p[0] == "floors"
                && p[1] == "officeSuite"
                && p[2].bytes().all(|b| b.is_ascii_digit())
                && p[3] == "3"
                && p[4] == "office",
            "{id}"
        );
        let f = place_floors(&t, &id).unwrap();
        let stairs = stairs(&t);
        assert_eq!(f.storeys, 3.0);
        assert_eq!(f.floors.len(), 2);
        // The ground's flight, the second on storey 1, none on the top storey.
        assert_eq!(
            f.ground.objects.iter().filter(|o| o.def == stairs).count(),
            1
        );
        assert_eq!(
            f.floors[0]
                .objects
                .iter()
                .filter(|o| o.def == stairs)
                .count(),
            1
        );
        assert_eq!(
            f.floors[1]
                .objects
                .iter()
                .filter(|o| o.def == stairs)
                .count(),
            0
        );
        for floor in &f.floors {
            let kinds: Vec<&str> = floor.rooms.iter().map(|r| r.kind.as_str()).collect();
            assert!(kinds.contains(&"hall") && kinds.contains(&"office"));
            // Desks and chairs at them; a toilet somewhere up there in all.
            assert!(floor.objects.iter().any(|o| o.def == "deskSimple"));
        }
        assert!(
            f.floors
                .iter()
                .any(|floor| floor.objects.iter().any(|o| o.def.starts_with("toilet")))
        );
        // A place with a storey of its own above (the hotel) gets none.
        assert!(place_floors(&t, &floors_id("hotel", 1.0, 2.0, "office")).is_none());
    }

    #[test]
    fn flats_are_the_cheapest_homes() {
        let t = templates();
        let c = content();
        let rates = c.economy.home_price.as_ref().unwrap();
        let price = |def: &str| c.object(def).and_then(|o| o.price).unwrap_or(0.0);
        let mut flats: Vec<f64> = Vec::new();
        for seed in 1..=6 {
            let id = flats_id(
                seed as f64 * 1009.0,
                2.0 + (seed % 2) as f64,
                seed % 3 != 0,
                false,
            );
            let b = flats_template(&t, &id, &[]).unwrap();
            for i in 0..b.units.len() {
                let parts = flat_price_parts(c, &t, &id, i).unwrap();
                assert_eq!(
                    parts.land,
                    js::round((rates.per_tile * b.lot.width * b.lot.depth) / b.units.len() as f64)
                );
                let floor = b.units[i]
                    .layout
                    .rooms
                    .iter()
                    .fold(0.0, |n, r| n + r.w * r.d);
                assert_eq!(
                    parts.house,
                    js::round(
                        FLAT_FLOOR
                            * rates.per_floor_tile
                            * floor
                            * client_base::pmath::pow(
                                floor / rates.size_ref.unwrap_or(100.0),
                                rates.size_premium.unwrap_or(0.0)
                            )
                    )
                );
                flats.push(parts.total);
            }
        }
        assert!(flat_price_parts(c, &t, "flats:1009:3:1", 99).is_none());
        // Cottages on snug lots, the cheapest houses.
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let mut cottages: Vec<f64> = Vec::new();
        let mut seed = 1;
        while cottages.len() < 12 && seed < 200 {
            let h = generate_house(
                cfg,
                info,
                *t.lot_sizes.as_ref().unwrap().get("small").unwrap(),
                t.plot.width,
                "small",
                seed as f64 * 31.0,
                t.lamp_tiles.unwrap(),
                t.window_tiles.unwrap(),
                None,
                Some(GardenSize::Snug),
            );
            if let Some(h) = h.filter(|h| h.class.as_deref() == Some("cottage")) {
                let lot = h.lot.unwrap();
                cottages.push(price_of(&price, Some(rates), Some(&h), lot.width, lot.depth).total);
            }
            seed += 1;
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        assert!(mean(&flats) < mean(&cottages));
    }

    // ---- tools/housegen/sample.ts: its town file for 20 houses per lot size and 20 buildings of flats, byte for byte ----

    /// `{"k":v,...}` from fields already written as JSON, in the order the TS builds the object.
    fn obj(fields: &[(&str, String)]) -> String {
        format!(
            "{{{}}}",
            fields
                .iter()
                .map(|(k, v)| format!("{}:{v}", js::stringify(k)))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
    fn arr(items: impl IntoIterator<Item = String>) -> String {
        format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
    }
    fn j<T: Serialize + ?Sized>(v: &T) -> String {
        js::stringify(v)
    }
    /// The places to sleep a home of `bedrooms` must have for `who` (short of bedrooms, two share one).
    fn sleepers(who: &Furnishing, bedrooms: f64) -> f64 {
        match who {
            Furnishing::Residents(r) => {
                (2.0 * r.couples + r.adults + r.children).min(2.0 * bedrooms)
            }
            Furnishing::Shell => 0.0,
        }
    }
    /// A floor as the sample stamps it.
    struct Stamp<'a> {
        walls: &'a [Wall],
        doors: &'a [Door],
        windows: Option<&'a [Door]>,
        objects: Vec<KeptPlacement>,
        rooms: Option<&'a [PlannedRoom]>,
    }
    fn stamp<'a>(
        walls: &'a [Wall],
        doors: &'a [Door],
        windows: Option<&'a [Door]>,
        objects: &[Placement],
        rooms: Option<&'a [PlannedRoom]>,
    ) -> Stamp<'a> {
        Stamp {
            walls,
            doors,
            windows,
            objects: objects
                .iter()
                .map(|p| KeptPlacement {
                    p: p.clone(),
                    unit: None,
                })
                .collect(),
            rooms,
        }
    }
    fn room_on(turn: &Turner, r: &PlannedRoom, lift: f64) -> String {
        let at = turn.rect(&rect(r.x, r.z, r.w, r.d));
        obj(&[
            ("kind", j(&r.kind)),
            ("x", j(&at.x)),
            ("z", j(&(at.z + lift))),
            ("w", j(&at.w)),
            ("d", j(&at.d)),
        ])
    }
    fn kept_on(
        turn: &Turner,
        o: &KeptPlacement,
        lift: f64,
        footprint: &dyn Fn(&str) -> [f64; 2],
    ) -> String {
        let mut p = turn.place(&o.p, footprint, lift);
        p.plot = o.unit.map(|u| 1.0 + u);
        j(&p)
    }
    /// One flat of a building, as `buildingTown` takes it.
    struct Flat<'a> {
        rect: &'a Rect,
        storey: f64,
        door: [f64; 2],
        inside: [f64; 2],
        entry: [f64; 2],
    }
    /// A building as a town of its own (`buildingTown`).
    #[allow(clippy::too_many_arguments)]
    fn building_town(
        lot: Dims,
        facing: u8,
        floors: &[Vec<Stamp>],
        outside: &[KeptPlacement],
        name: &str,
        entry: [f64; 2],
        public: bool,
        kind: &str,
        flats: &[Flat],
        who: &[Option<Furnishing>],
    ) -> Vec<(&'static str, String)> {
        let turn = turner(0.0, 0.0, lot.width, lot.depth, facing);
        let (w, d) = if facing % 2 == 1 {
            (lot.depth, lot.width)
        } else {
            (lot.width, lot.depth)
        };
        let footprint = |def: &str| {
            content()
                .object(def)
                .and_then(|o| o.footprint)
                .map_or([1.0, 1.0], |(a, b)| [a, b])
        };
        let all: Vec<(&Stamp, f64)> = floors
            .iter()
            .enumerate()
            .flat_map(|(k, list)| list.iter().map(move |f| (f, k as f64 * d)))
            .collect();
        let tile_on = |[x, z]: [f64; 2], lift: f64| {
            let [cx, cz] = turn.point([x + 0.5, z + 0.5]);
            [cx.floor(), cz.floor() + lift]
        };
        let rooms = arr(all.iter().flat_map(|(f, lift)| {
            f.rooms
                .unwrap_or(&[])
                .iter()
                .map(|r| room_on(&turn, r, *lift))
        }));
        let mut objects: Vec<String> = all
            .iter()
            .flat_map(|(f, lift)| {
                f.objects
                    .iter()
                    .map(|o| kept_on(&turn, o, *lift, &footprint))
            })
            .collect();
        objects.extend(outside.iter().map(|o| kept_on(&turn, o, 0.0, &footprint)));
        let mut plots = vec![obj(&[
            ("name", j(name)),
            ("x", "0".into()),
            ("z", "0".into()),
            ("w", j(&w)),
            ("d", j(&d)),
            ("public", j(&public)),
            ("kind", j(kind)),
            ("entry", j(&turn.point(entry))),
        ])];
        for (i, f) in flats.iter().enumerate() {
            let r = turn.rect(f.rect);
            let [ix, iz] = turn.point(f.inside);
            plots.push(obj(&[
                ("name", j(&flat_name(name, i))),
                ("x", j(&r.x)),
                ("z", j(&r.z)),
                ("w", j(&r.w)),
                ("d", j(&r.d)),
                ("public", "false".into()),
                ("kind", j("flat")),
                ("of", "0".into()),
                ("storey", j(&f.storey)),
                ("entry", j(&turn.point(f.entry))),
                ("door", j(&tile_on(f.door, f.storey * d))),
                ("inside", j(&[ix, iz + f.storey * d])),
            ]));
        }
        let households = who
            .iter()
            .enumerate()
            .filter(|(_, w)| matches!(w, Some(Furnishing::Residents(_))))
            .map(|(i, _)| {
                let mut f = vec![
                    ("name", j(&format!("Flat {}", i + 1))),
                    ("plot", j(&(1.0 + i as f64))),
                ];
                if i == 0 {
                    f.push(("player", "true".into()));
                }
                obj(&f)
            });
        let town = obj(&[
            ("width", j(&w)),
            ("depth", j(&d)),
            ("storeys", j(&(floors.len() as f64))),
            (
                "walls",
                arr(all
                    .iter()
                    .flat_map(|(f, lift)| f.walls.iter().map(|x| j(&turn.wall(x, *lift))))),
            ),
            (
                "doors",
                arr(all
                    .iter()
                    .flat_map(|(f, lift)| f.doors.iter().map(|x| j(&turn.edge(x, *lift))))),
            ),
            (
                "windows",
                arr(all.iter().flat_map(|(f, lift)| {
                    f.windows
                        .unwrap_or(&[])
                        .iter()
                        .map(|x| j(&turn.edge(x, *lift)))
                })),
            ),
            ("objects", arr(objects)),
            ("plots", arr(plots)),
            ("households", arr(households)),
            ("sims", "[]".into()),
        ]);
        vec![("rooms", rooms), ("town", town)]
    }

    /// `tools/housegen/sample.ts out.json 20 20`'s town file.
    fn sample(per_size: usize, per_flats: usize) -> String {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let footprint = |def: &str| {
            content()
                .object(def)
                .and_then(|o| o.footprint)
                .map_or([1.0, 1.0], |(a, b)| [a, b])
        };
        let households = ["empty", "couple", "friends", "family", "teenager"];
        let row_class = |label: &str| {
            cfg.classes
                .entries()
                .any(|(_, c)| c.row == Some(true) && c.label == label)
        };
        let mut towns: Vec<String> = Vec::new();
        for (size, lot) in t
            .lot_sizes
            .as_ref()
            .unwrap()
            .entries()
            .filter(|(s, _)| *s != "farm")
        {
            for seed in 1..=per_size {
                let garden = crate::housegen_types::GARDEN_SIZES[seed % 3];
                let (household, who) = (households[seed % 5], residents(households[seed % 5]));
                let Some(h) = generate_house(
                    cfg,
                    info,
                    *lot,
                    t.plot.width,
                    size,
                    seed as f64 * 7919.0,
                    content().lamp_tiles,
                    content().window_tiles,
                    who.as_ref(),
                    Some(garden),
                ) else {
                    continue;
                };
                let facing = (seed % 4) as u8;
                let Dims { width, depth } = h.lot.unwrap_or(*lot);
                let pad = if row_class(h.class.as_deref().unwrap_or("")) {
                    1.0
                } else {
                    0.0
                };
                let turn = turner(pad, pad, width, depth, facing);
                let (w, d) = if facing % 2 == 1 {
                    (depth + 2.0 * pad, width + 2.0 * pad)
                } else {
                    (width + 2.0 * pad, depth + 2.0 * pad)
                };
                let storeys = if h.upper.is_some() { 2.0 } else { 1.0 };
                let floors: Vec<(Stamp, f64)> = [
                    Some(stamp(
                        &h.walls,
                        &h.doors,
                        h.windows.as_deref(),
                        &h.objects,
                        h.rooms.as_deref(),
                    )),
                    h.upper.as_ref().map(|u| {
                        stamp(
                            &u.walls,
                            &u.doors,
                            u.windows.as_deref(),
                            &u.objects,
                            u.rooms.as_deref(),
                        )
                    }),
                    h.basement.as_ref().map(|b| {
                        stamp(
                            &b.walls,
                            &b.doors,
                            b.windows.as_deref(),
                            &b.objects,
                            b.rooms.as_deref(),
                        )
                    }),
                ]
                .into_iter()
                .zip([0.0, d, storeys * d])
                .filter_map(|(f, lift)| f.map(|f| (f, lift)))
                .collect();
                let mut town = vec![("width", j(&w)), ("depth", j(&d)), ("storeys", j(&storeys))];
                if h.basement.is_some() {
                    town.push(("basement", "true".into()));
                }
                town.push((
                    "walls",
                    arr(floors
                        .iter()
                        .flat_map(|(f, lift)| f.walls.iter().map(|x| j(&turn.wall(x, *lift))))),
                ));
                town.push((
                    "doors",
                    arr(floors
                        .iter()
                        .flat_map(|(f, lift)| f.doors.iter().map(|x| j(&turn.edge(x, *lift))))),
                ));
                town.push((
                    "windows",
                    arr(floors.iter().flat_map(|(f, lift)| {
                        f.windows
                            .unwrap_or(&[])
                            .iter()
                            .map(|x| j(&turn.edge(x, *lift)))
                    })),
                ));
                town.push((
                    "objects",
                    arr(floors.iter().flat_map(|(f, lift)| {
                        f.objects
                            .iter()
                            .map(|o| j(&turn.place(&o.p, &footprint, *lift)))
                    })),
                ));
                town.push((
                    "plots",
                    arr([obj(&[
                        ("name", j("Home")),
                        ("x", j(&pad)),
                        ("z", j(&pad)),
                        ("w", j(&(w - 2.0 * pad))),
                        ("d", j(&(d - 2.0 * pad))),
                        ("entry", j(&turn.point(h.spawns[0]))),
                    ])]),
                ));
                town.push((
                    "households",
                    r#"[{"name":"Test","plot":0,"player":true}]"#.into(),
                ));
                town.push(("sims", "[]".into()));
                towns.push(obj(&[
                    ("size", j(size)),
                    ("garden", j(&garden)),
                    ("facing", j(&facing)),
                    ("seed", j(&(seed as f64 * 7919.0))),
                    ("household", j(household)),
                    ("name", j(&h.name)),
                    ("description", j(&h.description)),
                    (
                        "rooms",
                        arr(floors.iter().flat_map(|(f, lift)| {
                            f.rooms
                                .unwrap_or(&[])
                                .iter()
                                .map(|r| room_on(&turn, r, *lift))
                        })),
                    ),
                    ("town", obj(&town)),
                ]));
            }
        }
        let cycle: Vec<Option<Furnishing>> = ["couple", "friends", "family", "teenager"]
            .iter()
            .map(|w| residents(w))
            .collect();
        let key = |w: &Option<Furnishing>| {
            if matches!(w, Some(Furnishing::Shell)) {
                "shell".to_string()
            } else {
                residents_key(w.as_ref())
            }
        };
        fn unit_floors(b: &FlatsTemplate, k: usize) -> Vec<Stamp<'_>> {
            b.units
                .iter()
                .filter(|u| u.storey == k as f64)
                .map(|u| {
                    stamp(
                        &u.layout.walls,
                        &u.layout.doors,
                        Some(&u.layout.windows),
                        &u.layout.objects,
                        Some(&u.layout.rooms),
                    )
                })
                .collect()
        }
        let flat_list = |b: &FlatsTemplate| -> Vec<(Rect, f64, [f64; 2], [f64; 2])> {
            b.units
                .iter()
                .map(|u| (u.rect.clone(), u.storey, u.door, u.inside))
                .collect()
        };
        for seed in 1..=per_flats {
            let id = format!(
                "flats:{}:{}:{}{}",
                seed * 104729,
                2 + seed % 2,
                (seed >> 1) % 2,
                if (seed >> 2) % 2 == 1 { ":p" } else { "" }
            );
            let bare = flats_template(&t, &id, &[]).unwrap();
            let n = bare.units.len();
            let who: Vec<Option<Furnishing>> = (0..n)
                .map(|i| {
                    if seed % 3 == 0 && i == n - 1 {
                        Some(Furnishing::Shell)
                    } else {
                        cycle[(seed + i) % 4].clone()
                    }
                })
                .collect();
            let b = flats_template(&t, &id, &who).unwrap();
            let floors: Vec<Vec<Stamp>> = b
                .shell
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    std::iter::once(stamp(
                        &s.walls,
                        &s.doors,
                        Some(&s.windows),
                        &s.objects,
                        Some(&s.rooms),
                    ))
                    .chain(unit_floors(&b, k))
                    .collect()
                })
                .collect();
            let list = flat_list(&b);
            let flats: Vec<Flat> = list
                .iter()
                .map(|(r, storey, door, inside)| Flat {
                    rect: r,
                    storey: *storey,
                    door: *door,
                    inside: *inside,
                    entry: b.entry,
                })
                .collect();
            let facing = (seed % 4) as u8;
            let made = building_town(
                b.lot, facing, &floors, &b.outside, &b.name, b.entry, false, "flats", &flats, &who,
            );
            let needs = arr(b.units.iter().enumerate().map(|(i, u)| {
                obj(&[
                    ("plot", j(&(1.0 + i as f64))),
                    (
                        "need",
                        j(&who[i].as_ref().map_or(0.0, |w| sleepers(w, u.bedrooms))),
                    ),
                ])
            }));
            let mut fields = vec![
                ("kind", j("flats")),
                ("size", j("flats")),
                ("facing", j(&facing)),
                ("seed", j(&((seed * 104729) as f64))),
                (
                    "household",
                    j(&who.iter().map(key).collect::<Vec<_>>().join(" ")),
                ),
                ("name", j(&b.name)),
                ("description", j(&b.description)),
                ("flats", needs),
            ];
            fields.extend(made);
            towns.push(obj(&fields));
        }
        for place in [
            "shopSmall",
            "shopGoods",
            "cafeSmall",
            "restaurant",
            "boutique",
            "villageShop",
            "farmShop",
        ] {
            for storeys in [2usize, 3] {
                for seed in 1..=2usize {
                    let id = over_id(place, (seed * 7919 + storeys) as f64, storeys as f64);
                    let Some(bare) = flats_template(&t, &id, &[]) else {
                        continue;
                    };
                    let who: Vec<Option<Furnishing>> = (0..bare.units.len())
                        .map(|i| cycle[(seed + i + storeys) % 4].clone())
                        .collect();
                    let b = flats_template(&t, &id, &who).unwrap();
                    let ground = b.ground.as_ref().unwrap();
                    let floors: Vec<Vec<Stamp>> = b
                        .shell
                        .iter()
                        .enumerate()
                        .map(|(k, s)| {
                            let mut list = Vec::new();
                            if k == 0 {
                                list.push(stamp(
                                    ground.walls.as_deref().unwrap_or(&[]),
                                    ground.doors.as_deref().unwrap_or(&[]),
                                    ground.windows.as_deref(),
                                    &ground.objects,
                                    None,
                                ));
                            }
                            list.push(stamp(
                                &s.walls,
                                &s.doors,
                                Some(&s.windows),
                                &s.objects,
                                Some(&s.rooms),
                            ));
                            list.extend(unit_floors(&b, k));
                            list
                        })
                        .collect();
                    let list = flat_list(&b);
                    let flats: Vec<Flat> = list
                        .iter()
                        .map(|(r, storey, door, inside)| Flat {
                            rect: r,
                            storey: *storey,
                            door: *door,
                            inside: *inside,
                            entry: b.entry,
                        })
                        .collect();
                    let facing = ((seed + storeys) % 4) as u8;
                    let entry = ground.entry.unwrap_or([b.lot.width / 2.0, 1.5]);
                    let made = building_town(
                        b.lot,
                        facing,
                        &floors,
                        &b.outside,
                        &ground.name,
                        entry,
                        true,
                        "shop",
                        &flats,
                        &who,
                    );
                    let needs = arr(b.units.iter().enumerate().map(|(i, u)| {
                        obj(&[
                            ("plot", j(&(1.0 + i as f64))),
                            ("need", j(&sleepers(who[i].as_ref().unwrap(), u.bedrooms))),
                        ])
                    }));
                    let mut fields = vec![
                        ("kind", j("flats")),
                        ("ground", j("place")),
                        ("size", j(place)),
                        ("facing", j(&facing)),
                        ("seed", j(&((seed * 7919 + storeys) as f64))),
                        (
                            "household",
                            j(&who
                                .iter()
                                .map(|w| residents_key(w.as_ref()))
                                .collect::<Vec<_>>()
                                .join(" ")),
                        ),
                        ("name", j(&ground.name)),
                        ("description", j(&b.description)),
                        ("flats", needs),
                    ];
                    fields.extend(made);
                    towns.push(obj(&fields));
                }
            }
        }
        let floors_list: [(&str, &str); 14] = [
            ("officeSuite", "office"),
            ("bank", "office"),
            ("newspaper", "office"),
            ("solicitors", "office"),
            ("police", "office"),
            ("medical", "office"),
            ("works", "office"),
            ("armyReserve", "office"),
            ("fireStation", "workshop"),
            ("garage", "workshop"),
            ("workshopUnit", "workshop"),
            ("studios", "workshop"),
            ("builders", "workshop"),
            ("parishHall", "hall"),
        ];
        for (place, use_) in floors_list {
            for storeys in [2usize, 3] {
                let id = floors_id(place, (7919 + storeys) as f64, storeys as f64, use_);
                let Some(b) = place_floors(&t, &id) else {
                    continue;
                };
                let g = &b.ground;
                let mut floors: Vec<Vec<Stamp>> = vec![vec![stamp(
                    g.walls.as_deref().unwrap_or(&[]),
                    g.doors.as_deref().unwrap_or(&[]),
                    g.windows.as_deref(),
                    &g.objects,
                    None,
                )]];
                floors.extend(b.floors.iter().map(|f| {
                    vec![stamp(
                        &f.walls,
                        &f.doors,
                        Some(&f.windows),
                        &f.objects,
                        Some(&f.rooms),
                    )]
                }));
                let lot = g.lot.unwrap_or(t.plot);
                let facing = (storeys % 4) as u8;
                let made = building_town(
                    lot,
                    facing,
                    &floors,
                    &[],
                    &g.name,
                    g.entry.unwrap_or([lot.width / 2.0, 1.5]),
                    true,
                    "shop",
                    &[],
                    &[],
                );
                let mut fields = vec![
                    ("kind", j("place")),
                    ("ground", j("place")),
                    ("size", j(place)),
                    ("facing", j(&facing)),
                    ("seed", j(&((7919 + storeys) as f64))),
                    ("household", j(use_)),
                    ("name", j(&g.name)),
                    (
                        "description",
                        j(&format!(
                            "{} with {} real storey{} above it",
                            g.name,
                            storeys - 1,
                            if storeys > 2 { "s" } else { "" }
                        )),
                    ),
                ];
                fields.extend(made);
                towns.push(obj(&fields));
            }
        }
        arr(towns)
    }

    // The acceptance of G-05: `tools/housegen/sample.ts`'s town file for 20 seeds (houses on every lot size, buildings
    // of flats, flats over places, places with floors above), byte for byte.
    #[test]
    fn the_sample_tools_towns_match_the_goldens() {
        let want = &crate::housegen::tests::goldens()["sample"];
        let got = sample(
            want["houses"].as_u64().unwrap() as usize,
            want["flats"].as_u64().unwrap() as usize,
        );
        if let Ok(dir) = std::env::var("G05_FULL") {
            std::fs::write(format!("{dir}.sample"), &got).unwrap();
        }
        assert_eq!(
            got.encode_utf16().count() as u64,
            want["length"].as_u64().unwrap()
        );
        assert_eq!(
            crate::housegen::tests::fnv(&got),
            want["hash"].as_str().unwrap()
        );
    }

    // How long a building of flats and a house take to make (`cargo test -p client-worldgen measure -- --ignored
    // --nocapture`): the TS's sample checks a building's median against 15 ms.
    #[test]
    #[ignore]
    fn measure() {
        let t = templates();
        let mut ms: Vec<f64> = (1..=40)
            .map(|seed| {
                let id = format!(
                    "flats:{}:{}:{}{}",
                    seed * 104729,
                    2 + seed % 2,
                    (seed >> 1) % 2,
                    if (seed >> 2) % 2 == 1 { ":p" } else { "" }
                );
                let t0 = std::time::Instant::now();
                flats_template(&t, &id, &[]);
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
        let t0 = std::time::Instant::now();
        for seed in 1..=200 {
            generate_house(
                cfg,
                info,
                lot,
                t.plot.width,
                "medium",
                seed as f64 * 7919.0,
                10.0,
                6.0,
                residents("family").as_ref(),
                Some(GardenSize::Roomy),
            );
        }
        let house = t0.elapsed().as_secs_f64() * 1000.0 / 200.0;

        println!(
            "a building of flats: median {:.2} ms, 90% {:.2} ms; a medium house {:.2} ms",
            ms[20], ms[36], house
        );
    }
}
