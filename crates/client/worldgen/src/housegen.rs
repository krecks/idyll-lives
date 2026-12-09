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

// ---- floor plans ------------------------------------------------------------------------

/// How much more floor the rooms may take than a storey has: room for the plan to fall into rectangles.
const ROOM_SLACK: f64 = 1.2;
/// How much more floor than its rooms' least a storey needs to fall into rooms at all.
const LEAST_SLACK: f64 = 1.4;

/// The most a room of this kind may measure, `[short side, long side]`.
fn cap(cfg: &HouseGenConfig, k: &str) -> [f64; 2] {
    cfg.rooms
        .get(k)
        .and_then(|s| s.max_side)
        .unwrap_or([f64::INFINITY, f64::INFINITY])
}

fn cap_area(cfg: &HouseGenConfig, k: &str) -> f64 {
    let [a, b] = cap(cfg, k);
    a * b
}

fn min_side(cfg: &HouseGenConfig, k: &str) -> f64 {
    cfg.rooms
        .get(k)
        .expect("a room kind with a recipe")
        .min_side
}

fn weight(cfg: &HouseGenConfig, k: &str) -> f64 {
    cfg.rooms.get(k).expect("a room kind with a recipe").weight
}

/// Whether a room of kind `k` may measure `w` by `d`.
fn fits(cfg: &HouseGenConfig, k: &str, w: f64, d: f64) -> bool {
    let [a, b] = cap(cfg, k);
    w.min(d) >= min_side(cfg, k) && w.min(d) <= a && w.max(d) <= b
}

/// Splits `rect` among `kinds` (a guillotine plan) so that `doors` can join the rooms; None if they don't fit.
fn floor_plan(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    rect: Rect,
    kinds: &[String],
    doors: &mut dyn FnMut(&mut Floor, &mut Rng) -> bool,
) -> Option<Floor> {
    for _ in 0..60 {
        let order = shuffle(rng, kinds.to_vec());
        if let Some(rooms) = split(cfg, rng, rect, &order) {
            let mut floor = Floor::new(rooms);
            walls(&mut floor);
            if doors(&mut floor, rng) {
                return Some(floor);
            }
        }
    }
    None
}

fn split(cfg: &HouseGenConfig, rng: &mut Rng, r: Rect, kinds: &[String]) -> Option<Vec<Room>> {
    if kinds.len() == 1 {
        return fits(cfg, &kinds[0], r.w, r.d).then(|| {
            vec![Room {
                r,
                kind: kinds[0].clone(),
            }]
        });
    }
    // Two groups, as even by wanted floor as a random cut allows.
    let at = 1 + (rng() * (kinds.len() - 1) as f64).floor() as usize;
    let (a, b) = kinds.split_at(at);
    let wt = |ks: &[String]| ks.iter().fold(0.0, |n, k| n + weight(cfg, k));
    let share = wt(a) / (wt(a) + wt(b));
    let most = |ks: &[String]| ks.iter().fold(0.0, |n, k| n + cap_area(cfg, k));
    // How long a group's side of the cut may be, `across` the other way: a room alone, as long as it may measure.
    let span = |ks: &[String], across: f64, len: f64| -> [f64; 2] {
        let lo = ks
            .iter()
            .map(|k| min_side(cfg, k))
            .fold(f64::NEG_INFINITY, f64::max);
        if ks.len() > 1 {
            return [lo, len.min((most(ks) / across).floor())];
        }
        let [c0, c1] = cap(cfg, &ks[0]);
        if across < lo || across > c1 {
            [1.0, 0.0]
        } else {
            [lo, if across > c0 { c0 } else { c1 }]
        }
    };
    // Cut across the longer side mostly; the other way if that can't work.
    let first = if r.w > r.d { rng() < 0.8 } else { rng() < 0.2 };
    for along_x in [first, !first] {
        let len = if along_x { r.w } else { r.d };
        let across = if along_x { r.d } else { r.w };
        let [a_lo, a_hi] = span(a, across, len);
        let [b_lo, b_hi] = span(b, across, len);
        let lo = a_lo.max(len - b_hi);
        let hi = a_hi.min(len - b_lo);
        if lo > hi {
            continue;
        }
        let cut = lo.max(hi.min(js::round(len * share + (rng() - 0.5) * 1.5)));
        let (ra, rb) = if along_x {
            (
                Rect { w: cut, ..r },
                Rect {
                    x: r.x + cut,
                    w: r.w - cut,
                    ..r
                },
            )
        } else {
            (
                Rect { d: cut, ..r },
                Rect {
                    z: r.z + cut,
                    d: r.d - cut,
                    ..r
                },
            )
        };
        let left = split(cfg, rng, ra, a);
        let right = if left.is_some() {
            split(cfg, rng, rb, b)
        } else {
            None
        };
        if let (Some(mut l), Some(rr)) = (left, right) {
            l.extend(rr);
            return Some(l);
        }
    }
    None
}

/// Walls around every room (shared walls once).
fn walls(f: &mut Floor) {
    for i in 0..f.rooms.len() {
        let r = f.rooms[i].r;
        let mut x = r.x;
        while x < r.x + r.w {
            f.edges.set(Edge::h(x, r.z), EdgeKind::Wall);
            f.edges.set(Edge::h(x, r.z + r.d), EdgeKind::Wall);
            x += 1.0;
        }
        let mut z = r.z;
        while z < r.z + r.d {
            f.edges.set(Edge::v(r.x, z), EdgeKind::Wall);
            f.edges.set(Edge::v(r.x + r.w, z), EdgeKind::Wall);
            z += 1.0;
        }
    }
}

/// Edges two rooms share (unit edges).
fn shared(a: &Rect, b: &Rect) -> Vec<Edge> {
    let mut out = Vec::new();
    if a.x + a.w == b.x || b.x + b.w == a.x {
        let x = if a.x + a.w == b.x { b.x } else { a.x };
        let mut z = a.z.max(b.z);
        while z < (a.z + a.d).min(b.z + b.d) {
            out.push(Edge::v(x, z));
            z += 1.0;
        }
    }
    if a.z + a.d == b.z || b.z + b.d == a.z {
        let z = if a.z + a.d == b.z { b.z } else { a.z };
        let mut x = a.x.max(b.x);
        while x < (a.x + a.w).min(b.x + b.w) {
            out.push(Edge::h(x, z));
            x += 1.0;
        }
    }
    out
}

/// The tiles on both sides of an edge.
fn sides(e: Edge) -> [[f64; 2]; 2] {
    let (x, z) = (e.xf(), e.zf());
    if e.h {
        [[x, z - 1.0], [x, z]]
    } else {
        [[x - 1.0, z], [x, z]]
    }
}

/// Puts a door on one of `edges` (not at a corner where possible) and keeps its tiles clear.
fn door(f: &mut Floor, rng: &mut Rng, edges: &[Edge]) -> bool {
    if edges.is_empty() {
        return false;
    }
    let inner = if edges.len() > 2 {
        &edges[1..edges.len() - 1]
    } else {
        edges
    };
    let e = *pick(rng, inner);
    f.edges.set(e, EdgeKind::Door);
    for [x, z] in sides(e) {
        f.keep.insert(key(x, z));
    }
    true
}

const PUBLIC: [&str; 4] = ["entry", "living", "kitchen", "dining"];

/// The front door, from the street into the entrance hall (false if the house has one that isn't on the street) or
/// the living room, else the kitchen or the dining room; never a bedroom or a bathroom.
fn front_door(f: &mut Floor, house: &Rect, rng: &mut Rng) -> bool {
    let facing = |r: &Room| r.r.z == house.z && r.r.w >= 2.0;
    if f.rooms.iter().any(|r| r.kind == "entry" && !facing(r)) {
        return false;
    }
    let Some(entry) = PUBLIC
        .iter()
        .find_map(|k| f.rooms.iter().find(|r| r.kind == *k && facing(r)))
        .map(|r| r.r)
    else {
        return false;
    };
    let edges: Vec<Edge> = (0..entry.w as i32)
        .map(|i| Edge::h(entry.x + i as f64, house.z))
        .collect();
    door(f, rng, &edges)
}

/// Doors so every room can be reached: a tree from the entrance, the living room its hub where possible, nobody
/// walking through a bathroom, a laundry or a bedroom (but into its own bathroom), a bathroom never off the room the
/// front door opens into and off the kitchen only if nothing else will do. False if some room can't be reached.
fn connect(f: &mut Floor, rng: &mut Rng, open_plan: bool) -> bool {
    let first = f
        .edges
        .iter()
        .find(|&(_, k)| k == EdgeKind::Door)
        .map(|(e, _)| e)
        .expect("connect: a front door");
    let entry = f
        .rooms
        .iter()
        .position(|r| sides(first).iter().any(|&[x, z]| inside(&r.r, x, z)))
        .expect("connect: a room inside the front door");
    let mut reached: Vec<usize> = vec![entry];
    let mut is_reached = vec![false; f.rooms.len()];
    is_reached[entry] = true;
    // Open plan: kitchen and living room as one space (their shared wall goes).
    if open_plan {
        let k = f.rooms.iter().find(|r| r.kind == "kitchen");
        let l = f.rooms.iter().find(|r| r.kind == "living");
        let wall = match (k, l) {
            (Some(k), Some(l)) => shared(&k.r, &l.r),
            _ => vec![],
        };
        if wall.len() >= 2 {
            let mut open = HashSet::new();
            for e in wall {
                f.edges.delete(e);
                for [x, z] in sides(e) {
                    f.keep.insert(key(x, z));
                    open.insert(key(x, z));
                }
            }
            f.open = Some(open);
        }
    }
    while reached.len() < f.rooms.len() {
        let mut best: Option<(usize, Vec<Edge>, f64)> = None;
        for &from in &reached {
            for to in 0..f.rooms.len() {
                if is_reached[to] {
                    continue;
                }
                let (fr, tr) = (&f.rooms[from], &f.rooms[to]);
                let edges = shared(&fr.r, &tr.r);
                if edges.is_empty() {
                    continue;
                }
                let open = edges.iter().all(|&e| !f.edges.has(e));
                // Nobody walks through a bathroom or a laundry, nor a bedroom but into its own bathroom.
                if (tr.kind == "bathroom" && from == entry)
                    || fr.kind == "bathroom"
                    || fr.kind == "laundry"
                    || (fr.kind == "bedroom" && tr.kind != "bathroom")
                {
                    continue;
                }
                let hub = if fr.kind == "living" {
                    5.0
                } else if PUBLIC.contains(&fr.kind.as_str()) {
                    2.0
                } else {
                    0.0
                };
                let kitchen = if tr.kind == "bathroom" && fr.kind == "kitchen" {
                    -4.0
                } else {
                    0.0
                };
                let score = (if open { 10.0 } else { 0.0 }) + hub + kitchen + rng();
                if best.as_ref().is_none_or(|b| score > b.2) {
                    best = Some((
                        to,
                        edges.into_iter().filter(|&e| f.edges.has(e)).collect(),
                        score,
                    ));
                }
            }
        }
        let Some((to, edges, _)) = best else {
            return false;
        };
        if !edges.is_empty() {
            door(f, rng, &edges);
        }
        reached.push(to);
        is_reached[to] = true;
    }
    true
}

/// A second way out, into the back garden: a door in the back wall of the living room (else the dining room, else
/// the kitchen), clear of the stairs and the corners, leaving the room outside wall for two windows at least (else
/// one, the door at a corner if need be). With no such room at the back, in one's side wall (its back half if it can
/// be). None if no shared room will do.
fn garden_door(f: &mut Floor, house: &Rect, rng: &mut Rng) {
    let back = house.z + house.d;
    let kept = |f: &Floor, e: Edge| {
        f.edges.is(e, EdgeKind::Wall)
            && !sides(e).iter().any(|&[x, z]| f.taken.contains(&key(x, z)))
    };
    let along =
        |n: f64, e: &dyn Fn(f64) -> Edge| (0..n as i32).map(|i| e(i as f64)).collect::<Vec<_>>();
    // A room's outside walls (towards the street, the back, the left, the right), unit edges in order.
    let walls_of = |r: &Rect| -> [Vec<Edge>; 4] {
        [
            if r.z == house.z {
                along(r.w, &|i| Edge::h(r.x + i, house.z))
            } else {
                vec![]
            },
            if r.z + r.d == back {
                along(r.w, &|i| Edge::h(r.x + i, back))
            } else {
                vec![]
            },
            if r.x == house.x {
                along(r.d, &|i| Edge::v(house.x, r.z + i))
            } else {
                vec![]
            },
            if r.x + r.w == house.x + house.w {
                along(r.d, &|i| Edge::v(house.x + house.w, r.z + i))
            } else {
                vec![]
            },
        ]
    };
    // Where a door may go along `wall` (not at its ends unless `corners`; along a side, its back half only if `half`).
    let spots = |f: &Floor, wall: &[Edge], corners: bool, half: bool| -> Vec<Edge> {
        wall.iter()
            .enumerate()
            .filter(|&(i, &e)| {
                kept(f, e)
                    && (corners || wall.len() <= 2 || (i > 0 && i < wall.len() - 1))
                    && (!half || e.zf() >= house.z + house.d / 2.0)
            })
            .map(|(_, &e)| e)
            .collect()
    };
    let passes = [
        (false, 2.0, false, false),
        (true, 1.0, false, false),
        (false, 1.0, true, true),
        (false, 1.0, true, false),
    ];
    for (corners, windows, side, half) in passes {
        for kind in ["living", "dining", "kitchen"] {
            let rooms: Vec<Rect> = f
                .rooms
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| r.r)
                .collect();
            for r in rooms {
                let all = walls_of(&r);
                let free = all.iter().flatten().filter(|&&e| kept(f, e)).count();
                let ws: Vec<&Vec<Edge>> = if side {
                    vec![&all[2], &all[3]]
                } else {
                    vec![&all[1]]
                };
                let edges: Vec<Edge> = ws
                    .into_iter()
                    .flat_map(|w| spots(f, w, corners, half))
                    .collect();
                if (free as f64) - 1.0 < windows || edges.is_empty() {
                    continue;
                }
                let e = *pick(rng, &edges);
                door(f, rng, &[e]);
                return;
            }
        }
    }
}

fn has_open_plan(f: &Floor) -> bool {
    let k = f.rooms.iter().find(|r| r.kind == "kitchen");
    let l = f.rooms.iter().find(|r| r.kind == "living");
    match (k, l) {
        (Some(k), Some(l)) => {
            let s = shared(&k.r, &l.r);
            !s.is_empty() && s.iter().all(|&e| !f.edges.has(e))
        }
        _ => false,
    }
}

/// Rooms the stairs may go up from.
const STAIR_ROOMS: [&str; 3] = ["living", "entry", "dining"];
/// Rooms the stairs down to the basement may start in (a kitchen too, if none of those has room).
const DOWN_ROOMS: [&str; 4] = ["living", "entry", "dining", "kitchen"];

/// The stairs' length (tiles).
fn stair_len(cfg: &HouseGenConfig, info: Info) -> f64 {
    info.footprint(&cfg.stairs).map_or(4.0, |f| f[1])
}

/// Stairs along an outside wall of the living room, the entrance hall or the dining room (climbing away from the
/// street), and the storey above: a hall over the stairs, the other rooms in a row off it, each with a door; on a
/// floor too wide for that, a corridor from the hall across the floor with rooms either side.
fn upper_floor(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    house: &Rect,
    g: &mut Floor,
    kinds: &[String],
) -> Option<Floor> {
    let len = stair_len(cfg, info);
    let mut spots: Vec<(f64, Rect)> = Vec::new();
    let stair_rooms: Vec<Rect> = g
        .rooms
        .iter()
        .filter(|r| STAIR_ROOMS.contains(&r.kind.as_str()))
        .map(|r| r.r)
        .collect();
    for room in shuffle(rng, stair_rooms) {
        for c in shuffle(rng, vec![house.x, house.x + house.w - 1.0]) {
            if c >= room.x && c < room.x + room.w {
                spots.push((c, room));
            }
        }
    }
    for (c, room) in spots {
        let mut z = room.z + room.d - len + 1.0;
        while z > room.z + 1.0 {
            z -= 1.0;
            let tiles: Vec<Tile> = (0..len as i32).map(|i| key(c, z + i as f64)).collect();
            let foot = key(c, z - 1.0);
            if tiles.iter().chain([&foot]).any(|t| g.keep.contains(t)) {
                continue;
            }
            let landing = z + len;
            // The hall upstairs: the stairs' column and the one beside it, the whole depth.
            let left = c == house.x;
            let hall = Rect::new(if left { c } else { c - 1.0 }, house.z, 2.0, house.d);
            if landing >= house.z + house.d {
                continue;
            }
            let rest = if left {
                Rect::new(c + 2.0, house.z, house.w - 2.0, house.d)
            } else {
                Rect::new(house.x, house.z, house.w - 2.0, house.d)
            };
            let Some(mut up) = off_hall(cfg, rng, hall, rest, kinds, false, None) else {
                continue;
            };
            // Stairs below, their stairwell and landing above.
            g.push(placed(&cfg.stairs, c, z, 2.0), Some(vec![[c, z - 1.0]]));
            for t in tiles.iter().chain([&foot]) {
                g.keep.insert(*t);
            }
            g.taken.extend(tiles.iter().copied());
            up.taken.extend(tiles.iter().copied());
            up.keep.insert(key(c, landing));
            let mut zz = house.z;
            while zz < house.z + house.d {
                up.keep
                    .insert(key(if left { c + 1.0 } else { c - 1.0 }, zz));
                zz += 1.0;
            }
            return Some(up);
        }
    }
    None
}

