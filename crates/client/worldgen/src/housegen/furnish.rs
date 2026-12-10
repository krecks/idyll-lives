//! Windows and the furnishing of each room: what a room is fitted with, sleepers, lights, and the tile bookkeeping.

use super::*;

/// Windows along each room's outside walls: one every so many tiles (`windows.spacing`), a bathroom one. A room
/// they leave short of daylight gets more on its outside walls, away from the others first, at a corner of the house
/// or beside a door if need be. Never in a door's place, nor where the stairs run along the wall, nor on a wall
/// `blind` says is no outside wall (a flat's wall to the stair hall).
pub(super) fn windows(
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
pub(super) struct Plan {
    kind: String,
    spec: RoomSpec,
}

/// What the rooms of a house become for the people living in it: per room (floor id, room index), the recipes to
/// try in turn before its own (`plans`). `keep`: whether a thing belongs in the house.
pub(super) struct Fit {
    pub(super) plans: HashMap<(u32, usize), Vec<Plan>>,
    pub(super) keep: Box<dyn Fn(&ObjectInfo) -> bool>,
    /// A shell: every room furnished as `shell_plan` has it.
    pub(super) shell: bool,
}

/// Who sleeps where (config `residents`): the biggest bedrooms first, a couple's with a bed for two, an adult's with
/// any bed, a child's with a child's bed and toys; short of bedrooms, children share one, then adults; a bedroom
/// nobody sleeps in is a guest room or a room of another kind, as is a playroom in a home without children. An empty
/// house keeps its bedrooms as they are.
pub(super) fn fit_for(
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
pub(super) struct Snapshot {
    objects: Vec<Placed>,
    fronts: Vec<Option<Vec<[f64; 2]>>>,
    lows: Vec<Vec<Tile>>,
    taken: HashSet<Tile>,
    keep: HashSet<Tile>,
    layers: HashSet<(u8, Tile)>,
}

impl Snapshot {
    pub(super) fn of(f: &Floor) -> Snapshot {
        Snapshot {
            objects: f.objects.clone(),
            fronts: f.fronts.clone(),
            lows: f.lows.clone(),
            taken: f.taken.clone(),
            keep: f.keep.clone(),
            layers: f.layers.clone(),
        }
    }
    pub(super) fn back(&self, f: &mut Floor) {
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
pub(super) fn furnish(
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
pub(super) fn furnish_own(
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
pub(super) fn refit(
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
pub(super) fn lights(cfg: &HouseGenConfig, info: Info, f: &mut Floor, r: &Room, lamp_tiles: f64) {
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
pub(super) fn tiles_of(x: f64, z: f64, w: f64, d: f64) -> Vec<Tile> {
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
pub(super) fn undo(f: &mut Floor, n: usize, tiles: &[Tile]) {
    f.truncate(n);
    for t in tiles {
        f.taken.remove(t);
    }
}

pub(super) fn tile_free(f: &Floor, t: [f64; 2]) -> bool {
    !f.taken.contains(&key(t[0], t[1]))
}
