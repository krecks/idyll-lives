//! Generated houses. Every neighbour's home is laid out from `content/housegen.json`; the config shapes and
//! `weighted` are `housegen_types`.
//!
//! A house class is picked by lot size, then: the footprint is split into rooms (a guillotine plan), doors join them
//! (a tree from the entrance), two-storey houses get stairs and an upstairs hall, some a basement; windows, a counter
//! run, furniture against the walls, tables with chairs, small things on tops, ceiling lights and a few things in the
//! garden. The furniture is for whoever lives there (`Residents`), the layout the same for anyone. Seeded: the same
//! seed, lot size and config always give the same house, to the last bit.
//!
//! A tile is `(x, z)`, a unit edge an `Edge`; a floor's edges keep the order they were first set in (the windows'
//! spacing and the wall runs walk it). A room's furnishing plans are keyed by (floor, room index), a lamp at head
//! height's floor tiles kept in a list beside the floor's things (`hungLow`).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};

use client_base::content_types_a::{Layer, SurfaceKind};
use client_base::js::{self, Record};
use client_base::noise::mulberry32;
use client_base::pmath;

use crate::housegen_types::{
    Chance, CounterRun, ExtraFloor, Furnishing, GardenSize, GardenSpec, HouseClass, HouseGenConfig,
    ObjectInfo, ObjectInfoMap, ObjectInfos, ROW_GAP, Residents, RoomSpec, Slot, TableSet, TopSlot,
    weighted,
};
use crate::surfaces::{
    Placed, Shape, Shapes, Top, approach_candidates, covers, faced_table, free_spots, front_tile,
    middle_of, overhang_tiles, size_of, top_of,
};
use crate::town_types::{Axis, Dims, Door, HouseTemplate, Placement, PlannedRoom, Storey, Wall};

mod counters_tables;
mod flat;
mod floor_plan;
mod furnish;
mod garden;
mod placing;
mod tops;
mod unit_edges;

use counters_tables::*;
pub use flat::{
    Blind, FlatBases, FlatFrame, FlatPlan, FloorPlan, StairHallSpec, generate_flat, place_floor,
    stair_hall, wall_runs,
};
use floor_plan::*;
use furnish::*;
pub use garden::EdgesOut;
use garden::*;
use placing::*;
use tops::*;
pub use unit_edges::{beside_tiles, thing_size, thing_tiles, unit_edges, walked};

/// A seeded draw 0..1 (`() => number`).
pub type Rng<'a> = dyn FnMut() -> f64 + 'a;

/// `between` on a `dyn` draw.
fn between(rng: &mut Rng, [lo, hi]: [f64; 2]) -> f64 {
    lo + (rng() * (hi - lo + 1.0)).floor()
}

/// `pick` on a `dyn` draw.
fn pick<'a, T>(rng: &mut Rng, list: &'a [T]) -> &'a T {
    &list[(rng() * list.len() as f64).floor() as usize]
}

/// `weighted` on a `dyn` draw.
fn weigh(rng: &mut Rng, weights: &Record<f64>) -> Option<String> {
    weighted(&mut || rng(), weights)
}

/// `list` shuffled in place (Fisher-Yates).
pub fn shuffle<T>(rng: &mut Rng, mut list: Vec<T>) -> Vec<T> {
    let mut i = list.len();
    while i > 1 {
        i -= 1;
        let j = (rng() * (i + 1) as f64).floor() as usize;
        list.swap(i, j);
    }
    list
}

/// `mulberry32(seed)` as a closure's state.
fn random(seed: f64) -> impl FnMut() -> f64 {
    let mut m = mulberry32(seed);
    move || m.next()
}

/// `(rng() * 2 ** 32) >>> 0`.
fn seed_of(rng: &mut Rng) -> f64 {
    js::to_uint32(rng() * 4294967296.0) as f64
}

/// A tile.
pub type Tile = (i32, i32);

fn key(x: f64, z: f64) -> Tile {
    debug_assert!(x.fract() == 0.0 && z.fract() == 0.0, "a tile at {x},{z}");
    (x as i32, z as i32)
}

/// A unit wall edge: `h:x:z` (along x on line z) or `v:x:z` (along z on line x).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edge {
    pub h: bool,
    pub x: i32,
    pub z: i32,
}

impl Edge {
    pub fn h(x: f64, z: f64) -> Edge {
        let (x, z) = key(x, z);
        Edge { h: true, x, z }
    }
    pub fn v(x: f64, z: f64) -> Edge {
        let (x, z) = key(x, z);
        Edge { h: false, x, z }
    }
    pub fn xf(self) -> f64 {
        self.x as f64
    }
    pub fn zf(self) -> f64 {
        self.z as f64
    }
    /// A door's or window's edge (`axis` `x`: along x).
    pub fn of(d: &Door) -> Edge {
        if d.axis == Axis::X {
            Edge::h(d.x, d.z)
        } else {
            Edge::v(d.x, d.z)
        }
    }
}

/// What stands on a unit edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Wall,
    Door,
    Window,
}

/// A floor's unit edges in the order they were first set (a JS `Map`: setting one already there keeps its place,
/// deleting and setting again puts it last).
#[derive(Clone, Debug, Default)]
pub struct Edges {
    list: Vec<Option<(Edge, EdgeKind)>>,
    at: HashMap<Edge, usize>,
}