/// A floor of `hall` with rooms of `kinds` in `rest` beside it, each with a door off the hall (or off a corridor
/// from it across `rest`: see `upper_rooms`); the hall and the corridor are one space. `across`: the hall runs along
/// x. None if the rooms don't fit.
fn off_hall(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    hall: Rect,
    rest: Rect,
    kinds: &[String],
    across: bool,
    door_ok: Option<&dyn Fn(Edge) -> bool>,
) -> Option<Floor> {
    let turn = |r: Rect| {
        if across {
            Rect::new(r.z, r.x, r.d, r.w)
        } else {
            r
        }
    };
    let (rooms, corridor) = upper_rooms(cfg, rng, turn(rest), kinds)?;
    let rooms: Vec<Room> = rooms
        .into_iter()
        .map(|r| Room {
            r: turn(r.r),
            kind: r.kind,
        })
        .collect();
    let corridor = corridor.map(turn);
    let mut all = vec![Room {
        r: hall,
        kind: "hall".into(),
    }];
    if let Some(c) = corridor {
        all.push(Room {
            r: c,
            kind: "hall".into(),
        });
    }
    all.extend(rooms.iter().cloned());
    let mut f = Floor::new(all);
    walls(&mut f);
    if let Some(c) = corridor {
        for e in shared(&hall, &c) {
            f.edges.delete(e);
        }
    }
    for r in &rooms {
        let along = corridor.map(|c| shared(&c, &r.r)).filter(|s| !s.is_empty());
        let edges = along.unwrap_or_else(|| shared(&hall, &r.r));
        let edges: Vec<Edge> = match door_ok {
            Some(ok) => edges.into_iter().filter(|&e| ok(e)).collect(),
            None => edges,
        };
        if !door(&mut f, rng, &edges) {
            return None;
        }
    }
    Some(f)
}

/// How many basement plans (`off_hall`) are tried at most: for one place of the stairs, and in all.
const BASEMENT_TRIES: [usize; 2] = [40, 400];

/// A basement under the house: stairs down from a ground-floor room (the living room, the entrance hall or the
/// dining room; else the kitchen), along one of its walls, climbing either way, their top and landing in the room.
/// Below, a hall two tiles wide holding the stairs and the rooms of `kinds` off it; furnished here. None if it
/// doesn't fit.
#[allow(clippy::too_many_arguments)]
fn basement_floor(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    house: &Rect,
    g: &mut Floor,
    kinds: &[String],
    has: &HashSet<String>,
    lamp_tiles: f64,
    fit: &Fit,
) -> Option<Floor> {
    let len = stair_len(cfg, info);
    // Sizes the rooms fill side by side along the hall, each across the whole width.
    let longest = |k: &str, w: f64| {
        let [a, b] = cap(cfg, k);
        if w < min_side(cfg, k) || w > b {
            0.0
        } else if w > a {
            a
        } else {
            b
        }
    };
    let could = |w: f64, d: f64| {
        kinds.iter().all(|k| longest(k, w) >= min_side(cfg, k))
            && d >= kinds.iter().fold(0.0, |n, k| n + min_side(cfg, k))
            && d <= kinds.iter().fold(0.0, |n, k| n + longest(k, w))
    };
    let spots = stair_spots(rng, house, g);
    let mut total = 0;
    for StairSpot {
        across,
        u,
        first,
        room,
        ..
    } in spots
    {
        let at = |a: f64, b: f64| if across { [b, a] } else { [a, b] };
        let turn = |r: Rect| {
            if across {
                Rect::new(r.z, r.x, r.d, r.w)
            } else {
                r
            }
        };
        let (rr, hh) = (turn(room.r), turn(*house));
        let starts: Vec<f64> = (0..((rr.d - len + 1.0).max(0.0)) as i32)
            .map(|i| rr.z + i as f64)
            .collect();
        for v in shuffle(rng, starts) {
            for up in shuffle(rng, vec![true, false]) {
                // Climbing towards higher `v` (the foot before the steps, the landing past them), or lower.
                let lv = if up { v + len } else { v - 1.0 };
                let foot = if up { v - 1.0 } else { v + len };
                if !inside(&rr, u, lv) || foot < hh.z || foot >= hh.z + hh.d {
                    continue;
                }
                let well: Vec<Tile> = (0..len as i32)
                    .map(|i| {
                        let [x, z] = at(u, v + i as f64);
                        key(x, z)
                    })
                    .collect();
                let [lx, lz] = at(u, lv);
                let landing = key(lx, lz);
                if well
                    .iter()
                    .chain([&landing])
                    .any(|t| g.keep.contains(t) || g.taken.contains(t))
                {
                    continue;
                }
                // The room above stays walkable round the stairwell, to its landing.
                g.taken.extend(well.iter().copied());
                g.keep.insert(landing);
                let open = reachable(g, &room.r);
                for t in &well {
                    g.taken.remove(t);
                }
                g.keep.remove(&landing);
                if !open {
                    continue;
                }
                // The rooms beside the hall, under the house (the biggest that work).
                let wide = if first {
                    hh.x + hh.w - u - 2.0
                } else {
                    u - 1.0 - hh.x
                };
                let (top, bottom) = (v.min(foot), (v + len - 1.0).max(foot));
                struct Size {
                    z: f64,
                    d: f64,
                    w: f64,
                    hz: f64,
                    hd: f64,
                    score: f64,
                }
                let mut sizes: Vec<Size> = Vec::new();
                let mut z0 = hh.z;
                while z0 < hh.z + hh.d {
                    let mut z1 = z0 + 1.0;
                    while z1 <= hh.z + hh.d {
                        let (hz, hd) = (z0.min(top), z1.max(bottom + 1.0) - z0.min(top));
                        let mut w = 2.0;
                        while w <= wide {
                            if could(w, z1 - z0) {
                                sizes.push(Size {
                                    z: z0,
                                    d: z1 - z0,
                                    w,
                                    hz,
                                    hd,
                                    score: w * (z1 - z0) - (hd - (z1 - z0)) + rng(),
                                });
                            }
                            w += 1.0;
                        }
                        z1 += 1.0;
                    }
                    z0 += 1.0;
                }
                sizes.sort_by(|a, b| cmp_desc(a.score, b.score));
                for (t, size) in sizes.iter().enumerate() {
                    if t >= BASEMENT_TRIES[0] || total >= BASEMENT_TRIES[1] {
                        break;
                    }
                    total += 1;
                    let hall = turn(Rect::new(
                        if first { u } else { u - 1.0 },
                        size.hz,
                        2.0,
                        size.hd,
                    ));
                    let rest = turn(Rect::new(
                        if first { u + 2.0 } else { u - 1.0 - size.w },
                        size.z,
                        size.w,
                        size.d,
                    ));
                    let Some(mut b) = off_hall(cfg, rng, hall, rest, kinds, across, None) else {
                        continue;
                    };
                    // The stairs as placed: their corner, turned to climb the right way.
                    let [x, z] = at(u, v);
                    let rot = if across {
                        if up { 3.0 } else { 1.0 }
                    } else if up {
                        2.0
                    } else {
                        0.0
                    };
                    b.push(placed(&cfg.stairs, x, z, rot), Some(vec![at(u, foot)]));
                    b.taken.extend(well.iter().copied());
                    let [fx, fz] = at(u, foot);
                    b.keep.insert(key(fx, fz));
                    let mut s = size.hz;
                    while s < size.hz + size.hd {
                        let [kx, kz] = at(if first { u + 1.0 } else { u - 1.0 }, s);
                        b.keep.insert(key(kx, kz));
                        s += 1.0;
                    }
                    if !furnish(cfg, info, rng, &mut b, has, lamp_tiles, fit) {
                        continue;
                    }
                    // The stairwell above, and its landing.
                    g.taken.extend(well.iter().copied());
                    g.keep.insert(landing);
                    g.well = Some(well.iter().copied().collect());
                    return Some(b);
                }
                if total >= BASEMENT_TRIES[1] {
                    return None;
                }
            }
        }
    }
    None
}

/// Where stairs down may go: along a wall of a ground-floor room, across or along it, at either end.
struct StairSpot {
    across: bool,
    u: f64,
    first: bool,
    room: Room,
    dark: bool,
}

/// The stairs' spots in the order to try them: shuffled, the kitchen and a room's only outside wall last.
fn stair_spots(rng: &mut Rng, house: &Rect, g: &Floor) -> Vec<StairSpot> {
    let mut spots: Vec<StairSpot> = Vec::new();
    let down: Vec<Room> = g
        .rooms
        .iter()
        .filter(|r| DOWN_ROOMS.contains(&r.kind.as_str()))
        .cloned()
        .collect();
    for room in shuffle(rng, down) {
        let r = room.r;
        // Its outside walls (towards the street, then clockwise).
        let out = [
            r.z == house.z,
            r.x + r.w == house.x + house.w,
            r.z + r.d == house.z + house.d,
            r.x == house.x,
        ];
        let only = out.iter().filter(|&&o| o).count() == 1;
        // Never there in a kitchen or living room open to the other (its windows light both).
        let opened = g
            .open
            .as_ref()
            .is_some_and(|o| o.iter().any(|&(x, z)| inside(&r, x as f64, z as f64)));
        for across in [false, true] {
            let (u0, n) = if across { (r.z, r.d) } else { (r.x, r.w) };
            let (low, high) = (
                only && out[if across { 0 } else { 3 }],
                only && out[if across { 2 } else { 1 }],
            );
            if !(low && opened) {
                spots.push(StairSpot {
                    across,
                    u: u0,
                    first: true,
                    room: room.clone(),
                    dark: low,
                });
            }
            if !(high && opened) {
                spots.push(StairSpot {
                    across,
                    u: u0 + n - 1.0,
                    first: false,
                    room: room.clone(),
                    dark: high,
                });
            }
        }
    }
    // The kitchen last (it wants its floor for an island), and a room's only outside wall only if nothing else will do.
    let mut spots = shuffle(rng, spots);
    spots.sort_by_key(|s| 2 * s.dark as i32 + (s.room.kind == "kitchen") as i32);
    spots
}

