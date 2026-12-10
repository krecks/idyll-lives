//! Small things on tops, and keeping them within reach.

use super::*;

/// Small things on tops in room `r`: each on the emptiest top of a kind it may go on (a table's in its middle,
/// elsewhere anywhere free; never a hob's or a sink's, nor one whose model brings its own things), facing about the
/// way its host does, listed right after its host.
pub(super) fn on_tops(f: &mut Floor, r: &Rect, info: Info, rng: &mut Rng, slot: &TopSlot) {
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
pub(super) fn drop_out_of_reach(f: &mut Floor, r: &Rect, info: Info) {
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