impl Edges {
    pub fn get(&self, e: Edge) -> Option<EdgeKind> {
        self.at.get(&e).and_then(|&i| self.list[i]).map(|(_, k)| k)
    }
    pub fn has(&self, e: Edge) -> bool {
        self.at.contains_key(&e)
    }
    fn is(&self, e: Edge, k: EdgeKind) -> bool {
        self.get(e) == Some(k)
    }
    pub fn set(&mut self, e: Edge, k: EdgeKind) {
        match self.at.get(&e) {
            Some(&i) => self.list[i] = Some((e, k)),
            None => {
                self.at.insert(e, self.list.len());
                self.list.push(Some((e, k)));
            }
        }
    }
    pub fn delete(&mut self, e: Edge) {
        if let Some(i) = self.at.remove(&e) {
            self.list[i] = None;
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (Edge, EdgeKind)> + '_ {
        self.list.iter().flatten().copied()
    }
}

/// A rectangle of tiles (lot coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

impl Rect {
    pub fn new(x: f64, z: f64, w: f64, d: f64) -> Rect {
        Rect { x, z, w, d }
    }
}

/// A room: a rectangle and what it's for (`hall` has no recipe).
#[derive(Clone, Debug, PartialEq)]
struct Room {
    r: Rect,
    kind: String,
}

fn inside(r: &Rect, x: f64, z: f64) -> bool {
    x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d
}

/// Every floor made gets an id: a room's furnishing plans are kept by (floor, room index).
static FLOORS: AtomicU32 = AtomicU32::new(0);

/// One storey's plan while it's being made (lot coordinates).
#[derive(Clone, Debug)]
struct Floor {
    id: u32,
    rooms: Vec<Room>,
    edges: Edges,
    objects: Vec<Placed>,
    /// Where each of `objects` is used from (None: nowhere that matters).
    fronts: Vec<Option<Vec<[f64; 2]>>>,
    /// The floor tiles each of `objects` took from walking as a lamp at head height (`hungLow`).
    lows: Vec<Vec<Tile>>,
    /// Tiles nothing may stand on (by doors, stairs, the landing).
    keep: HashSet<Tile>,
    /// Of `keep`, the tiles along an open kitchen and living room's missing wall.
    open: Option<HashSet<Tile>>,
    /// Tiles taken by furniture.
    taken: HashSet<Tile>,
    /// Tiles taken on the wall, ceiling and rug layers.
    layers: HashSet<(u8, Tile)>,
    /// Tiles open to the stairs down to the basement.
    well: Option<HashSet<Tile>>,
    /// Tiles a shade reaches over from beside.
    shaded: Option<HashSet<Tile>>,
}

impl Floor {
    fn new(rooms: Vec<Room>) -> Floor {
        Floor {
            id: FLOORS.fetch_add(1, Ordering::Relaxed),
            rooms,
            edges: Edges::default(),
            objects: Vec::new(),
            fronts: Vec::new(),
            lows: Vec::new(),
            keep: HashSet::new(),
            open: None,
            taken: HashSet::new(),
            layers: HashSet::new(),
            well: None,
            shaded: None,
        }
    }
    fn push(&mut self, o: Placed, front: Option<Vec<[f64; 2]>>) {
        self.objects.push(o);
        self.fronts.push(front);
        self.lows.push(Vec::new());
    }
    fn remove(&mut self, i: usize) {
        self.objects.remove(i);
        self.fronts.remove(i);
        self.lows.remove(i);
    }
    fn truncate(&mut self, n: usize) {
        self.objects.truncate(n);
        self.fronts.truncate(n);
        self.lows.truncate(n);
    }
}

fn placed(def: &str, x: f64, z: f64, rot: f64) -> Placed {
    Placed {
        def: def.to_string(),
        x,
        z,
        rot,
        ..Default::default()
    }
}

/// The generator's view of the object types, maybe without what doesn't belong in the house (`kept`).
#[derive(Clone, Copy)]
struct Info<'a> {
    all: &'a ObjectInfoMap,
    keep: Option<&'a dyn Fn(&ObjectInfo) -> bool>,
}

impl<'a> Info<'a> {
    fn new(all: &'a ObjectInfoMap) -> Info<'a> {
        Info { all, keep: None }
    }
    fn get(&self, def: &str) -> Option<&'a ObjectInfo> {
        let o = self.all.get(def)?;
        match self.keep {
            Some(k) if !k(o) => None,
            _ => Some(o),
        }
    }
    fn footprint(&self, def: &str) -> Option<[f64; 2]> {
        self.get(def).map(|o| o.footprint)
    }
    fn layer(&self, def: &str) -> Option<Layer> {
        self.get(def).and_then(|o| o.shape.layer)
    }
}

impl Shapes for Info<'_> {
    fn object(&self, id: &str) -> Option<std::borrow::Cow<'_, Shape>> {
        self.get(id).map(|o| std::borrow::Cow::Borrowed(&o.lean))
    }
    fn radius(&self, def: Option<&Shape>) -> f64 {
        def.and_then(|d| d.radius).unwrap_or(0.12)
    }
}

/// Whether no wall of a floor (`edges`, with a door or window or not) stands closer than `crown` m to the point
/// (`x`, `z`): a tree's crown there doesn't grow into the house (as the game's `home.rs` `crown_meets_wall` refuses).
pub fn crown_clear(edges: impl IntoIterator<Item = Edge>, x: f64, z: f64, crown: f64) -> bool {
    for e in edges {
        let (ex, ez) = (e.xf(), e.zf());
        let (dx, dz) = if e.h {
            (x - x.max(ex).min(ex + 1.0), z - ez)
        } else {
            (x - ex, z - z.max(ez).min(ez + 1.0))
        };
        if pmath::hypot(dx, dz) < crown {
            return false;
        }
    }
    true
}