/// Descending by number, as `(a, b) => b - a` sorts (stable).
fn cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    (b - a)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Ascending by number, as `(a, b) => a - b` sorts (stable).
fn cmp_asc(a: f64, b: f64) -> std::cmp::Ordering {
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// The rooms upstairs besides the hall: a row of rooms the width of the floor, each off the hall; else a corridor
/// across the floor from the hall, a row of rooms on either side of it.
fn upper_rooms(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    rest: Rect,
    kinds: &[String],
) -> Option<(Vec<Room>, Option<Rect>)> {
    if let Some(plain) = row(cfg, rng, rest, kinds, false) {
        return Some((plain, None));
    }
    for cw in [1.0, 2.0, 3.0] {
        for tries in 0..8 {
            let da = ((rest.d - cw) / 2.0).floor() + (tries % 2) as f64;
            let a = Rect { d: da, ..rest };
            let b = Rect {
                z: rest.z + da + cw,
                d: rest.d - da - cw,
                ..rest
            };
            if a.d < 2.0 || b.d < 2.0 {
                continue;
            }
            // Rooms to the two sides by the floor they want.
            let mut sides: [Vec<String>; 2] = [vec![], vec![]];
            let mut want = [0.0, 0.0];
            for k in shuffle(rng, kinds.to_vec()) {
                let i = if want[0] <= want[1] { 0 } else { 1 };
                want[i] += weight(cfg, &k);
                sides[i].push(k);
            }
            if sides[0].is_empty() || sides[1].is_empty() {
                continue;
            }
            let Some(ra) = row(cfg, rng, a, &sides[0], true) else {
                continue;
            };
            if let Some(rb) = row(cfg, rng, b, &sides[1], true) {
                let mut rooms = ra;
                rooms.extend(rb);
                return Some((
                    rooms,
                    Some(Rect {
                        z: rest.z + da,
                        d: cw,
                        ..rest
                    }),
                ));
            }
        }
    }
    None
}

/// Rooms side by side in `r` (along x, else along z), each across the whole of it; None if they don't fit.
fn row(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    r: Rect,
    kinds: &[String],
    along_x: bool,
) -> Option<Vec<Room>> {
    let len = if along_x { r.w } else { r.d };
    let across = if along_x { r.d } else { r.w };
    // The most of the row a room may take, being `across` the other way.
    let longest = |k: &str| {
        let [a, b] = cap(cfg, k);
        if across > b {
            0.0
        } else if across > a {
            a
        } else {
            b
        }
    };
    if kinds
        .iter()
        .any(|k| across < min_side(cfg, k) || longest(k) < min_side(cfg, k))
    {
        return None;
    }
    for _ in 0..6 {
        let order = shuffle(rng, kinds.to_vec());
        let total = order.iter().fold(0.0, |n, k| n + weight(cfg, k));
        let mut rooms: Vec<Room> = Vec::new();
        let mut at = 0.0;
        for i in 0..order.len() {
            let (ms, wt) = (min_side(cfg, &order[i]), weight(cfg, &order[i]));
            let after = &order[i + 1..];
            let left = len - at;
            let rest_least = after.iter().fold(0.0, |n, k| n + min_side(cfg, k));
            let rest_most = after.iter().fold(0.0, |n, k| n + longest(k));
            let mut n = if i == order.len() - 1 {
                left
            } else {
                js::round((len * wt) / total)
            };
            n = ms
                .max(left - rest_most)
                .max(n.min(longest(&order[i])).min(left - rest_least));
            if n < ms || n > longest(&order[i]) || n > left - rest_least {
                break;
            }
            rooms.push(Room {
                r: if along_x {
                    Rect::new(r.x + at, r.z, n, r.d)
                } else {
                    Rect::new(r.x, r.z + at, r.w, n)
                },
                kind: order[i].clone(),
            });
            at += n;
        }
        if rooms.len() == order.len() && at == len {
            return Some(rooms);
        }
    }
    None
}

// ---- windows, furniture, garden ---------------------------------------------------------

/// Windows along each room's outside walls: one every so many tiles (`windows.spacing`), a bathroom one. A room
/// they leave short of daylight gets more on its outside walls, away from the others first, at a corner of the house
/// or beside a door if need be. Never in a door's place, nor where the stairs run along the wall, nor on a wall
/// `blind` says is no outside wall (a flat's wall to the stair hall).
fn windows(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    f: &mut Floor,
    house: &Rect,
    window_tiles: f64,
    blind: Option<&dyn Fn(Edge) -> bool>,
) {
    let outside = |e: Edge| {
        let (x, z) = (e.xf(), e.zf());
        if blind.is_some_and(|b| b(e)) {
            return false;
        }
        if e.h {
            (z == house.z || z == house.z + house.d) && x >= house.x && x < house.x + house.w
        } else {
            (x == house.x || x == house.x + house.w) && z >= house.z && z < house.z + house.d
        }
    };
    let along = |e: Edge| {
        if e.h {
            [Edge { x: e.x - 1, ..e }, Edge { x: e.x + 1, ..e }]
        } else {
            [Edge { z: e.z - 1, ..e }, Edge { z: e.z + 1, ..e }]
        }
    };
    // A plain wall not along the stairs, nor (`loose` 0) next to a door or at a corner of the house; `loose` 1
    // allows a corner, 2 a door beside it too.
    let free = |f: &Floor, e: Edge, loose: u8| {
        f.edges.is(e, EdgeKind::Wall)
            && !sides(e).iter().any(|&[x, z]| f.taken.contains(&key(x, z)))
            && !along(e).iter().any(|&n| {
                (loose < 2 && f.edges.is(n, EdgeKind::Door)) || (loose < 1 && !f.edges.has(n))
            })
    };
    for ri in 0..f.rooms.len() {
        let r = f.rooms[ri].clone();
        let spacing = between(rng, cfg.windows.spacing);
        let edges: Vec<Edge> = f
            .edges
            .iter()
            .filter(|&(e, k)| {
                k == EdgeKind::Wall
                    && outside(e)
                    && sides(e).iter().any(|&[x, z]| inside(&r.r, x, z))
            })
            .map(|(e, _)| e)
            .collect();
        let mut count = 0.0;
        for (i, &e) in edges.iter().enumerate() {
            if r.kind == "bathroom" && count >= 1.0 {
                continue;
            }
            if (i as f64 + (spacing / 2.0).floor()) % spacing != 0.0 {
                continue;
            }
            if !free(f, e, 0) {
                continue;
            }
            f.edges.set(e, EdgeKind::Window);
            count += 1.0;
        }
        // Daylight enough.
        let want =
            ((cfg.windows.daylight.unwrap_or(0.0) * r.r.w * r.r.d) / window_tiles.max(0.1)).ceil();
        for loose in [0, 1, 2] {
            while count < want {
                let spare: Vec<Edge> = edges
                    .iter()
                    .copied()
                    .filter(|&e| free(f, e, loose))
                    .collect();
                let Some(e) = spare
                    .iter()
                    .copied()
                    .find(|&e| !along(e).iter().any(|&n| f.edges.is(n, EdgeKind::Window)))
                    .or(spare.first().copied())
                else {
                    break;
                };
                f.edges.set(e, EdgeKind::Window);
                count += 1.0;
            }
        }
    }
}

/// A room furnished from `spec` as a room of `kind`.
#[derive(Clone, Debug)]
struct Plan {
    kind: String,
    spec: RoomSpec,
}

/// What the rooms of a house become for the people living in it: per room (floor id, room index), the recipes to
/// try in turn before its own (`plans`). `keep`: whether a thing belongs in the house.
struct Fit {
    plans: HashMap<(u32, usize), Vec<Plan>>,
    keep: Box<dyn Fn(&ObjectInfo) -> bool>,
    /// A shell: every room furnished as `shell_plan` has it.
    shell: bool,
}

/// Who sleeps where (config `residents`): the biggest bedrooms first, a couple's with a bed for two, an adult's with
/// any bed, a child's with a child's bed and toys; short of bedrooms, children share one, then adults; a bedroom
/// nobody sleeps in is a guest room or a room of another kind, as is a playroom in a home without children. An empty
/// house keeps its bedrooms as they are.
fn fit_for(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    rooms: &[(u32, usize, &Room)],
    furnishing: Option<&Furnishing>,
) -> Fit {
    let spec = cfg.residents.as_ref();
    let only = spec.map(|s| s.kids_only.clone());
    let for_kids = move |o: &ObjectInfo| {
        only.as_ref().is_some_and(|only| {
            only.categories
                .as_ref()
                .is_some_and(|c| c.iter().any(|c| c == o.category.as_deref().unwrap_or("")))
                || only
                    .groups
                    .as_ref()
                    .is_some_and(|g| g.iter().any(|g| g == o.group.as_deref().unwrap_or("")))
        })
    };
    let residents: Option<Residents> = match furnishing {
        Some(Furnishing::Shell) => {
            return Fit {
                plans: HashMap::new(),
                keep: Box::new(move |o| !for_kids(o)),
                shell: true,
            };
        }
        Some(Furnishing::Residents(r)) => Some(r.clone()),
        None => None,
    };
    let kids = residents
        .as_ref()
        .is_some_and(|r| r.children + r.babies > 0.0);
    // (No stages given: any child's.)
    let stages: Vec<Option<String>> = match residents
        .as_ref()
        .and_then(|r| r.stages.as_ref())
        .filter(|s| !s.is_empty())
    {
        Some(s) => s.iter().map(|s| Some(s.clone())).collect(),
        None => vec![None],
    };
    let keep = {
        let (residents, stages) = (residents.clone(), stages.clone());
        move |o: &ObjectInfo| {
            !for_kids(o)
                || residents.as_ref().is_some_and(|r| {
                    r.babies > 0.0
                        || (r.children > 0.0
                            && stages.iter().any(|s| usable_at(Some(o), s.as_deref())))
                })
        }
    };
    let mut fit = Fit {
        plans: HashMap::new(),
        keep: Box::new(keep),
        shell: false,
    };
    let Some(spec) = spec else {
        return fit;
    };
    let bedroom = cfg.rooms.get("bedroom");
    let bed_slot = bedroom.and_then(|b| {
        b.furniture.iter().position(|s| {
            s.one
                .iter()
                .any(|d| info.get(d).and_then(|o| o.group.as_deref()) == Some("beds"))
        })
    });
    // A bedroom with `n` of these beds (and `more` things besides).
    let with_beds = |beds: Option<&Vec<String>>, n: f64, more: &[Slot]| -> Option<Plan> {
        let (beds, bedroom, slot) = (beds.filter(|b| !b.is_empty())?, bedroom?, bed_slot?);
        let mut furniture: Vec<Slot> = bedroom
            .furniture
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i == slot {
                    Slot {
                        one: beds.clone(),
                        chance: None,
                        count: Some([n, n]),
                        opposite: None,
                        beside: None,
                        over: None,
                    }
                } else {
                    s.clone()
                }
            })
            .collect();
        furniture.extend(more.iter().cloned());
        Some(Plan {
            kind: "bedroom".into(),
            spec: RoomSpec {
                furniture,
                ..bedroom.clone()
            },
        })
    };
    let spare = |rng: &mut Rng, guest: bool| -> Option<Plan> {
        let weights: Record<f64> = spec
            .spare_room
            .entries()
            .filter(|(k, _)| {
                if *k == "guest" {
                    guest
                } else {
                    cfg.rooms.get(k).is_some()
                }
            })
            .map(|(k, w)| (k.to_string(), *w))
            .collect();
        match weigh(rng, &weights)? {
            k if k == "guest" => with_beds(Some(&spec.beds.single), 1.0, &[]),
            k => Some(Plan {
                spec: cfg.rooms.get(&k).unwrap().clone(),
                kind: k,
            }),
        }
    };
    let set = |fit: &mut Fit, r: (u32, usize), plans: Vec<Option<Plan>>| {
        fit.plans.insert(r, plans.into_iter().flatten().collect());
    };
    if !kids {
        for &(fid, i, r) in rooms {
            if r.kind == "playroom" {
                let p = spare(rng, false);
                set(&mut fit, (fid, i), vec![p]);
            }
        }
    }
    let Some(residents) = residents else {
        return fit;
    };
    let (sleepers, bedrooms) = sleepers_and_bedrooms(&residents, rooms);
    let toys: Vec<Slot> = spec.child_room.clone().unwrap_or_default();
    // Beds every child here may sleep in; none such, a single bed.
    let for_children = |beds: Option<&Vec<String>>| {
        beds.map(|b| {
            b.iter()
                .filter(|d| stages.iter().all(|s| usable_at(info.get(d), s.as_deref())))
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    let child = for_children(Some(&spec.beds.child));
    let child_beds = if child.as_ref().is_some_and(|c| !c.is_empty()) {
        child
    } else {
        for_children(Some(&spec.beds.single))
    };
    for (i, &(fid, ri, _)) in bedrooms.iter().enumerate() {
        let r = (fid, ri);
        match sleepers.get(i) {
            Some(Sleeper::Couple) => set(
                &mut fit,
                r,
                vec![with_beds(Some(&spec.beds.couple), 1.0, &[])],
            ),
            Some(Sleeper::Adults) => set(
                &mut fit,
                r,
                vec![
                    with_beds(Some(&spec.beds.single), 2.0, &[]),
                    with_beds(spec.beds.bunk.as_ref(), 1.0, &[]),
                ],
            ),
            Some(Sleeper::Children) => set(
                &mut fit,
                r,
                vec![
                    with_beds(child_beds.as_ref(), 2.0, &toys),
                    with_beds(for_children(spec.beds.bunk.as_ref()).as_ref(), 1.0, &toys),
                    with_beds(for_children(Some(&spec.beds.single)).as_ref(), 2.0, &[]),
                ],
            ),
            Some(Sleeper::Child) => set(
                &mut fit,
                r,
                vec![with_beds(child_beds.as_ref(), 1.0, &toys)],
            ),
            Some(Sleeper::Adult) => {}
            None => {
                let p = spare(rng, true);
                set(&mut fit, r, vec![p]);
            }
        }
    }
    fit
}

/// Who sleeps in a bedroom: alone, a couple, or two adults or children sharing.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sleeper {
    Couple,
    Adults,
    Children,
    Adult,
    Child,
}

/// The sleepers, paired up while short of bedrooms, in order of need, and the bedrooms biggest first.
fn sleepers_and_bedrooms<'a>(
    residents: &Residents,
    rooms: &[(u32, usize, &'a Room)],
) -> (Vec<Sleeper>, Vec<(u32, usize, &'a Room)>) {
    let mut sleepers: Vec<Sleeper> =
        std::iter::repeat_n(Sleeper::Couple, residents.couples as usize)
            .chain(std::iter::repeat_n(
                Sleeper::Adult,
                residents.adults as usize,
            ))
            .chain(std::iter::repeat_n(
                Sleeper::Child,
                residents.children as usize,
            ))
            .collect();
    let mut bedrooms: Vec<(u32, usize, &Room)> = rooms
        .iter()
        .filter(|(_, _, r)| r.kind == "bedroom")
        .copied()
        .collect();
    bedrooms.sort_by(|a, b| cmp_asc(b.2.r.w * b.2.r.d, a.2.r.w * a.2.r.d));
    // Two of `one` into a room for two.
    let pair = |sleepers: &mut Vec<Sleeper>, one: Sleeper, two: Sleeper| {
        let Some(i) = sleepers.iter().position(|&s| s == one) else {
            return false;
        };
        let Some(j) = sleepers
            .iter()
            .skip(i + 1)
            .position(|&s| s == one)
            .map(|j| j + i + 1)
        else {
            return false;
        };
        sleepers.remove(j);
        sleepers[i] = two;
        true
    };
    while sleepers.len() > bedrooms.len()
        && (pair(&mut sleepers, Sleeper::Child, Sleeper::Children)
            || pair(&mut sleepers, Sleeper::Adult, Sleeper::Adults))
    {}
    let order = [
        Sleeper::Couple,
        Sleeper::Adults,
        Sleeper::Children,
        Sleeper::Adult,
        Sleeper::Child,
    ];
    sleepers.sort_by_key(|s| order.iter().position(|o| o == s));
    (sleepers, bedrooms)
}

/// What `furnish` may take back: everything placed on the floor and the tiles it took.
#[derive(Clone)]
struct Snapshot {
    objects: Vec<Placed>,
    fronts: Vec<Option<Vec<[f64; 2]>>>,
    lows: Vec<Vec<Tile>>,
    taken: HashSet<Tile>,
    keep: HashSet<Tile>,
    layers: HashSet<(u8, Tile)>,
}

impl Snapshot {
    fn of(f: &Floor) -> Snapshot {
        Snapshot {
            objects: f.objects.clone(),
            fronts: f.fronts.clone(),
            lows: f.lows.clone(),
            taken: f.taken.clone(),
            keep: f.keep.clone(),
            layers: f.layers.clone(),
        }
    }
    fn back(&self, f: &mut Floor) {
        f.objects.clone_from(&self.objects);
        f.fronts.clone_from(&self.fronts);
        f.lows.clone_from(&self.lows);
        f.taken.clone_from(&self.taken);
        f.keep.clone_from(&self.keep);
        f.layers.clone_from(&self.layers);
    }
}

/// Furnishes each room (`furnish_room`), each with random numbers of its own, from its own recipe (so the house
/// works out the same for anyone), then again for who lives there (`fit`; `refit`). False if a piece that must come
/// doesn't fit.
fn furnish(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    f: &mut Floor,
    has: &HashSet<String>,
    lamp_tiles: f64,
    fit: &Fit,
) -> bool {
    let empty = Snapshot::of(f);
    let Some(seed) = furnish_own(cfg, info, rng, f, has, lamp_tiles) else {
        return false;
    };
    let own = Snapshot::of(f);
    refit(cfg, info, f, has, lamp_tiles, fit, seed, &empty, &own);
    true
}

/// `furnish`'s first part: every room from its own recipe, with numbers from `rng`'s next (returned, for `refit`);
/// None if a piece that must come doesn't fit.
fn furnish_own(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    f: &mut Floor,
    has: &HashSet<String>,
    lamp_tiles: f64,
) -> Option<f64> {
    let seed = seed_of(rng);
    for i in 0..f.rooms.len() {
        let r = f.rooms[i].clone();
        if r.kind == "hall" {
            lights(cfg, info, f, &r, lamp_tiles);
        } else if !furnish_room(
            cfg,
            info,
            &mut random(seed + i as f64),
            f,
            &r,
            cfg.rooms.get(&r.kind).expect("a room kind with a recipe"),
            has,
            lamp_tiles,
        ) {
            return None;
        }
    }
    Some(seed)
}

/// `furnish`'s second part: floor `f`, furnished from its rooms' own recipes (`own` puts it back so; `empty`, as it
/// was before), furnished again for who lives there (`fit`), with the numbers the first part drew (`seed`).
#[allow(clippy::too_many_arguments)]
fn refit(
    cfg: &HouseGenConfig,
    info: Info,
    f: &mut Floor,
    has: &HashSet<String>,
    lamp_tiles: f64,
    fit: &Fit,
    seed: f64,
    empty: &Snapshot,
    own: &Snapshot,
) {
    let plans: Vec<Vec<Plan>> = f
        .rooms
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if fit.shell {
                if r.kind == "hall" {
                    vec![]
                } else {
                    vec![shell_plan(cfg, &r.kind)]
                }
            } else {
                fit.plans.get(&(f.id, i)).cloned().unwrap_or_default()
            }
        })
        .collect();
    if !fit.shell
        && plans.iter().all(|p| p.is_empty())
        && f.objects
            .iter()
            .all(|o| info.all.get(&o.def).is_none_or(|i| (fit.keep)(i)))
    {
        return;
    }
    empty.back(f);
    let keep: &dyn Fn(&ObjectInfo) -> bool = &*fit.keep;
    let kept = Info {
        all: info.all,
        keep: Some(keep),
    };
    for i in 0..f.rooms.len() {
        let r = f.rooms[i].clone();
        if r.kind == "hall" {
            lights(cfg, info, f, &r, lamp_tiles);
            continue;
        }
        let back = Snapshot::of(f);
        let mut done = false;
        let own_plan = Plan {
            kind: r.kind.clone(),
            spec: cfg
                .rooms
                .get(&r.kind)
                .expect("a room kind with a recipe")
                .clone(),
        };
        for plan in plans[i].iter().chain([&own_plan]) {
            back.back(f);
            let room = Room {
                r: r.r,
                kind: plan.kind.clone(),
            };
            if furnish_room(
                cfg,
                kept,
                &mut random(seed + i as f64),
                f,
                &room,
                &plan.spec,
                has,
                lamp_tiles,
            ) {
                done = true;
                break;
            }
        }
        if !done {
            own.back(f);
            strip(f, info, fit);
            return;
        }
    }
}

/// Room kind `kind` as a shell has it: its counter run, the furniture its recipe must have if `shell.fitted` names
/// it, nothing else.
fn shell_plan(cfg: &HouseGenConfig, kind: &str) -> Plan {
    let spec = cfg.rooms.get(kind).expect("a room kind with a recipe");
    let fitted = cfg
        .shell
        .as_ref()
        .is_some_and(|s| s.fitted.iter().any(|k| k == kind));
    Plan {
        kind: kind.to_string(),
        spec: RoomSpec {
            weight: spec.weight,
            min_side: spec.min_side,
            min_side_on: None,
            max_side: spec.max_side,
            run: spec.run.clone(),
            furniture: if fitted {
                spec.furniture
                    .iter()
                    .filter(|s| s.chance.is_none_or(|c| c >= 1.0))
                    .cloned()
                    .collect()
            } else {
                vec![]
            },
            dining: None,
            surfaces: None,
            wall: None,
            ceiling: None,
            rug: None,
        },
    }
}

/// Takes what doesn't belong in the house (`fit.keep`) off floor `f`, and the small things on its top.
fn strip(f: &mut Floor, info: Info, fit: &Fit) {
    let gone: Vec<bool> = f
        .objects
        .iter()
        .map(|o| !(fit.keep)(info.get(&o.def).expect("a known thing")))
        .collect();
    let mut under: HashSet<Tile> = HashSet::new();
    for (i, o) in f.objects.iter().enumerate() {
        if gone[i] {
            let [fw, fd] = info.get(&o.def).unwrap().footprint;
            let (w, d) = if o.rot % 2.0 == 0.0 {
                (fw, fd)
            } else {
                (fd, fw)
            };
            under.extend(tiles_of(o.x, o.z, w, d));
        }
    }
    for i in (0..f.objects.len()).rev() {
        let o = &f.objects[i];
        if gone[i] || (info.layer(&o.def) == Some(Layer::Surface) && under.contains(&key(o.x, o.z)))
        {
            f.remove(i);
        }
    }
}

/// Furnishes room `r` from `spec`: its counter run, the furniture that must come, its tables and chairs, the rest
/// of its furniture, small things on the tops, then things on the walls, ceiling and floor, and lights enough. False
/// if a piece that must come doesn't fit.
#[allow(clippy::too_many_arguments)]
fn furnish_room(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    f: &mut Floor,
    r: &Room,
    spec: &RoomSpec,
    has: &HashSet<String>,
    lamp_tiles: f64,
) -> bool {
    let mut side_of: HashMap<String, f64> = HashMap::new();
    if let Some(run) = &spec.run {
        match counter_run(f, &r.r, info, rng, run) {
            Err(()) => return false,
            Ok(Some(side)) => {
                side_of.insert("run".into(), side);
            }
            Ok(None) => {}
        }
    }
    let required = |slot: &Slot| slot.chance.is_none_or(|c| c >= 1.0);
    let mut furniture = |f: &mut Floor, rng: &mut Rng, slot: &Slot| -> bool {
        let count = slot.count.map_or(1.0, |c| between(rng, c));
        let mut n = 0.0;
        while n < count {
            n += 1.0;
            if !required(slot) && rng() >= slot.chance.unwrap_or(1.0) {
                continue;
            }
            let options = shuffle(
                rng,
                slot.one
                    .iter()
                    .filter(|d| info.get(d).is_some())
                    .cloned()
                    .collect(),
            );
            let mut done = false;
            for def in options {
                let across = slot.opposite.as_ref().and_then(|o| side_of.get(o).copied());
                let prefer = match across {
                    None => slot.beside.as_ref().and_then(|b| side_of.get(b).copied()),
                    Some(a) => Some((a + 2.0) % 4.0),
                };
                // Things nobody uses keep out of the way in doorways; one that must come goes wherever it fits.
                let thing = info.get(&def).unwrap();
                let aside = !thing.used;
                let mut side = place(f, &r.r, &def, thing, rng, prefer, aside, Some(info));
                if side.is_none() && aside && required(slot) {
                    side = place(f, &r.r, &def, thing, rng, prefer, false, Some(info));
                }
                if let Some(side) = side {
                    side_of.insert(def.clone(), side);
                    for o in &slot.one {
                        side_of.insert(o.clone(), side);
                    }
                    done = true;
                    break;
                }
            }
            if !done && required(slot) {
                return false;
            }
        }
        true
    };
    // What must come first, then the tables (they want the middle of the room), then the rest.
    for slot in &spec.furniture {
        if required(slot) && !furniture(f, rng, slot) {
            return false;
        }
    }
    for set in spec.dining.iter().flatten() {
        if set.if_room.as_ref().is_some_and(|k| !has.contains(k))
            || set.unless_room.as_ref().is_some_and(|k| has.contains(k))
        {
            continue;
        }
        if rng() < set.chance.unwrap_or(1.0) {
            table_set(f, &r.r, info, rng, set);
        }
    }
    for slot in &spec.furniture {
        if !required(slot) {
            furniture(f, rng, slot);
        }
    }
    for slot in spec.surfaces.iter().flatten() {
        on_tops(f, &r.r, info, rng, slot);
    }
    for (layer, slots) in [
        (MountLayer::Wall, &spec.wall),
        (MountLayer::Ceiling, &spec.ceiling),
        (MountLayer::Rug, &spec.rug),
    ] {
        for slot in slots.iter().flatten() {
            let count = slot.count.map_or(1.0, |c| between(rng, c));
            let mut n = 0.0;
            while n < count {
                n += 1.0;
                if rng() >= slot.chance.unwrap_or(1.0) {
                    continue;
                }
                let def = pick(rng, &slot.one).clone();
                // (Curtains that don't fit the room's windows: the slot's others, as wide as one is.)
                let mut list = vec![def.clone()];
                if info.get(&def).and_then(|o| o.over_window) == Some(true) {
                    list.extend(
                        slot.one
                            .iter()
                            .filter(|d| {
                                **d != def && info.get(d).and_then(|o| o.over_window) == Some(true)
                            })
                            .cloned(),
                    );
                }
                for d in list {
                    if let Some(fp) = info.footprint(&d)
                        && mount(
                            cfg,
                            info,
                            f,
                            r,
                            &d,
                            fp,
                            layer,
                            rng,
                            slot.over.as_deref(),
                            None,
                        )
                    {
                        break;
                    }
                }
            }
        }
    }
    lights(cfg, info, f, r, lamp_tiles);
    drop_out_of_reach(f, &r.r, info);
    true
}

/// Lights from the ceiling until room `r` is lit right through at night, as the simulation scores rooms: each lamp
/// lights its `light.tiles` (else `lamp_tiles`), and lamps already in it count. As few as do it, all alike and
/// spread evenly; what hung there already comes down to hang with them. Draws nothing from the house's numbers.
fn lights(cfg: &HouseGenConfig, info: Info, f: &mut Floor, r: &Room, lamp_tiles: f64) {
    let rr = r.r;
    let tiles = rr.w * rr.d;
    let cover = |d: &str| match info.get(d) {
        Some(o) if o.lamp => o.light_tiles.unwrap_or(lamp_tiles).max(0.1),
        _ => 0.0,
    };
    let lit = |f: &Floor| {
        f.objects.iter().fold(0.0, |n, o| {
            n + if inside(&rr, o.x, o.z) {
                cover(&o.def)
            } else {
                0.0
            }
        })
    };
    if lit(f) >= tiles {
        return;
    }
    let hanging = |d: &str| cover(d) > 0.0 && info.layer(d) == Some(Layer::Ceiling);
    let own: Vec<String> = cfg
        .rooms
        .get(&r.kind)
        .and_then(|s| s.ceiling.as_ref())
        .into_iter()
        .flatten()
        .flat_map(|s| s.one.iter())
        .filter(|d| hanging(d))
        .cloned()
        .collect();
    let options: Vec<String> = if !own.is_empty() {
        own
    } else {
        cfg.lights
            .iter()
            .flatten()
            .filter(|d| hanging(d))
            .cloned()
            .collect()
    };
    // What hangs there already comes down: it hangs again with the rest, all spread evenly.
    let hung: Vec<usize> = (0..f.objects.len())
        .filter(|&i| inside(&rr, f.objects[i].x, f.objects[i].z) && hanging(&f.objects[i].def))
        .collect();
    let hung_defs: Vec<String> = hung.iter().map(|&i| f.objects[i].def.clone()).collect();
    for &i in hung.iter().rev() {
        unhang(f, info, i);
    }
    let short = tiles - lit(f);
    let mut kinds: Vec<String> = Vec::new();
    for d in hung_defs.iter().chain(options.iter()) {
        if !kinds.contains(d) {
            kinds.push(d.clone());
        }
    }
    if kinds.is_empty() {
        return;
    }
    let need = |d: &str| (short / cover(d) - 1e-6).ceil();
    let want = kinds.iter().map(|d| need(d)).fold(f64::INFINITY, f64::min);
    let best: Vec<&String> = kinds.iter().filter(|d| need(d) == want).collect();
    let def = best
        .iter()
        .copied()
        .find(|d| hung_defs.contains(*d))
        .unwrap_or_else(|| best[((rr.x + rr.z) % best.len() as f64) as usize])
        .clone();
    // Hanging from the ceiling draws no random numbers.
    let mut half = || 0.5;
    // The room in `want` shares, as near square as can be.
    let mut grid = (want, 1.0);
    let mut most = f64::INFINITY;
    let mut cols = 1.0;
    while cols <= want {
        let rows = (want / cols).ceil();
        let score = cols * rows * 100.0 + (rr.w / cols - rr.d / rows).abs();
        if score < most {
            most = score;
            grid = (cols, rows);
        }
        cols += 1.0;
    }
    let (cols, rows) = grid;
    let fp = info.footprint(&def).unwrap();
    let mut j = 0.0;
    while j < rows {
        // A last row with fewer shares spreads them over the room's width.
        let across = cols.min(want - j * cols);
        let mut i = 0.0;
        while i < across {
            if lit(f) >= tiles {
                return;
            }
            mount(
                cfg,
                info,
                f,
                r,
                &def,
                fp,
                MountLayer::Ceiling,
                &mut half,
                None,
                Some([
                    rr.x + ((i + 0.5) * rr.w) / across - 0.5,
                    rr.z + ((j + 0.5) * rr.d) / rows - 0.5,
                ]),
            );
            i += 1.0;
        }
        j += 1.0;
    }
    // Shares with no free ceiling: wherever there's room (and where a lamp at head height would be in the way
    // everywhere, another kind).
    let mut others: Vec<String> = kinds
        .iter()
        .filter(|d| **d != def && info.get(d).unwrap().head_height != Some(true))
        .cloned()
        .collect();
    others.sort_by(|a, b| cmp_asc(need(a), need(b)));
    while lit(f) < tiles {
        let mut any = false;
        for d in std::iter::once(&def).chain(others.iter()) {
            if mount(
                cfg,
                info,
                f,
                r,
                d,
                info.footprint(d).unwrap(),
                MountLayer::Ceiling,
                &mut half,
                None,
                None,
            ) {
                any = true;
                break;
            }
        }
        if !any {
            return;
        }
    }
}

/// Takes a ceiling light down again (and frees its ceiling tiles, and the floor a lamp at head height took).
fn unhang(f: &mut Floor, info: Info, at: usize) {
    let o = f.objects[at].clone();
    let low = std::mem::take(&mut f.lows[at]);
    f.remove(at);
    for t in low {
        f.taken.remove(&t);
    }
    let [fw, fd] = info.footprint(&o.def).unwrap_or([1.0, 1.0]);
    let (w, d) = if o.rot % 2.0 == 0.0 {
        (fw, fd)
    } else {
        (fd, fw)
    };
    for t in tiles_of(o.x, o.z, w, d) {
        f.layers.remove(&(MountLayer::Ceiling as u8, t));
    }
}

/// Tiles of a footprint (min corner, rotated size).
fn tiles_of(x: f64, z: f64, w: f64, d: f64) -> Vec<Tile> {
    let mut tiles = Vec::new();
    let mut dz = 0.0;
    while dz < d {
        let mut dx = 0.0;
        while dx < w {
            tiles.push(key(x + dx, z + dz));
            dx += 1.0;
        }
        dz += 1.0;
    }
    tiles
}

/// Takes back everything placed on `f` since it had `n` objects (their tiles too).
fn undo(f: &mut Floor, n: usize, tiles: &[Tile]) {
    f.truncate(n);
    for t in tiles {
        f.taken.remove(t);
    }
}

fn tile_free(f: &Floor, t: [f64; 2]) -> bool {
    !f.taken.contains(&key(t[0], t[1]))
}

/// A kitchen's counter run: the pieces of `run.with` in a random order among plain segments, side by side along one
/// wall, each used from the row in front. Along a wall with `run.clear` rows of room in front of it if there's one,
/// shorter if the walls are short; if no wall has room, the pieces go against the walls one by one. The side it went
/// on (None one by one), Err if a piece that must come doesn't fit.
fn counter_run(
    f: &mut Floor,
    r: &Rect,
    info: Info,
    rng: &mut Rng,
    run: &CounterRun,
) -> Result<Option<f64>, ()> {
    struct Piece {
        def: String,
        w: f64,
        required: bool,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for slot in &run.with_ {
        if slot.chance.is_some_and(|c| rng() >= c) {
            continue;
        }
        let options: Vec<String> = slot
            .one
            .iter()
            .filter(|d| info.footprint(d).is_some_and(|f| f[1] == 1.0))
            .cloned()
            .collect();
        if let Some(def) = shuffle(rng, options).into_iter().next() {
            let w = info.footprint(&def).unwrap()[0];
            pieces.push(Piece {
                def,
                w,
                required: slot.chance.is_none_or(|c| c >= 1.0),
            });
        }
    }
    let segments: Vec<&String> = run
        .segments
        .iter()
        .filter(|d| {
            info.footprint(d)
                .is_some_and(|f| f.iter().all(|&n| n == 1.0))
        })
        .collect();
    let segment = if segments.is_empty() {
        None
    } else {
        Some((*pick(rng, &segments)).clone())
    };
    let least = pieces.iter().fold(0.0, |n, p| n + p.w);
    let longest = least.max(between(rng, run.length));
    // The walls with room enough in front first, then any.
    let roomy =
        |side: usize| (if side.is_multiple_of(2) { r.d } else { r.w }) >= run.clear.unwrap_or(0.0);
    for first in [true, false] {
        let mut len = longest;
        while len >= least.max(1.0) {
            let this = len;
            len -= 1.0;
            if this > least && segment.is_none() {
                continue;
            }
            let mut list: Vec<String> = pieces.iter().map(|p| p.def.clone()).collect();
            list.extend(std::iter::repeat_n(
                segment.clone().unwrap_or_default(),
                (this - least) as usize,
            ));
            let order = shuffle(rng, list);
            for side in shuffle(rng, vec![0usize, 1, 2, 3]) {
                if roomy(side) != first {
                    continue;
                }
                // Back to the wall on `side` (0 the side towards the street, then clockwise), as in `place`.
                let rot = [0.0, 3.0, 2.0, 1.0][side];
                let along = side % 2 == 0;
                if (if along { r.d } else { r.w }) < 2.0 {
                    continue;
                }
                let count = ((if along { r.w } else { r.d }) - this + 1.0).max(0.0) as usize;
                for s in shuffle(rng, (0..count).collect::<Vec<_>>()) {
                    let n = f.objects.len();
                    let mut tiles: Vec<Tile> = Vec::new();
                    let mut at = s as f64;
                    let mut ok = true;
                    for def in &order {
                        let fw = info.footprint(def).unwrap()[0];
                        let (w, d) = if along { (fw, 1.0) } else { (1.0, fw) };
                        let x = if along {
                            r.x + at
                        } else if side == 3 {
                            r.x
                        } else {
                            r.x + r.w - 1.0
                        };
                        let z = if !along {
                            r.z + at
                        } else if side == 0 {
                            r.z
                        } else {
                            r.z + r.d - 1.0
                        };
                        at += fw;
                        let mine = tiles_of(x, z, w, d);
                        let front = front_tile(x, z, w, d, rot);
                        if mine
                            .iter()
                            .any(|t| f.taken.contains(t) || f.keep.contains(t))
                            || !inside(r, front[0], front[1])
                            || !tile_free(f, front)
                        {
                            ok = false;
                            break;
                        }
                        f.taken.extend(mine.iter().copied());
                        tiles.extend(mine);
                        f.push(placed(def, x, z, rot), Some(vec![front]));
                    }
                    if ok && reachable(f, r) {
                        let fronts: Vec<Tile> = f.fronts[n..]
                            .iter()
                            .flatten()
                            .flatten()
                            .map(|&[x, z]| key(x, z))
                            .collect();
                        f.keep.extend(fronts);
                        return Ok(Some(side as f64));
                    }
                    undo(f, n, &tiles);
                }
            }
        }
    }
    // No wall long enough: one by one.
    for p in &pieces {
        if place(
            f,
            r,
            &p.def,
            info.get(&p.def).unwrap(),
            rng,
            None,
            false,
            None,
        )
        .is_none()
            && p.required
        {
            return Err(());
        }
    }
    Ok(None)
}

/// Room a chair takes along a table's edge (m).
const SEAT_WIDTH: f64 = 0.6;

/// A chair's tile beside a table and the way it faces it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seat {
    x: f64,
    z: f64,
    rot: f64,
}

/// The tiles round a table where chairs go, each with the way a chair there faces the table, best first: down its
/// long sides from the middle out, across from each other, then its ends. `sides`: only these (0: the -z side, 1:
/// +x, 2: +z, 3: -x).
fn seat_tiles(table: &ObjectInfo, x: f64, z: f64, rot: f64, sides: &[usize]) -> Vec<Seat> {
    let fp = table.footprint;
    let [w, d] = if rot % 2.0 == 0.0 { fp } else { [fp[1], fp[0]] };
    let top = table
        .shape
        .surface
        .as_ref()
        .and_then(|s| s.size)
        .map_or(fp, |(a, b)| [a, b]);
    let [tw, td] = if rot % 2.0 == 0.0 {
        top
    } else {
        [top[1], top[0]]
    };
    let (mut nw, nd) = (
        w.min((tw / SEAT_WIDTH).floor()),
        d.min((td / SEAT_WIDTH).floor()),
    );
    if nw == 0.0 && nd == 0.0 {
        nw = 1.0;
    }
    let middle_out = |n: f64, most: f64| -> Vec<f64> {
        let mut v: Vec<f64> = (0..n as i32).map(|i| i as f64).collect();
        let mid = (n - 1.0) / 2.0;
        v.sort_by(|a, b| {
            let c = (a - mid).abs() - (b - mid).abs();
            cmp_asc(if c != 0.0 { c } else { a - b }, 0.0)
        });
        v.truncate(most.max(0.0) as usize);
        v
    };
    let along: [Vec<Seat>; 4] = [
        middle_out(w, nw)
            .iter()
            .map(|&i| Seat {
                x: x + i,
                z: z - 1.0,
                rot: 0.0,
            })
            .collect(),
        middle_out(d, nd)
            .iter()
            .map(|&i| Seat {
                x: x + w,
                z: z + i,
                rot: 3.0,
            })
            .collect(),
        middle_out(w, nw)
            .iter()
            .map(|&i| Seat {
                x: x + i,
                z: z + d,
                rot: 2.0,
            })
            .collect(),
        middle_out(d, nd)
            .iter()
            .map(|&i| Seat {
                x: x - 1.0,
                z: z + i,
                rot: 1.0,
            })
            .collect(),
    ];
    let along: Vec<Vec<Seat>> = along
        .into_iter()
        .enumerate()
        .map(|(i, l)| if sides.contains(&i) { l } else { vec![] })
        .collect();
    let groups: Vec<Vec<usize>> = if w == d {
        vec![vec![0, 2, 1, 3]]
    } else if w > d {
        vec![vec![0, 2], vec![1, 3]]
    } else {
        vec![vec![1, 3], vec![0, 2]]
    };
    let mut out = Vec::new();
    for group in groups {
        let most = group.iter().map(|&s| along[s].len()).max().unwrap_or(0);
        for k in 0..most {
            for &s in &group {
                if let Some(seat) = along[s].get(k) {
                    out.push(*seat);
                }
            }
        }
    }
    out
}

/// A table and its chairs in room `r`: the table free in the room (off the walls where it can be, near the middle;
/// a desk with `wall` against one), chairs of one kind on its free sides, each facing it and with a way to it. False
/// if it doesn't fit with the fewest seats.
fn table_set(f: &mut Floor, r: &Rect, info: Info, rng: &mut Rng, set: &TableSet) -> bool {
    let chairs: Vec<&String> = set
        .chairs
        .iter()
        .filter(|d| info.get(d).is_some())
        .collect();
    let chair = if chairs.is_empty() {
        None
    } else {
        Some((*pick(rng, &chairs)).clone())
    };
    let want = between(rng, set.seats);
    let least = set.seats[0];
    if chair.is_none() && least > 0.0 {
        return false;
    }
    let tables: Vec<String> = set
        .tables
        .iter()
        .filter(|d| info.get(d).is_some())
        .cloned()
        .collect();
    for def in shuffle(rng, tables) {
        let table = info.get(&def).unwrap();
        let [fw, fd] = table.footprint;
        let spots = table_spots(r, [fw, fd], set.wall == Some(true), rng);
        for &TableSpot { x, z, rot, .. } in spots.iter().take(48) {
            let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
            let mine = tiles_of(x, z, w, d);
            let front = front_tile(x, z, w, d, rot);
            if mine
                .iter()
                .any(|t| f.taken.contains(t) || f.keep.contains(t))
                || !inside(r, front[0], front[1])
            {
                continue;
            }
            if table.used && !tile_free(f, front) {
                continue;
            }
            // Chairs along a desk's front only; stools along one side of an island (its back, if someone uses it).
            let q = (rot % 4.0) as usize;
            let (fs, bs) = ([2, 1, 0, 3][q], [0, 3, 2, 1][q]);
            let one = shuffle(
                rng,
                if w == d {
                    vec![vec![0, 2], vec![1, 3]]
                } else if w > d {
                    vec![vec![0], vec![2]]
                } else {
                    vec![vec![1], vec![3]]
                },
            );
            let choices: Vec<Vec<usize>> = if set.wall == Some(true) {
                vec![vec![fs]]
            } else if set.one_side == Some(true) {
                if table.used { vec![vec![bs]] } else { one }
            } else {
                vec![vec![0, 1, 2, 3]]
            };
            // Stools may stand on the kitchen's side of the way into an open living room.
            let free = |f: &Floor, s: &Seat| {
                let t = key(s.x, s.z);
                inside(r, s.x, s.z)
                    && !f.taken.contains(&t)
                    && (!f.keep.contains(&t)
                        || (set.one_side == Some(true)
                            && f.open.as_ref().is_some_and(|o| o.contains(&t))))
            };
            let options: Vec<Vec<Seat>> = choices
                .iter()
                .map(|sides| {
                    seat_tiles(table, x, z, rot, sides)
                        .into_iter()
                        .filter(|s| free(f, s))
                        .collect::<Vec<_>>()
                })
                .filter(|seats| seats.len() as f64 >= least)
                .collect();
            if options.is_empty() {
                continue;
            }
            let n = f.objects.len();
            f.taken.extend(mine.iter().copied());
            f.push(
                placed(&def, x, z, rot),
                if table.used { Some(vec![front]) } else { None },
            );
            if !reachable(f, r) {
                undo(f, n, &mine);
                continue;
            }
            for seats in &options {
                let mut tiles: Vec<Tile> = Vec::new();
                for s in seats {
                    let Some(chair) = chair.as_ref().filter(|_| (tiles.len() as f64) < want) else {
                        break;
                    };
                    let t = key(s.x, s.z);
                    f.taken.insert(t);
                    let ways = approach_candidates(
                        info.get(chair).map(|o| &o.lean),
                        s.x,
                        s.z,
                        s.rot,
                        None,
                    )
                    .into_iter()
                    .map(|c| c.tile)
                    .collect();
                    f.push(placed(chair, s.x, s.z, s.rot), Some(ways));
                    if reachable(f, r) {
                        tiles.push(t);
                    } else {
                        let at = f.objects.len() - 1;
                        undo(f, at, &[t]);
                    }
                }
                if tiles.len() as f64 >= least {
                    if table.used {
                        f.keep.insert(key(front[0], front[1]));
                    }
                    return true;
                }
                undo(f, n + 1, &tiles);
            }
            undo(f, n, &mine);
        }
    }
    false
}

/// Where a table may stand in a room, and the score it is tried in order of.
struct TableSpot {
    x: f64,
    z: f64,
    rot: f64,
    score: f64,
}

/// The spots for a table `[fw, fd]` big, best first: back to a wall (`wall`), else free in the room.
fn table_spots(r: &Rect, [fw, fd]: [f64; 2], wall: bool, rng: &mut Rng) -> Vec<TableSpot> {
    let mut spots: Vec<TableSpot> = Vec::new();
    if wall {
        // Back to a wall, front into the room (as `place` puts furniture).
        for side in 0..4 {
            let rot = [0.0, 3.0, 2.0, 1.0][side];
            let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
            let line = if side % 2 == 0 { r.w - w } else { r.d - d };
            let mut i = 0.0;
            while i <= line {
                let x = if side == 0 || side == 2 {
                    r.x + i
                } else if side == 3 {
                    r.x
                } else {
                    r.x + r.w - w
                };
                let z = if side == 1 || side == 3 {
                    r.z + i
                } else if side == 0 {
                    r.z
                } else {
                    r.z + r.d - d
                };
                spots.push(TableSpot {
                    x,
                    z,
                    rot,
                    score: rng(),
                });
                i += 1.0;
            }
        }
    } else {
        let (cx, cz) = (r.x + r.w / 2.0, r.z + r.d / 2.0);
        for turned in [0.0, 1.0] {
            let (w, d) = if turned == 1.0 { (fd, fw) } else { (fw, fd) };
            let mut z = r.z;
            while z + d <= r.z + r.d {
                let mut x = r.x;
                while x + w <= r.x + r.w {
                    // Facing into the room, either way if both are (an island's cook at the front, its stools behind).
                    let rots: Vec<f64> = [turned, turned + 2.0]
                        .into_iter()
                        .filter(|&rot| {
                            let t = front_tile(x, z, w, d, rot);
                            inside(r, t[0], t[1])
                        })
                        .collect();
                    // Room for chairs and a way round them on every side; else as near the middle as can be.
                    let gap = (x - r.x)
                        .min(z - r.z)
                        .min(r.x + r.w - x - w)
                        .min(r.z + r.d - z - d);
                    for rot in rots {
                        spots.push(TableSpot {
                            x,
                            z,
                            rot,
                            score: gap.min(2.0) * 4.0
                                - pmath::hypot(x + w / 2.0 - cx, z + d / 2.0 - cz)
                                + rng(),
                        });
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    }
    spots.sort_by(|a, b| cmp_desc(a.score, b.score));
    spots
}

/// Small things on tops in room `r`: each on the emptiest top of a kind it may go on (a table's in its middle,
/// elsewhere anywhere free; never a hob's or a sink's, nor one whose model brings its own things), facing about the
/// way its host does, listed right after its host.
fn on_tops(f: &mut Floor, r: &Rect, info: Info, rng: &mut Rng, slot: &TopSlot) {
    let count = slot.count.map_or(1.0, |c| between(rng, c));
    let mut n = 0.0;
    while n < count {
        n += 1.0;
        if rng() >= slot.chance.unwrap_or(1.0) {
            continue;
        }
        // Something not on a top in the room yet, if there's anything left (one toaster is plenty).
        let here: HashSet<&str> = f
            .objects
            .iter()
            .filter(|o| info.layer(&o.def) == Some(Layer::Surface) && inside(r, o.x, o.z))
            .map(|o| o.def.as_str())
            .collect();
        let fresh: Vec<&String> = slot
            .one
            .iter()
            .filter(|d| !here.contains(d.as_str()))
            .collect();
        let def = if fresh.is_empty() {
            pick(rng, &slot.one).clone()
        } else {
            (*pick(rng, &fresh)).clone()
        };
        let Some(thing) = info
            .get(&def)
            .filter(|t| t.shape.layer == Some(Layer::Surface))
        else {
            continue;
        };
        let objects = &f.objects;
        let tops: Vec<(usize, Top)> = objects
            .iter()
            .enumerate()
            .filter_map(|(i, o)| top_of(&info, o).map(|t| (i, t)))
            .filter(|(i, t)| {
                let host = info.get(&t.host.def);
                inside(r, t.host.x, t.host.z)
                    && t.kind.is_some_and(|k| slot.on.contains(&k))
                    && !host.is_some_and(|h| h.keep_clear)
                    && !host
                        .and_then(|h| h.shape.surface.as_ref())
                        .and_then(|s| s.dressed)
                        .unwrap_or(false)
                    && slot.of.as_ref().is_none_or(|of| of.contains(&t.host.def))
                    && 2.0 * t.hw.min(t.hd) >= slot.min_side.unwrap_or(0.0)
                    && within_reach(f, r, &info, *i)
            })
            .collect();
        let riders = |t: &Top| {
            objects
                .iter()
                .filter(|o| {
                    info.layer(&o.def) == Some(Layer::Surface) && {
                        let [mx, mz] = middle_of(&info, o);
                        covers(t, mx, mz)
                    }
                })
                .count() as f64
        };
        let mut order: Vec<(usize, &Top, f64)> = tops
            .iter()
            .map(|(i, t)| (*i, t, riders(t) + rng()))
            .collect();
        order.sort_by(|a, b| cmp_asc(a.2, b.2));
        let mut chosen: Option<(usize, Placed)> = None;
        for (i, t, _) in order {
            let spots = free_spots(&info, objects, t, thing.radius, 0.1);
            if spots.is_empty() {
                continue;
            }
            let spot = if t.kind == Some(SurfaceKind::Table) {
                spots[0]
            } else {
                spots[(rng() * spots.len() as f64).floor() as usize]
            };
            // About the way its host faces, a little turned.
            let angle =
                (((t.host.rot * 90.0 + js::round(rng() * 60.0) - 30.0) % 360.0) + 360.0) % 360.0;
            let mut o = placed(&def, spot.x, spot.z, (angle / 90.0).floor());
            if angle % 90.0 != 0.0 {
                o.turn = Some(angle % 90.0);
            }
            if spot.offset[0] != 0.0 || spot.offset[1] != 0.0 {
                o.offset = Some(spot.offset);
            }
            chosen = Some((i + 1, o));
            break;
        }
        if let Some((at, o)) = chosen {
            f.objects.insert(at, o);
            f.fronts.insert(at, None);
            f.lows.insert(at, Vec::new());
        }
    }
}

/// Whether a resident can get at a small thing on the top of `f.objects[host]` in room `r`, as the simulation's load
/// check has it: from free floor of the room beside the top; with none, from a seat pulled up to it; with none of
/// those, from where the top itself is used.
fn within_reach(f: &Floor, r: &Rect, info: &Info, host: usize) -> bool {
    let free = |[x, z]: [f64; 2]| inside(r, x, z) && !f.taken.contains(&key(x, z));
    let h = &f.objects[host];
    let [w, d] = size_of(info.object(&h.def).as_deref(), h.rot, None);
    let on = |x: f64, z: f64| x >= h.x && z >= h.z && x < h.x + w && z < h.z + d;
    let mut z = h.z;
    while z < h.z + d {
        let mut x = h.x;
        while x < h.x + w {
            let beside = [[x + 1.0, z], [x - 1.0, z], [x, z + 1.0], [x, z - 1.0]];
            if beside.iter().any(|&t| !on(t[0], t[1]) && free(t)) {
                return true;
            }
            x += 1.0;
        }
        z += 1.0;
    }
    let used_from = |i: usize| {
        f.fronts[i]
            .as_ref()
            .is_some_and(|v| v.iter().any(|&t| free(t)))
    };
    // (Seats in the room: no wall between one and the top in front of it.)
    let no_wall = |_: f64, _: f64, _: f64, _: f64| false;
    let seats: Vec<usize> = (0..f.objects.len())
        .filter(|&i| {
            let o = &f.objects[i];
            inside(r, o.x, o.z)
                && faced_table(info, &f.objects, o, &no_wall, 0.0)
                    .is_some_and(|t| std::ptr::eq(t, h))
        })
        .collect();
    if seats.is_empty() {
        used_from(host)
    } else {
        seats.into_iter().any(used_from)
    }
}

/// Takes the small things on tops in room `r` that nobody can get at any more (`within_reach`).
fn drop_out_of_reach(f: &mut Floor, r: &Rect, info: Info) {
    let gone: Vec<usize> = {
        let tops: Vec<(usize, Top)> = f
            .objects
            .iter()
            .enumerate()
            .filter_map(|(i, o)| top_of(&info, o).map(|t| (i, t)))
            .filter(|(_, t)| inside(r, t.host.x, t.host.z))
            .collect();
        let gone: Vec<&Top> = tops
            .iter()
            .filter(|(i, _)| !within_reach(f, r, &info, *i))
            .map(|(_, t)| t)
            .collect();
        if gone.is_empty() {
            return;
        }
        (0..f.objects.len())
            .filter(|&i| {
                let o = &f.objects[i];
                info.layer(&o.def) == Some(Layer::Surface) && {
                    let [mx, mz] = middle_of(&info, o);
                    gone.iter().any(|t| covers(t, mx, mz))
                }
            })
            .collect()
    };
    for i in gone.into_iter().rev() {
        f.remove(i);
    }
}

/// The layers things that take no floor go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MountLayer {
    Wall = 1,
    Ceiling = 2,
    Rug = 3,
}

/// One thing on the wall, ceiling or rug layer of room `r` (it never blocks anything): on a wall, its back on wall
/// edges (or window ones, for what goes over a window); from the ceiling, over a free spot; a rug, in the middle of
/// the room. Never on the stairs, and its front inside the room. `near`: from the ceiling, as near this tile as
/// there's room.
#[allow(clippy::too_many_arguments)]
fn mount(
    cfg: &HouseGenConfig,
    info: Info,
    f: &mut Floor,
    room: &Room,
    def: &str,
    [fw, fd]: [f64; 2],
    layer: MountLayer,
    rng: &mut Rng,
    over: Option<&[String]>,
    near: Option<[f64; 2]>,
) -> bool {
    let r = room.r;
    let lid = layer as u8;
    let thing = info.get(def);
    let used = thing.is_some_and(|t| t.used);
    let mut stairs: HashSet<Tile> = HashSet::new();
    for o in &f.objects {
        if o.def != cfg.stairs {
            continue;
        }
        let [sw, sd] = info.footprint(&o.def).unwrap_or([1.0, 4.0]);
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (sw, sd)
        } else {
            (sd, sw)
        };
        stairs.extend(tiles_of(o.x, o.z, w, d));
    }
    // Nor over the stairwell upstairs (all a hall has taken), nor over the one down to the basement.
    if room.kind == "hall" {
        stairs.extend(f.taken.iter().copied());
    }
    if let Some(w) = &f.well {
        stairs.extend(w.iter().copied());
    }
    // Nor on the wall or from the ceiling over furniture as tall as the wall.
    if layer != MountLayer::Rug {
        for o in &f.objects {
            let Some(t) = info.get(&o.def).filter(|t| t.fills_wall == Some(true)) else {
                continue;
            };
            let [a, b] = t.footprint;
            let (w, d) = if o.rot % 2.0 == 0.0 { (a, b) } else { (b, a) };
            stairs.extend(tiles_of(o.x, o.z, w, d));
        }
    }
    // A lamp at head height takes the floor under it from walking: never a doorway's or a front's.
    let low = layer == MountLayer::Ceiling && thing.is_some_and(|t| t.head_height == Some(true));
    let hangs_low =
        layer == MountLayer::Ceiling && thing.is_some_and(|t| t.hangs_low == Some(true));
    let fits = |f: &Floor, x: f64, z: f64, w: f64, d: f64, rot: f64| {
        for t in tiles_of(x, z, w, d) {
            if !inside(&r, t.0 as f64, t.1 as f64)
                || stairs.contains(&t)
                || f.layers.contains(&(lid, t))
                || (low && f.keep.contains(&t))
            {
                return false;
            }
            // (Nor into an arc lamp's shade reaching over from beside.)
            if (low || hangs_low) && f.shaded.as_ref().is_some_and(|s| s.contains(&t)) {
                return false;
            }
        }
        let [frx, frz] = front_tile(x, z, w, d, rot);
        // One with a use has its front tile free to stand on.
        inside(&r, frx, frz) && !(used && f.taken.contains(&key(frx, frz)))
    };
    let take = |f: &mut Floor, x: f64, z: f64, w: f64, d: f64, rot: f64| {
        let mine = tiles_of(x, z, w, d);
        for &t in &mine {
            f.layers.insert((lid, t));
        }
        f.push(
            placed(def, x, z, rot),
            if used {
                Some(vec![front_tile(x, z, w, d, rot)])
            } else {
                None
            },
        );
        let under: Vec<Tile> = if low {
            mine.iter()
                .copied()
                .filter(|t| !f.taken.contains(t))
                .collect()
        } else {
            vec![]
        };
        f.taken.extend(under.iter().copied());
        *f.lows.last_mut().unwrap() = under.clone();
        // ...and a way to it (and round what hangs at head height).
        if (used || !under.is_empty()) && !reachable(f, &r) {
            let n = f.objects.len() - 1;
            f.truncate(n);
            for t in &under {
                f.taken.remove(t);
            }
            for t in &mine {
                f.layers.remove(&(lid, *t));
            }
            return false;
        }
        true
    };
    match layer {
        MountLayer::Wall => mount_on_wall(f, info, r, thing, [fw, fd], rng, over, &fits, &take),
        MountLayer::Ceiling => {
            // Turned whichever way has its front in the room (along a corridor a tile wide, too).
            let mut spots: Vec<(f64, f64, f64)> = Vec::new();
            for rot in [0.0, 1.0, 2.0, 3.0] {
                let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
                let mut z = r.z;
                while z + d <= r.z + r.d {
                    let mut x = r.x;
                    while x + w <= r.x + r.w {
                        spots.push((x, z, rot));
                        x += 1.0;
                    }
                    z += 1.0;
                }
            }
            // Near the middle of the room (or of the share a light is for).
            let [cx, cz] = near.unwrap_or([r.x + (r.w - fw) / 2.0, r.z + (r.d - fd) / 2.0]);
            let mut keyed: Vec<(f64, (f64, f64, f64))> = spots
                .into_iter()
                .map(|s| (pmath::hypot(s.0 - cx, s.1 - cz), s))
                .collect();
            keyed.sort_by(|a, b| cmp_asc(a.0, b.0));
            for (_, (x, z, rot)) in keyed {
                let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
                if !fits(f, x, z, w, d, rot) {
                    continue;
                }
                if take(f, x, z, w, d, rot) {
                    return true;
                }
                // (Only a lamp at head height that would block the way looks further.)
                if !low {
                    return false;
                }
            }
            false
        }
        MountLayer::Rug => {
            for rot in [0.0, 1.0] {
                let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
                let x = r.x + ((r.w - w) / 2.0).floor();
                let z = r.z + ((r.d - d) / 2.0).floor();
                if fits(f, x, z, w, d, rot) {
                    return take(f, x, z, w, d, rot);
                }
            }
            false
        }
    }
}

/// `mount` on a wall: over one of the `over` pieces in the room, else anywhere along its walls (curtains only over a window).
#[allow(clippy::too_many_arguments)]
fn mount_on_wall(
    f: &mut Floor,
    info: Info,
    r: Rect,
    thing: Option<&ObjectInfo>,
    [fw, fd]: [f64; 2],
    rng: &mut Rng,
    over: Option<&[String]>,
    fits: &impl Fn(&Floor, f64, f64, f64, f64, f64) -> bool,
    take: &impl Fn(&mut Floor, f64, f64, f64, f64, f64) -> bool,
) -> bool {
    // Only what belongs over a window (curtains) hangs on one, and that only over one, just as wide.
    let window = thing.is_some_and(|t| t.over_window == Some(true));
    let backed = |f: &Floor, e: Edge| {
        f.edges.is(e, EdgeKind::Wall) || (window && f.edges.is(e, EdgeKind::Window))
    };
    let glass = |f: &Floor, e: Edge| f.edges.is(e, EdgeKind::Window);
    let beyond = |backs: &[Edge]| {
        let (first, last) = (backs[0], backs[backs.len() - 1]);
        if first.h {
            [
                Edge {
                    x: first.x - 1,
                    ..first
                },
                Edge {
                    x: last.x + 1,
                    ..last
                },
            ]
        } else {
            [
                Edge {
                    z: first.z - 1,
                    ..first
                },
                Edge {
                    z: last.z + 1,
                    ..last
                },
            ]
        }
    };
    let hangs = |f: &Floor, backs: &[Edge]| {
        backs.iter().all(|&e| backed(f, e))
            && (!window
                || (backs.iter().all(|&e| glass(f, e))
                    && !beyond(backs).iter().any(|&e| glass(f, e))))
    };
    // Over a piece in the room: turned as it is, centred on it, its back on the same wall.
    let pieces: Vec<Placed> = match over {
        Some(over) => f
            .objects
            .iter()
            .filter(|o| over.contains(&o.def) && inside(&r, o.x, o.z))
            .cloned()
            .collect(),
        None => vec![],
    };
    for o in pieces {
        let [ow, od] = info.footprint(&o.def).unwrap_or([1.0, 1.0]);
        let (pw, pd) = if o.rot % 2.0 == 0.0 {
            (ow, od)
        } else {
            (od, ow)
        };
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        let x = o.x + ((pw - w) / 2.0).floor();
        let z = o.z + ((pd - d) / 2.0).floor();
        let backs: Vec<Edge> = if o.rot == 0.0 {
            (0..w as i32).map(|i| Edge::h(x + i as f64, o.z)).collect()
        } else if o.rot == 2.0 {
            (0..w as i32)
                .map(|i| Edge::h(x + i as f64, o.z + pd))
                .collect()
        } else if o.rot == 3.0 {
            (0..d as i32)
                .map(|i| Edge::v(o.x + pw, z + i as f64))
                .collect()
        } else {
            (0..d as i32).map(|i| Edge::v(o.x, z + i as f64)).collect()
        };
        let (wx, wz) = if o.rot == 2.0 {
            (x, o.z + pd - d)
        } else if o.rot == 3.0 {
            (o.x + pw - w, z)
        } else if o.rot == 0.0 {
            (x, o.z)
        } else {
            (o.x, z)
        };
        if hangs(f, &backs) && fits(f, wx, wz, w, d, o.rot) && take(f, wx, wz, w, d, o.rot) {
            return true;
        }
    }
    for side in shuffle(rng, vec![0usize, 1, 2, 3]) {
        let rot = [0.0, 3.0, 2.0, 1.0][side];
        let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
        let mut spots: Vec<(f64, f64, Vec<Edge>)> = Vec::new();
        if side == 0 || side == 2 {
            let mut x = r.x;
            while x + w <= r.x + r.w {
                if side == 0 {
                    spots.push((
                        x,
                        r.z,
                        (0..w as i32).map(|i| Edge::h(x + i as f64, r.z)).collect(),
                    ));
                } else {
                    spots.push((
                        x,
                        r.z + r.d - d,
                        (0..w as i32)
                            .map(|i| Edge::h(x + i as f64, r.z + r.d))
                            .collect(),
                    ));
                }
                x += 1.0;
            }
        } else {
            let mut z = r.z;
            while z + d <= r.z + r.d {
                if side == 3 {
                    spots.push((
                        r.x,
                        z,
                        (0..d as i32).map(|i| Edge::v(r.x, z + i as f64)).collect(),
                    ));
                } else {
                    spots.push((
                        r.x + r.w - w,
                        z,
                        (0..d as i32)
                            .map(|i| Edge::v(r.x + r.w, z + i as f64))
                            .collect(),
                    ));
                }
                z += 1.0;
            }
        }
        for (x, z, backs) in shuffle(rng, spots) {
            if hangs(f, &backs) && fits(f, x, z, w, d, rot) && take(f, x, z, w, d, rot) {
                return true;
            }
        }
    }
    false
}

/// A spot against a wall of a room: the side, its turn, its size turned and its corner.
#[derive(Clone, Copy)]
struct WallSpot {
    side: usize,
    rot: f64,
    w: f64,
    d: f64,
    x: f64,
    z: f64,
}

/// What is on a tile a shade would reach over.
#[derive(Clone, Copy, PartialEq)]
enum Beneath {
    Free,
    Under,
    No,
}

/// One piece against a wall of room `r`, facing into it (`prefer`: a side first, 0 the side towards the street, then
/// clockwise). The side, or None if there's no place for it. `aside` (things nobody uses: a floor lamp): in a corner
/// if it can be, and never next to the tile inside a door. One that reaches over the tiles beside it (content
/// `overhang`: an arc lamp) hangs its shade over a seat there if it can (`info`), else over free floor.
#[allow(clippy::too_many_arguments)]
fn place(
    f: &mut Floor,
    r: &Rect,
    def: &str,
    thing: &ObjectInfo,
    rng: &mut Rng,
    prefer: Option<f64>,
    aside: bool,
    info: Option<Info>,
) -> Option<f64> {
    let [fw, fd] = thing.footprint;
    let overhang: Option<Vec<(f64, f64)>> = thing
        .overhang
        .as_ref()
        .map(|v| v.iter().map(|&[a, b]| (a, b)).collect());
    let doorway = doorway_tiles(f, r, aside);
    let mut side_list = shuffle(rng, vec![0usize, 1, 2, 3]);
    if let Some(p) = prefer {
        side_list.sort_by_key(|&s| s as f64 != p);
    }
    let along = |side: usize| wall_spots(r, [fw, fd], side);
    let beneath = |f: &Floor, t: [f64; 2]| -> Beneath {
        let k = key(t[0], t[1]);
        if !inside(r, t[0], t[1])
            || f.keep.contains(&k)
            || f.well.as_ref().is_some_and(|w| w.contains(&k))
            || f.shaded.as_ref().is_some_and(|s| s.contains(&k))
            || (aside && doorway.contains(&k))
        {
            return Beneath::No;
        }
        if !f.taken.contains(&k) {
            return Beneath::Free;
        }
        let Some(info) = info else {
            return Beneath::No;
        };
        let o = f.objects.iter().find(|p| {
            if info.layer(&p.def).unwrap_or(Layer::Floor) != Layer::Floor {
                return false;
            }
            let [pw, pd] = info.footprint(&p.def).unwrap_or([1.0, 1.0]);
            let (w, d) = if p.rot % 2.0 == 0.0 {
                (pw, pd)
            } else {
                (pd, pw)
            };
            inside(&Rect::new(p.x, p.z, w, d), t[0], t[1])
        });
        match o.and_then(|o| info.get(&o.def)) {
            Some(th)
                if th.seated == Some(true)
                    && th.fills_wall != Some(true)
                    && th.stairs != Some(true) =>
            {
                Beneath::Under
            }
            _ => Beneath::No,
        }
    };
    let reach = |s: &WallSpot| overhang_tiles(overhang.as_deref(), s.x, s.z, s.rot);
    let walled = |f: &Floor, s: &WallSpot| {
        let edges: Vec<Edge> = if s.side == 0 || s.side == 2 {
            (0..s.w as i32)
                .map(|i| Edge::h(s.x + i as f64, if s.side == 0 { s.z } else { s.z + s.d }))
                .collect()
        } else {
            (0..s.d as i32)
                .map(|i| Edge::v(if s.side == 3 { s.x } else { s.x + s.w }, s.z + i as f64))
                .collect()
        };
        edges.iter().all(|&e| f.edges.is(e, EdgeKind::Wall))
    };
    // Tries one spot: Some(side) if it took it.
    let attempt = |f: &mut Floor, s: WallSpot| -> Option<f64> {
        let tiles = tiles_of(s.x, s.z, s.w, s.d);
        let front = front_tile(s.x, s.z, s.w, s.d, s.rot);
        if !inside(r, front[0], front[1]) {
            return None;
        }
        if thing.against_wall == Some(true) && !walled(f, &s) {
            return None;
        }
        if aside && tiles.iter().any(|t| doorway.contains(t)) {
            return None;
        }
        // A shade over the tiles beside: nobody needs its front, which may be the furniture under it.
        let shade = if overhang.is_some() {
            reach(&s)
        } else {
            vec![]
        };
        let kinds: Vec<Beneath> = shade.iter().map(|&t| beneath(f, t)).collect();
        if kinds.contains(&Beneath::No) {
            return None;
        }
        if tiles
            .iter()
            .any(|t| f.taken.contains(t) || f.keep.contains(t))
            || (overhang.is_none() && !tile_free(f, front))
        {
            return None;
        }
        let n = f.objects.len();
        // (The free floor under its shade is taken from walking, as under a lamp at head height.)
        let under: Vec<Tile> = shade
            .iter()
            .zip(&kinds)
            .filter(|(_, k)| **k == Beneath::Free)
            .map(|(t, _)| key(t[0], t[1]))
            .collect();
        f.taken.extend(tiles.iter().chain(under.iter()).copied());
        f.push(
            placed(def, s.x, s.z, s.rot),
            if overhang.is_some() {
                None
            } else {
                Some(vec![front])
            },
        );
        if reachable(f, r) {
            if overhang.is_some() {
                f.shaded
                    .get_or_insert_with(HashSet::new)
                    .extend(shade.iter().map(|t| key(t[0], t[1])));
            } else {
                f.keep.insert(key(front[0], front[1]));
            }
            return Some(s.side as f64);
        }
        let all: Vec<Tile> = tiles.iter().chain(under.iter()).copied().collect();
        undo(f, n, &all);
        None
    };
    if aside || overhang.is_some() {
        // Out of the way: corners first, whichever side they're on; an arc lamp's shade over a seat first.
        let mut spots: Vec<WallSpot> = Vec::new();
        for &side in &side_list {
            spots.extend(shuffle(rng, along(side)));
        }
        let corner = |s: &WallSpot| {
            ((s.x == r.x || s.x + s.w == r.x + r.w) && (s.z == r.z || s.z + s.d == r.z + r.d))
                as i32
        };
        let over = |s: &WallSpot| {
            (overhang.is_some() && reach(s).iter().all(|&t| beneath(f, t) == Beneath::Under)) as i32
        };
        let mut keyed: Vec<(i32, i32, WallSpot)> = spots
            .into_iter()
            .map(|s| (over(&s), corner(&s), s))
            .collect();
        keyed.sort_by(|a, b| (b.0 - a.0).cmp(&0).then((b.1 - a.1).cmp(&0)));
        for (_, _, s) in keyed {
            if let Some(side) = attempt(f, s) {
                return Some(side);
            }
        }
    } else {
        // Side by side (each side's spots shuffled only once it's reached).
        for &side in &side_list {
            for s in shuffle(rng, along(side)) {
                if let Some(side) = attempt(f, s) {
                    return Some(side);
                }
            }
        }
    }
    None
}

/// The tiles round the tiles inside the room's doors (none unless `aside`).
fn doorway_tiles(f: &Floor, r: &Rect, aside: bool) -> HashSet<Tile> {
    // Tiles round the tiles inside the room's doors.
    let mut doorway: HashSet<Tile> = HashSet::new();
    if aside {
        for (e, k) in f.edges.iter() {
            if k != EdgeKind::Door {
                continue;
            }
            for [x, z] in sides(e) {
                if !inside(r, x, z) {
                    continue;
                }
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        doorway.insert(key(x + dx as f64, z + dz as f64));
                    }
                }
            }
        }
    }
    doorway
}

/// The spots along the wall on `side` for a thing `[fw, fd]` big, its back to the wall.
fn wall_spots(r: &Rect, [fw, fd]: [f64; 2], side: usize) -> Vec<WallSpot> {
    // Back to the wall on `side`, front into the room: rot 0 faces +z (back to the street-side wall).
    let rot = [0.0, 3.0, 2.0, 1.0][side];
    let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
    let mut out = Vec::new();
    if side == 0 || side == 2 {
        let mut x = r.x;
        while x + w <= r.x + r.w {
            out.push(WallSpot {
                side,
                rot,
                w,
                d,
                x,
                z: if side == 0 { r.z } else { r.z + r.d - d },
            });
            x += 1.0;
        }
    } else {
        let mut z = r.z;
        while z + d <= r.z + r.d {
            out.push(WallSpot {
                side,
                rot,
                w,
                d,
                x: if side == 3 { r.x } else { r.x + r.w - w },
                z,
            });
            z += 1.0;
        }
    }
    out
}

/// Every free tile of the room the doors need is still connected, and so is a way to everything in it: its front
/// tile (which must be free), or for chairs one of the free tiles round them; no free floor is shut off behind
/// furniture.
fn reachable(f: &Floor, r: &Rect) -> bool {
    let (w, d) = (r.w as i32, r.d as i32);
    if w <= 0 || d <= 0 {
        return true;
    }
    let (x0, z0) = (r.x as i32, r.z as i32);
    let at = |x: i32, z: i32| ((z - z0) * w + (x - x0)) as usize;
    let within = |x: i32, z: i32| x >= x0 && z >= z0 && x < x0 + w && z < z0 + d;
    let mut free = vec![false; (w * d) as usize];
    let mut needed: Vec<(i32, i32)> = Vec::new();
    for z in z0..z0 + d {
        for x in x0..x0 + w {
            let open = !f.taken.contains(&(x, z));
            free[at(x, z)] = open;
            if open && f.keep.contains(&(x, z)) {
                needed.push((x, z));
            }
        }
    }
    // Per object in the room, the free tiles it can be used from (one must be reached).
    let mut ways: Vec<Vec<(i32, i32)>> = Vec::new();
    for tiles in f.fronts.iter().flatten() {
        let mine: Vec<(i32, i32)> = tiles
            .iter()
            .map(|&[x, z]| key(x, z))
            .filter(|&(x, z)| within(x, z))
            .collect();
        if mine.is_empty() {
            continue;
        }
        let open: Vec<(i32, i32)> = mine.into_iter().filter(|&(x, z)| free[at(x, z)]).collect();
        if open.is_empty() {
            return false;
        }
        ways.push(open);
    }
    let Some(&start) = needed.first().or_else(|| ways.first().map(|w| &w[0])) else {
        return true;
    };
    let mut seen = vec![false; (w * d) as usize];
    seen[at(start.0, start.1)] = true;
    let mut queue = vec![start];
    while let Some((x, z)) = queue.pop() {
        for (nx, nz) in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
            if within(nx, nz) && free[at(nx, nz)] && !seen[at(nx, nz)] {
                seen[at(nx, nz)] = true;
                queue.push((nx, nz));
            }
        }
    }
    if !needed.iter().all(|&(x, z)| seen[at(x, z)])
        || !ways.iter().all(|w| w.iter().any(|&(x, z)| seen[at(x, z)]))
    {
        return false;
    }
    // No free floor shut off behind furniture.
    free.iter().zip(&seen).all(|(&fr, &s)| !fr || s)
}

