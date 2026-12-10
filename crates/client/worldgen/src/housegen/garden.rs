//! Things outside the house, and the edges a floor hands on.

use super::*;

/// Things outside the house: the washing line first, for a home that washes with nowhere to dry (behind the house or
/// to its sides, a clear tile all round, by the garden door if it fits), then tables with chairs round them, then a
/// few things.
pub(super) fn lay_garden(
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
pub(super) fn edges_out_of(edges: impl Iterator<Item = (Edge, Option<EdgeKind>)>) -> EdgesOut {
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

pub(super) fn edges_out(f: &Floor) -> EdgesOut {
    edges_out_of(f.edges.iter().map(|(e, k)| (e, Some(k))))
}