/// Whether someone of life stage `stage` may use `o` (`ObjectInfo.usedBy`; no stage: anyone may).
fn usable_at(o: Option<&ObjectInfo>, stage: Option<&str>) -> bool {
    match (o.and_then(|o| o.used_by.as_ref()), stage) {
        (Some(by), Some(s)) => by.iter().any(|b| b == s),
        _ => true,
    }
}

/// The name a garden size has in `housegen.json` `gardens`.
pub fn garden_name(g: GardenSize) -> &'static str {
    match g {
        GardenSize::Tight => "tight",
        GardenSize::Snug => "snug",
        GardenSize::Roomy => "roomy",
        GardenSize::Big => "big",
    }
}

/// A lot cut to fit a house: where it starts and how big it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LotCut {
    pub x: f64,
    pub width: f64,
    pub depth: f64,
}

enum Attempt {
    /// A house laid out, with the lot cut to fit it (`fitLot`; lot coordinates).
    House(Box<(HouseTemplate, Option<LotCut>)>),
    None,
    /// No room for the house's furniture with the stairs down (it may do without a basement).
    Basement,
}

/// A generated house (`generateHouse`). `lamp_tiles`: tiles a lamp lights at night unless its `light.tiles` says
/// (content `roomRules.lampTiles`, else 10); `window_tiles`: tiles one window lights by day (6).
#[allow(clippy::too_many_arguments)]
pub fn generate_house(
    cfg: &HouseGenConfig,
    info: &ObjectInfos,
    lot: Dims,
    medium_width: f64,
    lot_size: &str,
    seed: f64,
    lamp_tiles: f64,
    window_tiles: f64,
    residents: Option<&Furnishing>,
    garden: Option<GardenSize>,
) -> Option<HouseTemplate> {
    let spec = garden.and_then(|g| cfg.gardens.as_ref()?.get(garden_name(g)));
    // Rooms as narrow as their kind may be on this size of lot.
    let mut cfg = cfg.clone();
    cfg.rooms = cfg
        .rooms
        .entries()
        .map(|(k, s)| {
            let mut s = s.clone();
            if let Some(m) = s.min_side_on.as_ref().and_then(|on| on.get(lot_size)) {
                s.min_side = *m;
            }
            (k.to_string(), s)
        })
        .collect();
    let info = Info::new(info);
    // A few tries: some draws don't fit (too many rooms for the floor, no wall for the stairs).
    for attempt in 0..12 {
        // The basement draws numbers of its own: a house without one is laid out as it was before there were any.
        let n = seed * 31.0 + attempt as f64;
        // The lot's cut draws numbers of its own, the same whoever lives there.
        let fit = spec.map(|spec| (spec, (js::to_int32(n) ^ 0x6a09e667) as f64));
        let mut below = random((js::to_int32(n) ^ 0x5bd1e995) as f64);
        let mut house = attempt_house(
            &cfg,
            info,
            lot,
            lot_size,
            &mut random(n),
            Some(&mut below as &mut Rng),
            lamp_tiles,
            window_tiles,
            residents,
            fit,
        );
        if matches!(house, Attempt::Basement) {
            house = attempt_house(
                &cfg,
                info,
                lot,
                lot_size,
                &mut random(n),
                None,
                lamp_tiles,
                window_tiles,
                residents,
                fit,
            );
        }
        let Attempt::House(made) = house else {
            continue;
        };
        let (mut house, cut) = *made;
        // Into its own lot's frame, else the layouts' (centred on lots of other widths by `onLot`).
        let dx = match cut {
            Some(c) => -c.x,
            None => -((lot.width - medium_width) / 2.0).floor(),
        };
        if let Some(c) = cut {
            house.lot = Some(Dims {
                width: c.width,
                depth: c.depth,
            });
        }
        fn shift(
            walls: &mut [Wall],
            doors: &mut [Door],
            windows: &mut Option<Vec<Door>>,
            objects: &mut [Placement],
            rooms: &mut Option<Vec<PlannedRoom>>,
            dx: f64,
        ) {
            for w in walls.iter_mut() {
                w[0] += dx;
                w[2] += dx;
            }
            for d in doors.iter_mut() {
                d.x += dx;
            }
            let mut ws = windows.take().unwrap_or_default();
            for d in ws.iter_mut() {
                d.x += dx;
            }
            *windows = Some(ws);
            for o in objects.iter_mut() {
                o.x += dx;
            }
            let mut rs = rooms.take().unwrap_or_default();
            for r in rs.iter_mut() {
                r.x += dx;
            }
            *rooms = Some(rs);
        }
        shift(
            &mut house.walls,
            &mut house.doors,
            &mut house.windows,
            &mut house.objects,
            &mut house.rooms,
            dx,
        );
        for s in [&mut house.upper, &mut house.basement]
            .into_iter()
            .flatten()
        {
            shift(
                &mut s.walls,
                &mut s.doors,
                &mut s.windows,
                &mut s.objects,
                &mut s.rooms,
                dx,
            );
        }
        for s in house.spawns.iter_mut() {
            s[0] += dx;
        }
        let tail = match (spec, garden) {
            (Some(_), Some(g)) => format!(":{}", garden_name(g)),
            _ => String::new(),
        };
        house.id = format!("gen:{lot_size}:{}{tail}", js::number_to_string(seed));
        return Some(house);
    }
    None
}