/// Whether a home washes with nowhere to dry the washing: something on its floors leaves a washed load and nothing
/// works on one (a dryer).
fn washes_without_drying(info: Info, floors: &[Option<&Floor>]) -> bool {
    let infos: Vec<&ObjectInfo> = floors
        .iter()
        .flatten()
        .flat_map(|f| f.objects.iter())
        .filter_map(|o| info.get(&o.def))
        .collect();
    infos.iter().any(|o| o.makes_washed) && !infos.iter().any(|o| o.works_on_washed)
}

/// Things outside the house: the washing line first, for a home that washes with nowhere to dry (behind the house or
/// to its sides, a clear tile all round, by the garden door if it fits), then tables with chairs round them, then a
/// few things.
fn lay_garden(
    cfg: &HouseGenConfig,
    info: Info,
    rng: &mut Rng,
    g: &mut Floor,
    house: &Rect,
    lot: LotCut,
    line: bool,
) {
    let clear = |g: &Floor, x: f64, z: f64| {
        x >= lot.x
            && z >= 0.0
            && x < lot.x + lot.width
            && z < lot.depth
            && (x < house.x - 1.0
                || x > house.x + house.w
                || z < house.z - 1.0
                || z > house.z + house.d)
            && !g.taken.contains(&key(x, z))
    };
    // Behind the house or to its sides (the front garden is left for the path and drive).
    let spot = |rng: &mut Rng, w: f64, d: f64| {
        let x = lot.x + (rng() * (lot.width - w)).floor();
        (x, house.z + (rng() * (lot.depth - house.z - d)).floor())
    };
    // Just outside the garden door, if there is one (else anywhere).
    let back = house.z + house.d;
    let door_x = g
        .edges
        .iter()
        .find(|&(e, k)| k == EdgeKind::Door && e.h && e.zf() == back)
        .map(|(e, _)| e.xf());
    let near = |rng: &mut Rng, w: f64, d: f64| match door_x {
        None => spot(rng, w, d),
        Some(dx) => {
            let x = dx - (w / 2.0).floor() + (rng() * 5.0).floor() - 2.0;
            (x, back + 1.0 + (rng() * 2.0).floor())
        }
    };
    let all_clear =
        |g: &Floor, tiles: &[Tile]| tiles.iter().all(|&(x, z)| clear(g, x as f64, z as f64));
    let washing_line = if line {
        cfg.garden.washing_line.as_ref()
    } else {
        None
    };
    if let Some((wl, [w, d])) = washing_line.and_then(|wl| info.footprint(wl).map(|f| (wl, f))) {
        // Along the lot (its front to the back or to the house), a clear tile all round it.
        for tries in 0..60 {
            let (x, z) = if tries < 20 {
                near(rng, w + 2.0, d + 2.0)
            } else {
                spot(rng, w + 2.0, d + 2.0)
            };
            let tiles = tiles_of(x, z, w + 2.0, d + 2.0);
            if !all_clear(g, &tiles) {
                continue;
            }
            g.taken.extend(tiles);
            let rot = if rng() < 0.5 { 0.0 } else { 2.0 };
            g.push(placed(wl, x + 1.0, z + 1.0, rot), None);
            break;
        }
    }
    // A table with chairs round it, with a clear tile round the chairs (by the garden door if it fits).
    for set in cfg.garden.sets.iter().flatten() {
        if rng() >= set.chance.unwrap_or(1.0) {
            continue;
        }
        let chairs: Vec<&String> = set
            .chairs
            .iter()
            .filter(|d| info.get(d).is_some())
            .collect();
        let tables: Vec<&String> = set
            .tables
            .iter()
            .filter(|d| info.get(d).is_some())
            .collect();
        if chairs.is_empty() || tables.is_empty() {
            continue;
        }
        let chair = (*pick(rng, &chairs)).clone();
        let def = (*pick(rng, &tables)).clone();
        let rot = if rng() < 0.5 { 0.0 } else { 1.0 };
        let table = info.get(&def).unwrap();
        let [fw, fd] = table.footprint;
        let (w, d) = if rot == 1.0 { (fd, fw) } else { (fw, fd) };
        let mut seats = seat_tiles(table, 0.0, 0.0, rot, &[0, 1, 2, 3]);
        seats.truncate(between(rng, set.seats).max(0.0) as usize);
        for tries in 0..30 {
            let (x, z) = if tries < 15 {
                near(rng, w + 4.0, d + 4.0)
            } else {
                spot(rng, w + 4.0, d + 4.0)
            };
            let tiles = tiles_of(x, z, w + 4.0, d + 4.0);
            if !all_clear(g, &tiles) {
                continue;
            }
            g.taken.extend(tiles);
            g.push(placed(&def, x + 2.0, z + 2.0, rot), None);
            for s in &seats {
                g.push(placed(&chair, x + 2.0 + s.x, z + 2.0 + s.z, s.rot), None);
            }
            break;
        }
    }
    // As many as the garden has room for (`area` m² of it each), within `count`.
    let open = lot.width * (lot.depth - house.z) - (house.w + 2.0) * (house.d + 1.0);
    let [few, most] = cfg.garden.count;
    let count = match cfg.garden.area.filter(|&a| a != 0.0) {
        Some(area) => few.max(most.min(js::round(open / area))),
        None => between(rng, cfg.garden.count),
    };
    let (mut n, mut tries) = (0.0, 0);
    while n < count && tries < 40 {
        tries += 1;
        let def = pick(rng, &cfg.garden.objects).clone();
        let Some([w, d]) = info.footprint(&def) else {
            continue;
        };
        let (x, z) = spot(rng, w, d);
        let mut tiles: Vec<Tile> = Vec::new();
        let mut dz = -1.0;
        while dz <= d {
            let mut dx = -1.0;
            while dx <= w {
                tiles.push(key(x + dx, z + dz));
                dx += 1.0;
            }
            dz += 1.0;
        }
        if !all_clear(g, &tiles) {
            continue;
        }
        // A tree's crown keeps clear of the house.
        let crown = info.get(&def).and_then(|o| o.crown).unwrap_or(0.0);
        if crown > 0.0
            && !crown_clear(
                g.edges.iter().map(|(e, _)| e),
                x + w / 2.0,
                z + d / 2.0,
                crown,
            )
        {
            continue;
        }
        g.taken.extend(tiles);
        let rot = ((rng() * 4.0).floor() as i32 & 2) as f64;
        g.push(placed(&def, x, z, rot), None);
        n += 1.0;
    }
}

