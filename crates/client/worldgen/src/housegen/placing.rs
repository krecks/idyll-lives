//! Placing a thing on the floor, wall, ceiling or rug layer of a room, and the checks that it leaves the room walkable.

use super::*;

/// The layers things that take no floor go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MountLayer {
    Wall = 1,
    Ceiling = 2,
    Rug = 3,
}

/// One thing on the wall, ceiling or rug layer of room `r` (it never blocks anything): on a wall, its back on wall
/// edges (or window ones, for what goes over a window); from the ceiling, over a free spot; a rug, in the middle of
/// the room. Never on the stairs, and its front inside the room. `near`: from the ceiling, as near this tile as
/// there's room.
#[allow(clippy::too_many_arguments)]
pub(super) fn mount(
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
pub(super) fn place(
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
pub(super) fn reachable(f: &Floor, r: &Rect) -> bool {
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
pub(super) fn washes_without_drying(info: Info, floors: &[Option<&Floor>]) -> bool {
    let infos: Vec<&ObjectInfo> = floors
        .iter()
        .flatten()
        .flat_map(|f| f.objects.iter())
        .filter_map(|o| info.get(&o.def))
        .collect();
    infos.iter().any(|o| o.makes_washed) && !infos.iter().any(|o| o.works_on_washed)
}