/// `number | Record<string, number>` read for a lot size.
fn chance_of(chance: &Chance, lot_size: &str) -> f64 {
    match chance {
        Chance::One(n) => *n,
        Chance::PerLot(r) => r.get(lot_size).copied().unwrap_or(0.0),
    }
}

/// `below_rng`: the random numbers for the basement (None: no basement).
#[allow(clippy::too_many_arguments)]
fn attempt_house(
    cfg: &HouseGenConfig,
    info: Info,
    lot: Dims,
    lot_size: &str,
    rng: &mut Rng,
    below_rng: Option<&mut Rng>,
    lamp_tiles: f64,
    window_tiles: f64,
    residents: Option<&Furnishing>,
    fit: Option<(&GardenSpec, f64)>,
) -> Attempt {
    let empty = Record::new();
    let class_name = weigh(
        rng,
        cfg.lots
            .get(lot_size)
            .or(cfg.lots.get("medium"))
            .unwrap_or(&empty),
    );
    let Some(cls) = class_name.and_then(|c| cfg.classes.get(&c)) else {
        return Attempt::None;
    };
    let bedrooms = between(rng, cls.bedrooms);
    let living = rng() < cls.living;
    let extra_bath = rng() < cls.extra_bathroom;
    let storeys: Record<f64> = [
        ("one".to_string(), cls.storeys.one),
        ("two".to_string(), cls.storeys.two),
    ]
    .into_iter()
    .collect();
    let two = weigh(rng, &storeys).as_deref().unwrap_or("one") == "two";
    let row = cls.row == Some(true);

    // Footprint, within the lot's garden margins.
    let margins = &cfg.margins;
    let front = if row {
        margins.front[0]
    } else {
        between(rng, margins.front)
    };
    let max_w = lot.width - 2.0 * margins.side;
    let max_d = lot.depth - front - margins.back;
    let w_ = max_w.min(between(rng, cls.width));
    let d_ = max_d.min(between(rng, cls.depth));
    if w_ < 6.0 || d_ < 6.0 {
        return Attempt::None;
    }

    let (mut lists, base, w_, d_) = room_lists(
        cfg, rng, lot_size, bedrooms, living, two, extra_bath, row, w_, d_,
    );
    let Some((mut g, house, w_)) = ground_floor(cfg, rng, lot, front, &mut lists, base, w_, d_)
    else {
        return Attempt::None;
    };

    let mut up: Option<Floor> = None;
    if two {
        up = upper_floor(cfg, info, rng, &house, &mut g, &lists[1]);
        while up.is_none() && lists[1].len() > base[1] {
            lists[1].pop();
            up = upper_floor(cfg, info, rng, &house, &mut g, &lists[1]);
        }
        if up.is_none() {
            return Attempt::None;
        }
    }
    let mut has: HashSet<String> = lists[0].iter().chain(lists[1].iter()).cloned().collect();
    // What the rooms become for the people living here (a draw of its own).
    let fs = seed_of(rng);
    let furnishing = {
        let rooms: Vec<(u32, usize, &Room)> = g
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| (g.id, i, r))
            .chain(
                up.iter()
                    .flat_map(|u| u.rooms.iter().enumerate().map(|(i, r)| (u.id, i, r))),
            )
            .collect();
        fit_for(cfg, info, &mut random(fs), &rooms, residents)
    };
    // A basement, if the house gets one and it fits (fewer rooms down there if they don't).
    let (basement, below) = basement_under(
        cfg,
        info,
        below_rng,
        lot_size,
        &mut has,
        &house,
        &mut g,
        lamp_tiles,
        &furnishing,
    );
    garden_door(&mut g, &house, rng);
    windows(cfg, rng, &mut g, &house, window_tiles, None);
    if let Some(u) = up.as_mut() {
        windows(cfg, rng, u, &house, window_tiles, None);
    }
    // A stairwell that leaves the ground floor without room for what must be there: try the house without a basement.
    if !furnish(cfg, info, rng, &mut g, &has, lamp_tiles, &furnishing) {
        return if basement.is_some() {
            Attempt::Basement
        } else {
            Attempt::None
        };
    }
    if let Some(u) = up.as_mut()
        && !furnish(cfg, info, rng, u, &has, lamp_tiles, &furnishing)
    {
        return Attempt::None;
    }
    let door = g
        .edges
        .iter()
        .find(|&(e, k)| k == EdgeKind::Door && e.h && e.zf() == house.z);
    let door_x = door.map_or(house.x + (w_ / 2.0).floor(), |(e, _)| e.xf());
    // Named before the garden is laid out (a bigger garden draws more numbers: the same house keeps its name).
    let house_word = vec!["House".to_string()];
    let first = pick(rng, &cfg.names.first).clone();
    let name = format!(
        "{first} {}",
        pick(rng, cfg.names.second.get(&cls.label).unwrap_or(&house_word))
    );
    // The lot: the whole one, or one cut to fit the house.
    let plot = match fit {
        Some((spec, seed)) => fit_lot(spec, &mut random(seed), &house, door_x, row),
        None => LotCut {
            x: 0.0,
            width: lot.width,
            depth: lot.depth,
        },
    };
    // (A shell has nothing in its garden: the last numbers drawn, so the rest is as anyone's.)
    if !matches!(residents, Some(Furnishing::Shell)) {
        let line = washes_without_drying(info, &[Some(&g), up.as_ref(), basement.as_ref()]);
        lay_garden(cfg, info, rng, &mut g, &house, plot, line);
    }

    // Spawns in front of the front door.
    let spawns = vec![
        [door_x + 0.5, house.z - 1.5],
        [door_x + 1.5, house.z - 1.5],
        [door_x - 0.5, house.z - 1.5],
        [door_x + 2.5, house.z - 1.5],
    ];

    let description = describe(
        cfg, cls, bedrooms, two, extra_bath, &lists, base, &g, &below,
    );

    let out = |f: &Floor| {
        let mut e = edges_out(f);
        // The front door first (the garden path and driveway start from it).
        e.doors
            .sort_by_key(|d| !(d.axis == Axis::X && d.z == house.z));
        Storey {
            walls: e.walls,
            doors: e.doors,
            windows: Some(e.windows),
            objects: f.objects.iter().map(placement).collect(),
            rooms: Some(planned(&f.rooms)),
        }
    };
    let ground = out(&g);
    let template = HouseTemplate {
        id: String::new(),
        name,
        description,
        bedrooms,
        walls: ground.walls,
        doors: ground.doors,
        windows: ground.windows,
        objects: ground.objects,
        spawns,
        upper: up.as_ref().map(out),
        basement: basement.as_ref().map(out),
        rooms: ground.rooms,
        class: Some(cls.label.clone()),
        lot: None,
    };
    Attempt::House(Box::new((template, fit.map(|_| plot))))
}