/// Unit edges merged into wall runs, and the doors and windows in them.
pub struct EdgesOut {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
}

/// Unit edges merged into wall runs (grouped by line in the order the lines first come; each line's runs in order).
fn edges_out_of(edges: impl Iterator<Item = (Edge, Option<EdgeKind>)>) -> EdgesOut {
    let (mut doors, mut windows) = (Vec::new(), Vec::new());
    let mut h: Vec<(i32, Vec<i32>)> = Vec::new();
    let mut v: Vec<(i32, Vec<i32>)> = Vec::new();
    let mut hi: HashMap<i32, usize> = HashMap::new();
    let mut vi: HashMap<i32, usize> = HashMap::new();
    for (e, kind) in edges {
        let (list, at, line, along) = if e.h {
            (&mut h, &mut hi, e.z, e.x)
        } else {
            (&mut v, &mut vi, e.x, e.z)
        };
        let i = *at.entry(line).or_insert_with(|| {
            list.push((line, Vec::new()));
            list.len() - 1
        });
        list[i].1.push(along);
        let axis = if e.h { Axis::X } else { Axis::Z };
        match kind {
            Some(EdgeKind::Door) => doors.push(Door {
                x: e.xf(),
                z: e.zf(),
                axis,
            }),
            Some(EdgeKind::Window) => windows.push(Door {
                x: e.xf(),
                z: e.zf(),
                axis,
            }),
            _ => {}
        }
    }
    let mut walls: Vec<Wall> = Vec::new();
    let runs = |list: &mut Vec<i32>, emit: &mut dyn FnMut(f64, f64)| {
        list.sort_unstable();
        let mut start = list[0];
        for i in 1..=list.len() {
            if i < list.len() && list[i] == list[i - 1] + 1 {
                continue;
            }
            emit(start as f64, (list[i - 1] + 1) as f64);
            if i < list.len() {
                start = list[i];
            }
        }
    };
    for (z, xs) in h.iter_mut() {
        let z = *z as f64;
        runs(xs, &mut |a, b| walls.push([a, z, b, z]));
    }
    for (x, zs) in v.iter_mut() {
        let x = *x as f64;
        runs(zs, &mut |a, b| walls.push([x, a, x, b]));
    }
    EdgesOut {
        walls,
        doors,
        windows,
    }
}

