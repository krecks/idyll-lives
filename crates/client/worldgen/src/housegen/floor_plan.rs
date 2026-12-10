//! The floor plans: a storey's rooms by guillotine split, the walls and doors between them, stairs, upper floors and a
//! basement.

use super::*;

/// How much more floor the rooms may take than a storey has: room for the plan to fall into rectangles.
pub(super) const ROOM_SLACK: f64 = 1.2;
/// How much more floor than its rooms' least a storey needs to fall into rooms at all.
pub(super) const LEAST_SLACK: f64 = 1.4;

/// The most a room of this kind may measure, `[short side, long side]`.
fn cap(cfg: &HouseGenConfig, k: &str) -> [f64; 2] {
    cfg.rooms
        .get(k)
        .and_then(|s| s.max_side)
        .unwrap_or([f64::INFINITY, f64::INFINITY])
}

pub(super) fn cap_area(cfg: &HouseGenConfig, k: &str) -> f64 {
    let [a, b] = cap(cfg, k);
    a * b
}

pub(super) fn min_side(cfg: &HouseGenConfig, k: &str) -> f64 {
    cfg.rooms
        .get(k)
        .expect("a room kind with a recipe")
        .min_side
}

pub(super) fn weight(cfg: &HouseGenConfig, k: &str) -> f64 {
    cfg.rooms.get(k).expect("a room kind with a recipe").weight
}

/// Whether a room of kind `k` may measure `w` by `d`.
pub(super) fn fits(cfg: &HouseGenConfig, k: &str, w: f64, d: f64) -> bool {
    let [a, b] = cap(cfg, k);
    w.min(d) >= min_side(cfg, k) && w.min(d) <= a && w.max(d) <= b
}

/// Splits `rect` among `kinds` (a guillotine plan) so that `doors` can join the rooms; None if they don't fit.
pub(super) fn floor_plan(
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

pub(super) fn split(
    cfg: &HouseGenConfig,
    rng: &mut Rng,
    r: Rect,
    kinds: &[String],
) -> Option<Vec<Room>> {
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
pub(super) fn walls(f: &mut Floor) {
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
pub(super) fn shared(a: &Rect, b: &Rect) -> Vec<Edge> {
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
pub(super) fn sides(e: Edge) -> [[f64; 2]; 2] {
    let (x, z) = (e.xf(), e.zf());
    if e.h {
        [[x, z - 1.0], [x, z]]
    } else {
        [[x - 1.0, z], [x, z]]
    }
}

/// Puts a door on one of `edges` (not at a corner where possible) and keeps its tiles clear.
pub(super) fn door(f: &mut Floor, rng: &mut Rng, edges: &[Edge]) -> bool {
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

pub(super) const PUBLIC: [&str; 4] = ["entry", "living", "kitchen", "dining"];

/// The front door, from the street into the entrance hall (false if the house has one that isn't on the street) or
/// the living room, else the kitchen or the dining room; never a bedroom or a bathroom.
pub(super) fn front_door(f: &mut Floor, house: &Rect, rng: &mut Rng) -> bool {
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
pub(super) fn connect(f: &mut Floor, rng: &mut Rng, open_plan: bool) -> bool {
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
pub(super) fn garden_door(f: &mut Floor, house: &Rect, rng: &mut Rng) {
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

pub(super) fn has_open_plan(f: &Floor) -> bool {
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
pub(super) fn stair_len(cfg: &HouseGenConfig, info: Info) -> f64 {
    info.footprint(&cfg.stairs).map_or(4.0, |f| f[1])
}

/// Stairs along an outside wall of the living room, the entrance hall or the dining room (climbing away from the
/// street), and the storey above: a hall over the stairs, the other rooms in a row off it, each with a door; on a
/// floor too wide for that, a corridor from the hall across the floor with rooms either side.
pub(super) fn upper_floor(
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
pub(super) fn off_hall(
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
pub(super) fn basement_floor(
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
pub(super) fn cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    (b - a)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Ascending by number, as `(a, b) => a - b` sorts (stable).
pub(super) fn cmp_asc(a: f64, b: f64) -> std::cmp::Ordering {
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
pub(super) fn row(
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