/// The rooms of each floor, and the footprint shrunk until they need it (`lists[0]` the ground, `lists[1]` upstairs).
#[allow(clippy::too_many_arguments)]
fn room_lists(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    lot_size: &str,
    bedrooms: f64,
    living: bool,
    two: bool,
    extra_bath: bool,
    row: bool,
    mut w_: f64,
    mut d_: f64,
) -> ([Vec<String>; 2], [usize; 2], f64, f64) {
    // Who goes where (lists[0] the ground, lists[1] upstairs).
    let mut lists: [Vec<String>; 2] = [vec!["kitchen".into()], vec![]];
    if living || two {
        lists[0].push("living".into());
    }
    let beds = std::iter::repeat_n("bedroom".to_string(), bedrooms as usize);
    if two {
        lists[1].extend(beds);
        lists[1].push("bathroom".into());
        if extra_bath {
            lists[0].push("bathroom".into());
        }
    } else {
        lists[0].extend(beds);
        lists[0].push("bathroom".into());
        if extra_bath {
            lists[0].push("bathroom".into());
        }
    }
    // Rooms have a most they may measure: a big floor gets more rooms, not bigger ones.
    let base = [lists[0].len(), lists[1].len()];
    let used: Vec<usize> = if two { vec![0, 1] } else { vec![0] };
    let floor_of = |l: usize, w: f64, d: f64| if l == 1 { (w - 2.0) * (d - 1.0) } else { w * d };
    let most = |kinds: &[String]| kinds.iter().fold(0.0, |n, k| n + cap_area(cfg, k));
    let least = |kinds: &[String]| {
        kinds
            .iter()
            .fold(0.0, |n, k| n + min_side(cfg, k) * min_side(cfg, k))
    };
    let stretched = |lists: &[Vec<String>; 2], l: usize, w: f64, d: f64| {
        most(&lists[l]) < floor_of(l, w, d) * ROOM_SLACK
    };
    let add = |lists: &mut [Vec<String>; 2], kind: &str, l: usize, w: f64, d: f64| {
        let ms = min_side(cfg, kind);
        if stretched(lists, l, w, d)
            && (kind == "bathroom" || !lists[l].iter().any(|k| k == kind))
            && (least(&lists[l]) + ms * ms) * LEAST_SLACK <= floor_of(l, w, d)
        {
            lists[l].push(kind.to_string());
        }
    };
    let extras: Vec<_> = cfg
        .extras
        .iter()
        .flatten()
        .filter(|e| {
            cfg.rooms.get(&e.kind).is_some()
                && bedrooms >= e.min_bedrooms.unwrap_or(0.0)
                && chance_of(&e.chance, lot_size) > 0.0
        })
        .collect();
    let drawn: Vec<_> = extras
        .iter()
        .filter(|e| rng() < chance_of(&e.chance, lot_size))
        .collect();
    for e in drawn {
        let l = if two && e.floor == Some(ExtraFloor::Upper) {
            1
        } else {
            0
        };
        add(&mut lists, &e.kind, l, w_, d_);
    }
    // Rooms need some floor besides their own. (A house in a row keeps its floor while the bedrooms upstairs want it.)
    loop {
        let go = if row {
            used.iter().all(|&l| stretched(&lists, l, w_, d_))
        } else {
            used.iter().any(|&l| stretched(&lists, l, w_, d_))
        };
        if !go {
            break;
        }
        let (w, d) = if w_ >= d_ {
            (w_ - 1.0, d_)
        } else {
            (w_, d_ - 1.0)
        };
        if w < 6.0
            || d < 6.0
            || used
                .iter()
                .any(|&l| least(&lists[l]) * LEAST_SLACK > floor_of(l, w, d))
        {
            break;
        }
        (w_, d_) = (w, d);
    }
    // Still stretched: more of the rooms houses here may get, on whichever floor wants them.
    for e in &extras {
        for &l in &used {
            add(&mut lists, &e.kind, l, w_, d_);
        }
    }
    // Extras a smaller house no longer needs.
    for &l in &used {
        while lists[l].len() > base[l]
            && most(&lists[l]) - cap_area(cfg, lists[l].last().unwrap())
                >= floor_of(l, w_, d_) * ROOM_SLACK
        {
            lists[l].pop();
        }
    }
    (lists, base, w_, d_)
}