fn edges_out(f: &Floor) -> EdgesOut {
    edges_out_of(f.edges.iter().map(|(e, k)| (e, Some(k))))
}

// ---- flats, stair halls and the floors above places ---------------------------------------

/// A floor laid out by `generate_flat`, `stair_hall` or `place_floor`: its walls, doors, windows, things and rooms as
/// planned.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FloorPlan {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
    pub objects: Vec<Placement>,
    pub rooms: Vec<PlannedRoom>,
}

/// A flat as `generate_flat` lays it out, in its frame (`FlatFrame`): its front door first.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FlatPlan {
    /// Its class's label (`classes.flat`).
    pub class: String,
    pub bedrooms: f64,
    pub description: String,
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
    pub objects: Vec<Placement>,
    pub rooms: Vec<PlannedRoom>,
}

/// Which walls of a flat's frame are against a neighbour's (no windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blind {
    /// x = 0.
    Start,
    /// x = `w`.
    End,
    /// z = `d`.
    Far,
}

/// The frame a flat is laid out in: `w` tiles along the stair hall, `d` away from it. Its front door is in the wall
/// to the hall (z = 0), on one of the tiles from `door[0]` to `door[1]`, and that wall has no windows; nor have the
/// walls `blind` names.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatFrame {
    pub w: f64,
    pub d: f64,
    pub door: [f64; 2],
    pub blind: Vec<Blind>,
}

