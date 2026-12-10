//! Flats, stair halls and the floors above places.

use super::*;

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