/// The ground floor and where it stands, an extra room fewer or a smaller house each time it fails.
#[allow(clippy::too_many_arguments)]
fn ground_floor(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    lot: Dims,
    front: f64,
    lists: &mut [Vec<String>; 2],
    base: [usize; 2],
    mut w_: f64,
    mut d_: f64,
) -> Option<(Floor, Rect, f64)> {
    let margins = &cfg.margins;
    // A floor that doesn't fall into rooms of their sizes: an extra room fewer, else a smaller house.
    let mut g: Option<Floor> = None;
    let mut house = Rect::new(0.0, front, w_, d_);
    let open_plan = rng() < cfg.open_plan;
    for step in 0..8 {
        let slack = lot.width - 2.0 * margins.side - w_;
        house = Rect::new(
            margins.side + (rng() * (slack + 1.0)).floor(),
            front,
            w_,
            d_,
        );
        let at = house;
        g = floor_plan(cfg, rng, at, &lists[0], &mut |f, rng| {
            front_door(f, &at, rng) && connect(f, rng, open_plan)
        });
        if g.is_some() {
            break;
        }
        if lists[0].len() > base[0] && step % 2 == 0 {
            lists[0].pop();
        } else if w_ >= d_ && w_ > 6.0 {
            w_ -= 1.0;
        } else if d_ > 6.0 {
            d_ -= 1.0;
        } else {
            break;
        }
    }
    g.map(|g| (g, house, w_))
}

/// The basement and its rooms' kinds, if the house gets one (`below_rng` drawn) and it fits; adds them to `has`.
#[allow(clippy::too_many_arguments)]
fn basement_under(
    cfg: &HouseGenConfig,
    info: Info,
    below_rng: Option<&mut Rng>,
    lot_size: &str,
    has: &mut HashSet<String>,
    house: &Rect,
    g: &mut Floor,
    lamp_tiles: f64,
    furnishing: &Fit,
) -> (Option<Floor>, Vec<String>) {
    let mut basement: Option<Floor> = None;
    let mut below: Vec<String> = Vec::new();
    let bspec = cfg.basement.as_ref();
    if let (Some(spec), Some(brng)) = (bspec, below_rng)
        && brng() < chance_of(&spec.chance, lot_size)
    {
        // The kinds in an order drawn by weight: the first `count`, fewer if they don't fit, else one of the others alone.
        let n = between(brng, spec.count) as usize;
        let mut order: Vec<String> = Vec::new();
        let mut options: Vec<_> = spec
            .rooms
            .iter()
            .filter(|r| cfg.rooms.get(&r.kind).is_some() && !has.contains(&r.kind))
            .collect();
        while !options.is_empty() {
            let mut weights: Record<f64> = Record::new();
            for o in &options {
                weights.set(&o.kind, o.weight.unwrap_or(1.0));
            }
            let kind = weigh(brng, &weights).expect("a basement room with a weight");
            let at = options
                .iter()
                .position(|o| o.kind == kind)
                .expect("drawn from the options");
            options.remove(at);
            order.push(kind);
        }
        let mut plans: Vec<Vec<String>> = (0..n)
            .map(|i| order[..(n - i).min(order.len())].to_vec())
            .collect();
        plans.extend(order.iter().skip(n).map(|k| vec![k.clone()]));
        plans.retain(|p| !p.is_empty());
        for kinds in plans {
            let mut with = has.clone();
            with.extend(kinds.iter().cloned());
            basement = basement_floor(
                cfg, info, brng, house, g, &kinds, &with, lamp_tiles, furnishing,
            );
            if basement.is_none() {
                continue;
            }
            below.extend(kinds);
            break;
        }
        has.extend(below.iter().cloned());
    }
    (basement, below)
}