/// A flat laid out and furnished from its rooms' own recipes, as anyone's (`attempt_flat`), kept so that
/// furnishing it for one household or another only does that (`refit`).
struct FlatBase {
    g: Floor,
    has: HashSet<String>,
    fit_seed: f64,
    seed: f64,
    empty: Snapshot,
    own: Snapshot,
    out: FlatPlan,
}

/// Flats laid out (`flatBase`) by frame and seed: kept for the config and content they were made with (whoever
/// holds one keeps it with them).
#[derive(Default)]
pub struct FlatBases {
    map: HashMap<String, Option<FlatBase>>,
}

/// A flat of the `flat` class in `frame`: one storey, its rooms split as a house's, its front door from the hall into
/// a shared room, windows in its outside walls only, no garden door and nothing outside. Furnished for `residents` as
/// a house is (the layout the same for anyone). Seeded. `bases`: the flats laid out so far with this config and
/// content.
#[allow(clippy::too_many_arguments)]
pub fn generate_flat(
    cfg: &HouseGenConfig,
    info: &ObjectInfos,
    frame: &FlatFrame,
    seed: f64,
    lamp_tiles: f64,
    window_tiles: f64,
    residents: Option<&Furnishing>,
    bases: &mut FlatBases,
) -> Option<FlatPlan> {
    let info = Info::new(info);
    let at = format!(
        "{}:{}:{}:{:?}:{:?}:{}:{}",
        js::number_to_string(seed),
        frame.w,
        frame.d,
        frame.door,
        frame.blind,
        lamp_tiles,
        window_tiles
    );
    let base = bases.map.entry(at).or_insert_with(|| {
        let cls = cfg.classes.get("flat")?;
        (0..16).find_map(|attempt| {
            attempt_flat(
                cfg,
                info,
                cls,
                frame,
                &mut random(seed * 31.0 + attempt as f64),
                lamp_tiles,
                window_tiles,
            )
        })
    });
    let base = base.as_mut()?;
    base.own.back(&mut base.g);
    let fit = {
        let rooms: Vec<(u32, usize, &Room)> = base
            .g
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| (base.g.id, i, r))
            .collect();
        fit_for(cfg, info, &mut random(base.fit_seed), &rooms, residents)
    };
    refit(
        cfg,
        info,
        &mut base.g,
        &base.has,
        lamp_tiles,
        &fit,
        base.seed,
        &base.empty,
        &base.own,
    );
    // A flat has no garden for a washing line: a washer with nowhere to dry the washing goes.
    let g = &base.g;
    let drying = !washes_without_drying(info, &[Some(g)]);
    let washes = |d: &str| info.get(d).is_some_and(|o| o.makes_washed);
    let gone: HashSet<Tile> = if drying {
        HashSet::new()
    } else {
        g.objects
            .iter()
            .filter(|o| washes(&o.def))
            .flat_map(|o| {
                let [a, b] = info.footprint(&o.def).unwrap();
                let (w, d) = if o.rot % 2.0 == 0.0 { (a, b) } else { (b, a) };
                tiles_of(o.x, o.z, w, d)
            })
            .collect()
    };
    // (With what stood on it.)
    let keep = |o: &Placed| {
        drying
            || (!washes(&o.def)
                && !(info.layer(&o.def) == Some(Layer::Surface) && gone.contains(&key(o.x, o.z))))
    };
    let plan = FlatPlan {
        objects: g
            .objects
            .iter()
            .filter(|o| keep(o))
            .map(placement)
            .collect(),
        ..base.out.clone()
    };
    base.own.back(&mut base.g);
    Some(plan)
}

