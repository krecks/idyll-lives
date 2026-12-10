//! A building of flats: its flats beside the stair hall, the letterboxes and the things in its yard.

use super::*;

/// One side of a stair hall with a flat on it (per storey).
pub(super) struct Side {
    pub(super) x: f64,
    pub(super) w: f64,
    pub(super) left: bool,
    pub(super) seed: f64,
}

/// The flats beside `hall` on `storeys` storeys (from `first` up), one each `sides` gives a storey: the same plan on
/// every storey, furnished per flat. None if a side has no plan.
#[allow(clippy::too_many_arguments)]
pub(super) fn flats_beside(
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
pub(super) fn letterboxes(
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
pub(super) fn front_first(doors: &[Door], front: f64) -> Vec<Door> {
    let mut d = doors.to_vec();
    d.sort_by_key(|d| !(d.axis == Axis::X && d.z == front));
    d
}

/// `between` on a `dyn` draw.
pub(super) fn between(rng: &mut Rng, [lo, hi]: [f64; 2]) -> f64 {
    lo + (rng() * (hi - lo + 1.0)).floor()
}

fn pick<'a, T>(rng: &mut Rng, list: &'a [T]) -> &'a T {
    &list[(rng() * list.len() as f64).floor() as usize]
}

const WORDS: [&str; 7] = ["no", "one", "two", "three", "four", "five", "six"];

/// `words[n] ?? n` for the first `most` words.
pub(super) fn word(n: usize, most: usize) -> String {
    if n < most {
        WORDS[n].to_string()
    } else {
        n.to_string()
    }
}

/// A building of flats (see the module's note), furnished per flat for `residents`.
pub(super) fn flats_building(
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