/// The house's one-line description: bedrooms, living room, bathrooms, extras and basement.
#[allow(clippy::too_many_arguments)]
fn describe(
    cfg: &HouseGenConfig,
    cls: &HouseClass,
    bedrooms: f64,
    two: bool,
    extra_bath: bool,
    lists: &[Vec<String>; 2],
    base: [usize; 2],
    g: &Floor,
    below: &[String],
) -> String {
    let bspec = cfg.basement.as_ref();
    let words = ["no", "one", "two", "three", "four", "five", "six"];
    let mut parts: Vec<String> = vec![format!(
        "{} bedroom{}",
        words
            .get(bedrooms as usize)
            .map_or_else(|| js::number_to_string(bedrooms), |w| w.to_string()),
        if bedrooms == 1.0 { "" } else { "s" }
    )];
    if lists[0].iter().any(|k| k == "living") {
        parts.push(
            if has_open_plan(g) {
                "an open kitchen and living room"
            } else {
                "a living room"
            }
            .into(),
        );
    }
    if extra_bath {
        parts.push("two bathrooms".into());
    }
    let mut labels: Vec<Option<String>> = Vec::new();
    for k in lists[0][base[0]..].iter().chain(lists[1][base[1]..].iter()) {
        let l = cfg
            .extras
            .iter()
            .flatten()
            .find(|e| &e.kind == k)
            .and_then(|e| e.label.clone());
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    parts.extend(labels.into_iter().flatten().filter(|l| !l.is_empty()));
    if !below.is_empty() {
        let names: Vec<String> = below
            .iter()
            .map(|k| {
                bspec
                    .and_then(|s| s.rooms.iter().find(|r| &r.kind == k))
                    .and_then(|r| r.label.clone())
                    .unwrap_or_else(|| format!("a {k}"))
            })
            .collect();
        parts.push(format!("a basement with {}", list_of(&names)));
    }
    let description = format!(
        "A {}{} with {}.",
        if two { "two-storey " } else { "" },
        cls.label,
        list_of(&parts)
    );
    description
}

/// A placed thing as a layout lists it.
fn placement(o: &Placed) -> Placement {
    Placement {
        def: o.def.clone(),
        x: o.x,
        z: o.z,
        rot: o.rot,
        turn: o.turn,
        offset: o.offset,
        plot: None,
    }
}

fn planned(rooms: &[Room]) -> Vec<PlannedRoom> {
    rooms
        .iter()
        .map(|r| PlannedRoom {
            kind: r.kind.clone(),
            x: r.r.x,
            z: r.r.z,
            w: r.r.w,
            d: r.r.d,
        })
        .collect()
}

/// A lot cut to fit `house` (lot coordinates, its front yard before it): garden behind it in proportion to its
/// depth, a little beside it, and room for the driveway on the side away from the front door; a house in a row
/// (`row`), `ROW_GAP` beside it on its +x side only. `x`: where the lot starts.
pub fn fit_lot(spec: &GardenSpec, rng: &mut Rng, house: &Rect, door_x: f64, row: bool) -> LotCut {
    if row {
        let share = spec.back[0] + rng() * (spec.back[1] - spec.back[0]);
        let back = spec
            .back_min
            .max(spec.back_max.min(js::round(house.d * share)));
        return LotCut {
            x: house.x,
            width: house.w + ROW_GAP,
            depth: house.z + house.d + back,
        };
    }
    let (left, right) = if door_x < house.x + house.w / 2.0 {
        let l = between(rng, spec.side);
        (l, spec.drive.max(between(rng, spec.side)))
    } else {
        let l = spec.drive.max(between(rng, spec.side));
        (l, between(rng, spec.side))
    };
    let share = spec.back[0] + rng() * (spec.back[1] - spec.back[0]);
    let back = spec
        .back_min
        .max(spec.back_max.min(js::round(house.d * share)));
    LotCut {
        x: house.x - left,
        width: left + house.w + right,
        depth: house.z + house.d + back,
    }
}

/// `a, b and c`.
fn list_of(parts: &[String]) -> String {
    match parts.len() {
        0 => "undefined".into(),
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::flats::{
        FlatsZone, flats_for, flats_over_for, flats_template, floors_for, place_floors, turner,
    };
    use crate::housegen_types::object_infos;
    use crate::town_types::Templates;
    use client_base::content_index::Content;
    use client_base::testing;
    use serde_json::{Value, json};
    use std::sync::OnceLock;

    /// The shipped content.
    pub(crate) fn content() -> &'static Content {
        static C: OnceLock<Content> = OnceLock::new();
        C.get_or_init(|| Content::new(testing::merged_content()).unwrap())
    }

    /// The shipped house templates (houses.json, housegen.json) with the content's object infos and tiles (`templatesOf`).
    pub(crate) fn templates() -> Templates {
        let c = content();
        let mut t: Templates =
            serde_json::from_str(&testing::public_file("content/houses.json")).unwrap();
        t.r#gen =
            Some(serde_json::from_str(&testing::public_file("content/housegen.json")).unwrap());
        t.info = Some(object_infos(c));
        t.lamp_tiles = Some(c.lamp_tiles);
        t.window_tiles = Some(c.window_tiles);
        t
    }

    /// Keys sorted, `None` left out: the form the goldens hash.
    pub(crate) fn canon<T: serde::Serialize>(v: &T) -> String {
        js::stringify(&serde_json::to_value(v).unwrap())
    }

    /// FNV-1a 64 over the UTF-8 bytes, as hex (the goldens' hash).
    pub(crate) fn fnv(s: &str) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}")
    }

    pub(crate) fn goldens() -> &'static Value {
        crate::bless::file("houses.json", include_str!("../goldens/houses.json"))
    }

    /// Each item's hash against the golden's.
    pub(crate) struct Check {
        bad: Vec<String>,
    }

    impl Check {
        pub(crate) fn new() -> Check {
            Check { bad: vec![] }
        }
        pub(crate) fn hash<T: serde::Serialize>(&mut self, label: String, v: &T, want: &Value) {
            let s = canon(v);
            if crate::bless::held(fnv(&s).into(), want).is_err() {
                self.bad.push(label);
            }
        }
        pub(crate) fn done(self) {
            crate::bless::done();
            assert!(
                self.bad.is_empty(),
                "{} differ from the golden, first: {:?}",
                self.bad.len(),
                &self.bad[..self.bad.len().min(8)]
            );
        }
    }

    pub(crate) fn residents(who: &str) -> Option<Furnishing> {
        let r = |couples, adults, children, babies, stages: &[&str]| {
            Some(Furnishing::Residents(Residents {
                couples,
                adults,
                children,
                babies,
                stages: (!stages.is_empty())
                    .then(|| stages.iter().map(|s| s.to_string()).collect()),
            }))
        };
        match who {
            "empty" => None,
            "couple" => r(1.0, 0.0, 0.0, 0.0, &[]),
            "friends" => r(0.0, 2.0, 0.0, 0.0, &[]),
            "family" => r(1.0, 0.0, 2.0, 0.0, &["child", "child"]),
            "teenager" => r(1.0, 0.0, 1.0, 0.0, &["teen"]),
            "baby" => r(1.0, 1.0, 3.0, 1.0, &["child", "teen", "child"]),
            "shell" => Some(Furnishing::Shell),
            other => panic!("no household {other}"),
        }
    }

    fn garden(v: &Value) -> Option<GardenSize> {
        serde_json::from_value(v.clone()).ok()
    }

    // Every house of the golden (each lot size but the farm's, 20 seeds, seven households, garden sizes, no garden),
    // to the last bit.
    #[test]
    fn houses_match_the_goldens() {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let mut check = Check::new();
        for case in goldens()["houses"].as_array().unwrap() {
            let size = case["size"].as_str().unwrap();
            let seed = case["seed"].as_f64().unwrap();
            let lot = *t.lot_sizes.as_ref().unwrap().get(size).unwrap();
            let g = garden(&case["garden"]);
            let who = case["who"].as_str().unwrap();
            let h = generate_house(
                cfg,
                info,
                lot,
                t.plot.width,
                size,
                seed,
                t.lamp_tiles.unwrap(),
                t.window_tiles.unwrap(),
                residents(who).as_ref(),
                g,
            );
            let gname = g.map_or("undefined", garden_name);
            check.hash(
                format!("house {size} {seed} {gname} {who}"),
                &h,
                &case["hash"],
            );
        }
        check.done();
    }

    // Every building of flats, flats over a place and place with floors of the golden, bare and lived in.
    #[test]
    fn flats_match_the_goldens() {
        let t = templates();
        let mut check = Check::new();
        for case in goldens()["flats"].as_array().unwrap() {
            let id = case["id"].as_str().unwrap();
            let who: Vec<Option<Furnishing>> = case["who"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| match w {
                    Value::String(s) if s == "shell" => Some(Furnishing::Shell),
                    w => Some(Furnishing::Residents(
                        serde_json::from_value(w.clone()).unwrap(),
                    )),
                })
                .collect();
            let label = if who.is_empty() {
                format!("flats {id}")
            } else {
                format!("flats {id} lived")
            };
            check.hash(label, &flats_template(&t, id, &who), &case["hash"]);
        }
        for case in goldens()["floors"].as_array().unwrap() {
            let id = case["id"].as_str().unwrap();
            check.hash(format!("floors {id}"), &place_floors(&t, id), &case["hash"]);
        }
        check.done();
        // The slots a town takes, drawn as it draws them.
        for (zone, slots) in [(FlatsZone::Centre, 5.0), (FlatsZone::Town, 6.0)] {
            let mut m = mulberry32(slots);
            let rand: &mut Rng = &mut || m.next();
            let want: Vec<&Value> = goldens()["slots"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| {
                    s["zone"]
                        == if zone == FlatsZone::Centre {
                            "centre"
                        } else {
                            "town"
                        }
                })
                .collect();
            for w in want {
                let s = flats_for(&t, zone, rand).unwrap();
                let w = &w["slot"];
                let check = |what: &str, got: Value| crate::bless::check(what, got, &w[what]);
                check("template", json!(s.template));
                check("name", json!(s.name));
                check("w", json!(s.w));
                check("d", json!(s.d));
                check("dress", json!(s.dress));
            }
        }
        let f = &goldens()["floorsFor"];
        crate::bless::check(
            "floorsFor",
            json!(floors_for(&t, "officeSuite", "office", 3.0, &mut {
                let mut m = mulberry32(3.0);
                move || m.next()
            })),
            &f["id"],
        );
        crate::bless::check(
            "flatsOver",
            json!(flats_over_for(&t, "cafeSmall", 3.0, &mut {
                let mut m = mulberry32(9.0);
                move || m.next()
            })),
            &f["over"],
        );
        crate::bless::done();
    }

    // `turner`, as flats and the sample turn plots.
    #[test]
    fn turner_matches_the_golden() {
        for (facing, want) in goldens()["turned"].as_array().unwrap().iter().enumerate() {
            let turn = turner(3.0, 5.0, 12.0, 9.0, facing as u8);
            let r = crate::town_types::Rect {
                x: 1.0,
                z: 2.0,
                w: 9.4,
                d: 3.0,
                look: None,
            };
            let o = Placement {
                def: "sofa".into(),
                x: 2.0,
                z: 3.0,
                rot: 1.0,
                turn: Some(15.0),
                offset: Some([12.0, -7.0]),
                plot: None,
            };
            let got = serde_json::json!({
                "facing": facing,
                "point": turn.point([2.5, 1.5]),
                "rect": turn.rect(&r),
                "wall": turn.wall(&[1.0, 2.0, 6.0, 2.0], 22.0),
                "edges": [turn.edge(&Door { x: 2.0, z: 3.0, axis: Axis::X }, 0.0), turn.edge(&Door { x: 4.0, z: 1.0, axis: Axis::Z }, 22.0)],
                "place": turn.place(&o, &|_| [2.0, 1.0], 22.0),
            });
            crate::bless::check(&format!("facing {facing}"), got, want);
        }
        crate::bless::done();
    }

    #[test]
    fn beside_tiles_are_reached_through_unit_edges() {
        let around = unit_edges::beside_tiles(2.0, 3.0);
        assert_eq!((around[0].0, around[0].1), (3.0, 3.0));
        assert_eq!(around[0].2, Edge::v(3.0, 3.0));
        assert_eq!(around[3].2, Edge::h(2.0, 3.0));
    }
}