fn attempt_flat(
    cfg: &HouseGenConfig,
    info: Info,
    cls: &HouseClass,
    frame: &FlatFrame,
    rng: &mut Rng,
    lamp_tiles: f64,
    window_tiles: f64,
) -> Option<FlatBase> {
    let rect = Rect::new(0.0, 0.0, frame.w, frame.d);
    let floor = rect.w * rect.d;
    let mut bedrooms = between(rng, cls.bedrooms);
    let living = rng() < cls.living;
    let mut kinds: Vec<String> = vec!["kitchen".into()];
    if living {
        kinds.push("living".into());
    }
    kinds.extend(std::iter::repeat_n(
        "bedroom".to_string(),
        bedrooms as usize,
    ));
    kinds.push("bathroom".into());
    let ms2 = |k: &str| min_side(cfg, k) * min_side(cfg, k);
    let most = |kinds: &[String]| kinds.iter().fold(0.0, |n, k| n + cap_area(cfg, k));
    let least = |kinds: &[String], more: &[&str]| {
        kinds
            .iter()
            .map(String::as_str)
            .chain(more.iter().copied())
            .fold(0.0, |n, k| n + ms2(k))
    };
    let stretched = |kinds: &[String]| most(kinds) < floor * ROOM_SLACK;
    // A floor too small for its bedrooms: fewer of them.
    while least(&kinds, &[]) * LEAST_SLACK > floor && bedrooms > 1.0 {
        let at = kinds.iter().position(|k| k == "bedroom").unwrap();
        kinds.remove(at);
        bedrooms -= 1.0;
    }
    if least(&kinds, &[]) * LEAST_SLACK > floor {
        return None;
    }
    let add = |kinds: &mut Vec<String>, kind: &str| {
        if stretched(kinds)
            && (kind == "bathroom" || !kinds.iter().any(|k| k == kind))
            && least(kinds, &[kind]) * LEAST_SLACK <= floor
        {
            kinds.push(kind.to_string());
        }
    };
    let extras: Vec<_> = cfg
        .extras
        .iter()
        .flatten()
        .filter(|e| {
            cfg.rooms.get(&e.kind).is_some()
                && bedrooms >= e.min_bedrooms.unwrap_or(0.0)
                && chance_of(&e.chance, "flat") > 0.0
        })
        .collect();
    let drawn: Vec<_> = extras
        .iter()
        .filter(|e| rng() < chance_of(&e.chance, "flat"))
        .collect();
    for e in drawn {
        add(&mut kinds, &e.kind);
    }
    // Floor to spare still: another bedroom (three at most), then the other extras.
    while stretched(&kinds) && bedrooms < 3.0 && least(&kinds, &["bedroom"]) * LEAST_SLACK <= floor
    {
        kinds.push("bedroom".into());
        bedrooms += 1.0;
    }
    for e in &extras {
        add(&mut kinds, &e.kind);
    }
    let open_plan = rng() < cfg.open_plan;
    let blind = |b: Blind| frame.blind.contains(&b);
    // Every room against an outside wall (the hall's is none), for its window.
    let outside = |r: &Rect| {
        (r.z + r.d == rect.z + rect.d && !blind(Blind::Far))
            || (r.x == rect.x && !blind(Blind::Start))
            || (r.x + r.w == rect.x + rect.w && !blind(Blind::End))
    };
    let mut g = floor_plan(cfg, rng, rect, &kinds, &mut |f, rng| {
        f.rooms.iter().all(|r| outside(&r.r))
            && flat_door(f, &rect, frame.door, rng)
            && connect(f, rng, open_plan)
    })?;
    let blind_edge = |e: Edge| {
        let (x, z) = (e.xf(), e.zf());
        if e.h {
            z == rect.z || (z == rect.z + rect.d && blind(Blind::Far))
        } else {
            (x == rect.x && blind(Blind::Start)) || (x == rect.x + rect.w && blind(Blind::End))
        }
    };
    windows(cfg, rng, &mut g, &rect, window_tiles, Some(&blind_edge));
    // Daylight in every room: a window in one of its own walls.
    let lit = |r: &Rect| {
        g.edges
            .iter()
            .any(|(e, k)| k == EdgeKind::Window && sides(e).iter().any(|&[x, z]| inside(r, x, z)))
    };
    if !g.rooms.iter().all(|r| lit(&r.r)) {
        return None;
    }
    // (Who lives there draws numbers of its own: the rest of the flat is the same for anyone.)
    let fit_seed = seed_of(rng);
    let has: HashSet<String> = kinds.iter().cloned().collect();
    let empty = Snapshot::of(&g);
    let seed = furnish_own(cfg, info, rng, &mut g, &has, lamp_tiles)?;
    let mut e = edges_out(&g);
    // The front door first (the hall's side).
    e.doors
        .sort_by_key(|d| !(d.axis == Axis::X && d.z == rect.z));
    let words = ["no", "one", "two", "three", "four"];
    let mut parts: Vec<String> = vec![format!(
        "{} bedroom{}",
        words
            .get(bedrooms as usize)
            .map_or_else(|| js::number_to_string(bedrooms), |w| w.to_string()),
        if bedrooms == 1.0 { "" } else { "s" }
    )];
    if kinds.iter().any(|k| k == "living") {
        parts.push(
            if has_open_plan(&g) {
                "an open kitchen and living room"
            } else {
                "a living room"
            }
            .into(),
        );
    }
    let mut labels: Vec<Option<String>> = Vec::new();
    for k in &kinds {
        let l = cfg
            .extras
            .iter()
            .flatten()
            .find(|x| &x.kind == k)
            .and_then(|x| x.label.clone());
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    parts.extend(labels.into_iter().flatten().filter(|l| !l.is_empty()));
    let out = FlatPlan {
        class: cls.label.clone(),
        bedrooms,
        description: format!("A {} with {}.", cls.label, list_of(&parts)),
        walls: e.walls,
        doors: e.doors,
        windows: e.windows,
        objects: vec![],
        rooms: planned(&g.rooms),
    };
    let own = Snapshot::of(&g);
    Some(FlatBase {
        g,
        has,
        fit_seed,
        seed,
        empty,
        own,
        out,
    })
}

/// A flat's front door: from the hall (z = `rect.z`) into its entrance hall (false if it has one that isn't on the
/// hall's side), else its living room, kitchen or dining room, on one of the tiles from `from` to `to`.
fn flat_door(f: &mut Floor, rect: &Rect, [from, to]: [f64; 2], rng: &mut Rng) -> bool {
    let facing = |r: &Rect| r.z == rect.z;
    let edges = |r: &Rect| -> Vec<Edge> {
        (0..r.w as i32)
            .map(|i| r.x + i as f64)
            .filter(|&x| x >= from && x <= to)
            .map(|x| Edge::h(x, rect.z))
            .collect()
    };
    // (An entrance hall is the way in, or the plan won't do.)
    if f.rooms
        .iter()
        .any(|r| r.kind == "entry" && !(facing(&r.r) && !edges(&r.r).is_empty()))
    {
        return false;
    }
    for kind in PUBLIC {
        let rooms: Vec<Rect> = f
            .rooms
            .iter()
            .filter(|r| r.kind == kind && facing(&r.r))
            .map(|r| r.r)
            .collect();
        for r in rooms {
            let e = edges(&r);
            if !e.is_empty() {
                return door(f, rng, &e);
            }
        }
    }
    false
}

/// Whether every room of floor `f` can be walked into from tile `from` (through doors and open walls, round what
/// stands on it).
fn reaches_all(f: &Floor, [x0, z0]: [f64; 2]) -> bool {
    let open = |e: Edge| f.edges.get(e).is_none_or(|k| k == EdgeKind::Door);
    // (The tile walked from counts wherever it is.)
    let floor = |x: f64, z: f64| {
        (x == x0 && z == z0)
            || (f.rooms.iter().any(|r| inside(&r.r, x, z)) && !f.taken.contains(&key(x, z)))
    };
    let seen = walked(&[[x0, z0]], &floor, &open);
    f.rooms.iter().all(|r| {
        tiles_of(r.r.x, r.r.z, r.r.w, r.r.d)
            .iter()
            .any(|t| seen.contains(t))
    })
}

// ---- the unit-edge model ----------------------------------------------------------------

/// Walls as unit edges (`h:x:z` along x on line z, `v:x:z` along z on line x).
pub fn unit_edges<'a>(walls: impl IntoIterator<Item = &'a Wall>) -> HashSet<Edge> {
    let mut out = HashSet::new();
    for &[x0, z0, x1, z1] in walls {
        if z0 == z1 {
            let mut x = x0.min(x1);
            while x < x0.max(x1) {
                out.insert(Edge::h(x, z0));
                x += 1.0;
            }
        } else {
            let mut z = z0.min(z1);
            while z < z0.max(z1) {
                out.insert(Edge::v(x0, z));
                z += 1.0;
            }
        }
    }
    out
}

/// The tiles beside (`x`, `z`) and the unit edge between it and each.
pub fn beside_tiles(x: f64, z: f64) -> [(f64, f64, Edge); 4] {
    [
        (x + 1.0, z, Edge::v(x + 1.0, z)),
        (x - 1.0, z, Edge::v(x, z)),
        (x, z + 1.0, Edge::h(x, z + 1.0)),
        (x, z - 1.0, Edge::h(x, z)),
    ]
}

/// The floor tiles walked to from `starts` (`floor`: a tile of the floor; `open`: an edge one walks through).
pub fn walked(
    starts: &[[f64; 2]],
    floor: &dyn Fn(f64, f64) -> bool,
    open: &dyn Fn(Edge) -> bool,
) -> HashSet<Tile> {
    let mut seen: HashSet<Tile> = HashSet::new();
    let mut queue: Vec<[f64; 2]> = Vec::new();
    for &[x, z] in starts {
        if floor(x, z) && seen.insert(key(x, z)) {
            queue.push([x, z]);
        }
    }
    while let Some([x, z]) = queue.pop() {
        for (nx, nz, e) in beside_tiles(x, z) {
            let k = key(nx, nz);
            if seen.contains(&k) || !floor(nx, nz) || !open(e) {
                continue;
            }
            seen.insert(k);
            queue.push([nx, nz]);
        }
    }
    seen
}

/// A thing's footprint as it stands (tiles along x and z: turned a quarter, its width and depth swap).
pub fn thing_size(def: &str, rot: f64, info: &ObjectInfoMap) -> [f64; 2] {
    let [fw, fd] = info.get(def).map_or([1.0, 1.0], |o| o.footprint);
    if rot % 2.0 == 0.0 { [fw, fd] } else { [fd, fw] }
}

/// The tiles a thing takes (its footprint turned).
pub fn thing_tiles(o: &Placement, info: &ObjectInfoMap) -> Vec<Tile> {
    let [w, d] = thing_size(&o.def, o.rot, info);
    tiles_of(o.x, o.z, w, d)
}

/// A stair hall of a building of flats: where it is and how it's stood (see `stair_hall`).
pub struct StairHallSpec {
    pub rect: Rect,
    pub storeys: f64,
    pub up: [f64; 2],
    pub door: f64,
    pub back: bool,
}

/// A stair hall of a building of flats: `rect` (its first row at the street), `storeys` high. On the
/// ground its street door and (`back`) a door to the yard behind, both in column `door`; windows in its front and back
/// walls elsewhere. Its flights stand in columns `up[0]` (from the ground, climbing away from the street) and `up[1]`
/// (from storey 1, climbing back); every storey lit from its ceiling, nothing over the stairs.
pub fn stair_hall(
    cfg: &HouseGenConfig,
    info: &ObjectInfos,
    spec: &StairHallSpec,
    lamp_tiles: f64,
) -> Vec<FloorPlan> {
    let info = Info::new(info);
    let rect = spec.rect;
    let len = stair_len(cfg, info);
    let (first, back) = (rect.z, rect.z + rect.d);
    let room = Room {
        r: rect,
        kind: "hall".into(),
    };
    // The flights: climbing away from the street (foot at the front), and back towards it.
    let flights: [(Placed, [f64; 2], [f64; 2]); 2] = [
        (
            placed(&cfg.stairs, spec.up[0], first + 1.0, 2.0),
            [spec.up[0], first],
            [spec.up[0], first + 1.0 + len],
        ),
        (
            placed(&cfg.stairs, spec.up[1], first + 1.0, 0.0),
            [spec.up[1], first + 1.0 + len],
            [spec.up[1], first],
        ),
    ];
    let steps = |o: &Placed| {
        (0..len as i32)
            .map(|i| key(o.x, o.z + i as f64))
            .collect::<Vec<_>>()
    };
    let mut out = Vec::new();
    let mut k = 0.0;
    while k < spec.storeys {
        let mut f = Floor::new(vec![room.clone()]);
        walls(&mut f);
        let mut x = rect.x;
        while x < rect.x + rect.w {
            f.edges.set(
                Edge::h(x, first),
                if k == 0.0 && x == spec.door {
                    EdgeKind::Door
                } else {
                    EdgeKind::Window
                },
            );
            f.edges.set(
                Edge::h(x, back),
                if k == 0.0 && x == spec.door && spec.back {
                    EdgeKind::Door
                } else {
                    EdgeKind::Window
                },
            );
            x += 1.0;
        }
        // The flight up from this storey, and the stairwell of the one from below with its landing.
        if k + 1.0 < spec.storeys {
            let up = &flights[k as usize];
            f.push(up.0.clone(), Some(vec![up.1]));
            f.taken.extend(steps(&up.0));
            f.keep.insert(key(up.1[0], up.1[1]));
        }
        if k > 0.0 {
            let below = &flights[k as usize - 1];
            f.taken.extend(steps(&below.0));
            f.keep.insert(key(below.2[0], below.2[1]));
        }
        lights(cfg, info, &mut f, &room, lamp_tiles);
        let e = edges_out(&f);
        out.push(FloorPlan {
            walls: e.walls,
            doors: e.doors,
            windows: e.windows,
            objects: f.objects.iter().map(placement).collect(),
            rooms: planned(std::slice::from_ref(&room)),
        });
        k += 1.0;
    }
    out
}

/// A storey above a named place's ground floor: the building's box, a `hall` over its stairs (two columns along one
/// side wall, the whole depth), the flight `here` standing in it up to the storey above (none on the top storey) and
/// the one from below (`below`: its stairwell and landing here); off the hall, as many rooms as the floor takes, of
/// the kinds `floors[use].rooms` lists in turn, each with a door off the hall, windows in the outside walls,
/// furnished and lit. Seeded; None if no plan fits.
#[allow(clippy::too_many_arguments)]
pub fn place_floor(
    cfg: &HouseGenConfig,
    info: &ObjectInfos,
    bx: &Rect,
    hall: &Rect,
    here: Option<&Placement>,
    below: &Placement,
    use_: &str,
    seed: f64,
    lamp_tiles: f64,
    window_tiles: f64,
) -> Option<FloorPlan> {
    let info = Info::new(info);
    let list: Vec<String> = cfg
        .floors
        .as_ref()
        .and_then(|f| f.get(use_).or(f.get("office")))
        .map(|f| {
            f.rooms
                .iter()
                .filter(|k| cfg.rooms.get(k).is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        return None;
    }
    let len = stair_len(cfg, info);
    let steps = |o: &Placement| {
        (0..len as i32)
            .map(|i| key(o.x, o.z + i as f64))
            .collect::<Vec<_>>()
    };
    // Where each flight is used from: its foot (rot 2 climbs towards +z, rot 0 towards -z) and the landing at its top.
    let foot = |o: &Placement| {
        if o.rot == 2.0 {
            [o.x, o.z - 1.0]
        } else {
            [o.x, o.z + len]
        }
    };
    let landing = |o: &Placement| {
        if o.rot == 2.0 {
            [o.x, o.z + len]
        } else {
            [o.x, o.z - 1.0]
        }
    };
    let blocked: HashSet<Tile> = steps(below)
        .into_iter()
        .chain(here.map(steps).unwrap_or_default())
        .collect();
    let door_ok = |e: Edge| !sides(e).iter().any(|&[x, z]| blocked.contains(&key(x, z)));
    let rest = if hall.x == bx.x {
        Rect::new(bx.x + hall.w, bx.z, bx.w - hall.w, bx.d)
    } else {
        Rect::new(bx.x, bx.z, bx.w - hall.w, bx.d)
    };
    let area = rest.w * rest.d;
    let fewest = 1f64.max(
        (area
            / list
                .iter()
                .map(|k| cap_area(cfg, k))
                .fold(f64::NEG_INFINITY, f64::max))
        .ceil(),
    );
    for attempt in 0..24 {
        let mut rng = random(seed * 31.0 + attempt as f64);
        let n = fewest + (attempt % 4) as f64;
        let kinds: Vec<String> = (0..n as usize)
            .map(|i| list[i % list.len()].clone())
            .collect();
        let Some(mut f) = off_hall(cfg, &mut rng, *hall, rest, &kinds, false, Some(&door_ok))
        else {
            continue;
        };
        if let Some(here) = here {
            let [fx, fz] = foot(here);
            f.push(
                Placed {
                    def: here.def.clone(),
                    x: here.x,
                    z: here.z,
                    rot: here.rot,
                    turn: here.turn,
                    offset: here.offset,
                    ..Default::default()
                },
                Some(vec![[fx, fz]]),
            );
            f.keep.insert(key(fx, fz));
        }
        f.taken.extend(blocked.iter().copied());
        let [lx, lz] = landing(below);
        f.keep.insert(key(lx, lz));
        // Every room reached from the landing (the stairs may stand where the corridor meets the hall).
        if !reaches_all(&f, [lx, lz]) {
            continue;
        }
        windows(cfg, &mut rng, &mut f, bx, window_tiles, None);
        let fit = Fit {
            plans: HashMap::new(),
            keep: Box::new(|_| true),
            shell: false,
        };
        let has: HashSet<String> = kinds.iter().cloned().collect();
        if !furnish(cfg, info, &mut rng, &mut f, &has, lamp_tiles, &fit) {
            continue;
        }
        let e = edges_out(&f);
        return Some(FloorPlan {
            walls: e.walls,
            doors: e.doors,
            windows: e.windows,
            objects: f.objects.iter().map(placement).collect(),
            rooms: planned(&f.rooms),
        });
    }
    None
}

/// Unit edges merged into wall runs, the lines in order.
pub fn wall_runs(edges: &HashSet<Edge>) -> Vec<Wall> {
    let mut list: Vec<Edge> = edges.iter().copied().collect();
    // (Sorted by line and then along it: the goldens pin the runs' order.)
    list.sort_by_key(|e| {
        (
            !e.h,
            if e.h { e.z } else { e.x },
            if e.h { e.x } else { e.z },
        )
    });
    edges_out_of(list.into_iter().map(|e| (e, None))).walls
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

    /// Each item's hash against the golden's; with `G05_FULL` set, every item's canonical JSON written there too (to
    /// diff by hand).
    pub(crate) struct Check {
        bad: Vec<String>,
        full: Vec<String>,
    }

    impl Check {
        pub(crate) fn new() -> Check {
            Check {
                bad: vec![],
                full: vec![],
            }
        }
        pub(crate) fn hash<T: serde::Serialize>(&mut self, label: String, v: &T, want: &Value) {
            let s = canon(v);
            if crate::bless::held(fnv(&s).into(), want).is_err() {
                self.bad.push(label.clone());
            }
            self.full.push(format!("{label}\t{s}"));
        }
        pub(crate) fn done(self, file: &str) {
            crate::bless::done();
            if let Ok(dir) = std::env::var("G05_FULL") {
                std::fs::write(format!("{dir}.{file}"), self.full.join("\n") + "\n").unwrap();
            }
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
        check.done("houses");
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
        check.done("flats");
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
}
