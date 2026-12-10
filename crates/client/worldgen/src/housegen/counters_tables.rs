//! A kitchen's counter run and the tables with chairs round them.

use super::*;

/// A kitchen's counter run: the pieces of `run.with` in a random order among plain segments, side by side along one
/// wall, each used from the row in front. Along a wall with `run.clear` rows of room in front of it if there's one,
/// shorter if the walls are short; if no wall has room, the pieces go against the walls one by one. The side it went
/// on (None one by one), Err if a piece that must come doesn't fit.
pub(super) fn counter_run(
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
pub(super) struct Seat {
    pub(super) x: f64,
    pub(super) z: f64,
    pub(super) rot: f64,
}

/// The tiles round a table where chairs go, each with the way a chair there faces the table, best first: down its
/// long sides from the middle out, across from each other, then its ends. `sides`: only these (0: the -z side, 1:
/// +x, 2: +z, 3: -x).
pub(super) fn seat_tiles(
    table: &ObjectInfo,
    x: f64,
    z: f64,
    rot: f64,
    sides: &[usize],
) -> Vec<Seat> {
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
pub(super) fn table_set(
    f: &mut Floor,
    r: &Rect,
    info: Info,
    rng: &mut Rng,
    set: &TableSet,
) -> bool {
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
