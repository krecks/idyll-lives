//! Flats over a place: a public place's walls cut out and its roof carried up over the flats.

use super::*;

fn in_rect(r: &Rect, x: f64, z: f64) -> bool {
    x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d
}

/// The box a layout's walls enclose.
fn box_of(walls: &[Wall]) -> Option<Rect> {
    if walls.is_empty() {
        return None;
    }
    let xs = walls.iter().flat_map(|w| [w[0], w[2]]);
    let zs = walls.iter().flat_map(|w| [w[1], w[3]]);
    let (x, z) = (
        xs.clone().fold(f64::INFINITY, f64::min),
        zs.clone().fold(f64::INFINITY, f64::min),
    );
    Some(rect(
        x,
        z,
        xs.fold(f64::NEG_INFINITY, f64::max) - x,
        zs.fold(f64::NEG_INFINITY, f64::max) - z,
    ))
}

/// Place layout `p` (its walls' box `bx`) with `cut` taken out of its ground floor for a stair hall (`cut` against
/// one side wall, the whole depth): what stood there gone, every wall inside it gone, a wall along its inner side, no
/// door or window on its own walls; `add` (stairs) put in, what stood where they go taken away; and what could be used
/// from the place's floor before and no longer can taken away too (with what stood on it). With the price of what the
/// place lost, or None if its front door is in the cut or floor that was reached from it no longer is.
pub(super) fn cut_out(
    p: &PublicTemplate,
    bx: &Rect,
    cut: Option<&Rect>,
    add: &[Placement],
    info: &ObjectInfoMap,
    clear: &[[f64; 2]],
) -> Option<(PublicTemplate, f64)> {
    let mut walls = unit_edges(p.walls.iter().flatten());
    let mut doors: HashSet<Edge> = p.doors.iter().flatten().map(Edge::of).collect();
    let mut windows: HashSet<Edge> = p.windows.iter().flatten().map(Edge::of).collect();
    let front = p.doors.as_ref()?.first()?;
    let starts: [[f64; 2]; 2] = if front.axis == Axis::X {
        [[front.x, front.z], [front.x, front.z - 1.0]]
    } else {
        [[front.x, front.z], [front.x - 1.0, front.z]]
    };
    let layer = |o: &Placement| info.get(&o.def).and_then(|i| i.shape.layer);
    let blocks = |o: &Placement| {
        !matches!(
            layer(o),
            Some(Layer::Wall | Layer::Ceiling | Layer::Rug | Layer::Surface)
        )
    };
    let indoors = |o: &Placement| {
        thing_tiles(o, info)
            .iter()
            .all(|&(x, z)| in_rect(bx, x as f64, z as f64))
    };
    let blocked_by = |objects: &mut dyn Iterator<Item = &Placement>| -> HashSet<Tile> {
        objects
            .filter(|o| blocks(o) && indoors(o))
            .flat_map(|o| thing_tiles(o, info))
            .collect()
    };
    // What could be used from the floor before: from a tile beside it, walked to from the front door.
    let usable = |o: &Placement, seen: &HashSet<Tile>, open: &dyn Fn(Edge) -> bool| {
        let tiles = thing_tiles(o, info);
        let mine: HashSet<Tile> = tiles.iter().copied().collect();
        tiles.iter().any(|&(x, z)| {
            beside_tiles(x as f64, z as f64).iter().any(|&(nx, nz, e)| {
                let k = (nx as i32, nz as i32);
                !mine.contains(&k) && seen.contains(&k) && open(e)
            })
        })
    };
    let was = blocked_by(&mut p.objects.iter());
    let (before, used_before) = {
        let open_before = |e: Edge| !walls.contains(&e) || doors.contains(&e);
        let floor = |x: f64, z: f64| in_rect(bx, x, z) && !was.contains(&(x as i32, z as i32));
        let before = walked(&starts, &floor, &open_before);
        let used: Vec<usize> = (0..p.objects.len())
            .filter(|&i| {
                let o = &p.objects[i];
                info.get(&o.def).is_some_and(|i| i.used)
                    && blocks(o)
                    && indoors(o)
                    && usable(o, &before, &open_before)
            })
            .collect();
        (before, used)
    };
    if let Some(cut) = cut {
        let within = |e: Edge| {
            let (x, z) = (e.xf(), e.zf());
            if e.h {
                x >= cut.x && x < cut.x + cut.w && z > cut.z && z < cut.z + cut.d
            } else {
                z >= cut.z && z < cut.z + cut.d && x > cut.x && x < cut.x + cut.w
            }
        };
        let rim = |e: Edge| {
            let (x, z) = (e.xf(), e.zf());
            if e.h {
                x >= cut.x && x < cut.x + cut.w && (z == cut.z || z == cut.z + cut.d)
            } else {
                z >= cut.z && z < cut.z + cut.d && (x == cut.x || x == cut.x + cut.w)
            }
        };
        let fe = Edge::of(front);
        if within(fe) || rim(fe) {
            return None;
        }
        walls.retain(|&e| !within(e));
        doors.retain(|&e| !(within(e) || rim(e)));
        windows.retain(|&e| !(within(e) || rim(e)));
        let side = if cut.x == bx.x { cut.x + cut.w } else { cut.x };
        let mut z = cut.z;
        while z < cut.z + cut.d {
            walls.insert(Edge::v(side, z));
            z += 1.0;
        }
    }
    // What stood in the cut, where the stairs go or on `clear` goes, and what was used from there.
    let added: HashSet<Tile> = add
        .iter()
        .flat_map(|o| thing_tiles(o, info))
        .chain(clear.iter().map(|&[x, z]| (x as i32, z as i32)))
        .collect();
    let mut gone: Vec<bool> = vec![false; p.objects.len()];
    let lost_tile = |x: f64, z: f64| {
        cut.is_some_and(|c| in_rect(c, x, z)) || added.contains(&(x as i32, z as i32))
    };
    for (i, o) in p.objects.iter().enumerate() {
        let [w, d] = thing_size(&o.def, o.rot, info);
        let [fx, fz] = front_tile(o.x, o.z, w, d, o.rot);
        if thing_tiles(o, info)
            .iter()
            .any(|&(x, z)| lost_tile(x as f64, z as f64))
            || (blocks(o) && lost_tile(fx, fz))
        {
            gone[i] = true;
        }
    }
    let floor_of = |x: f64, z: f64| in_rect(bx, x, z) && !cut.is_some_and(|c| in_rect(c, x, z));
    let blocked: HashSet<Tile> = added
        .iter()
        .copied()
        .chain(blocked_by(
            &mut p
                .objects
                .iter()
                .enumerate()
                .filter(|(i, _)| !gone[*i])
                .map(|(_, o)| o),
        ))
        .collect();
    let open = |e: Edge| !walls.contains(&e) || doors.contains(&e);
    let after = walked(
        &starts,
        &|x, z| floor_of(x, z) && !blocked.contains(&(x as i32, z as i32)),
        &open,
    );
    // The floor reached before still is (but what the cut and the stairs took).
    for &k in &before {
        if !after.contains(&k) && floor_of(k.0 as f64, k.1 as f64) && !blocked.contains(&k) {
            return None;
        }
    }
    for i in used_before {
        if !gone[i] && !usable(&p.objects[i], &after, &open) {
            gone[i] = true;
        }
    }
    // And the small things that stood on what went.
    let under: HashSet<Tile> = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, o)| gone[i] && blocks(o))
        .flat_map(|(_, o)| thing_tiles(o, info))
        .collect();
    for (i, o) in p.objects.iter().enumerate() {
        if !gone[i] && layer(o) == Some(Layer::Surface) && under.contains(&(o.x as i32, o.z as i32))
        {
            gone[i] = true;
        }
    }
    let lost = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, _)| gone[i])
        .fold(0.0, |n, (_, o)| {
            n + price_in(info, &o.def)
                + if info.get(&o.def).is_some_and(|i| i.used) {
                    1000.0
                } else {
                    0.0
                }
        });
    let mut objects: Vec<Placement> = p
        .objects
        .iter()
        .enumerate()
        .filter(|&(i, _)| !gone[i])
        .map(|(_, o)| o.clone())
        .collect();
    objects.extend(add.iter().cloned());
    let ground = PublicTemplate {
        walls: Some(wall_runs(&walls)),
        doors: Some(
            p.doors
                .iter()
                .flatten()
                .filter(|d| doors.contains(&Edge::of(d)))
                .cloned()
                .collect(),
        ),
        windows: Some(
            p.windows
                .iter()
                .flatten()
                .filter(|d| windows.contains(&Edge::of(d)))
                .cloned()
                .collect(),
        ),
        objects,
        ..p.clone()
    };
    Some((ground, lost))
}

/// A named place's layout by id (`houses.json` `parks` of kind `place`) and its walls' box.
pub(super) fn place_layout<'a>(
    t: &'a Templates,
    place: &str,
) -> Option<(&'a PublicTemplate, Rect)> {
    let p = t
        .parks
        .iter()
        .find(|q| q.id == place && q.kind == Some(PublicKind::Place))?;
    let bx = box_of(p.walls.as_deref().unwrap_or(&[]))?;
    if p.upper.is_some() {
        None
    } else {
        Some((p, bx))
    }
}

/// The flats over place `place` (see the module's note): a stair hall `narrowHall` wide cut from the side of its
/// ground floor that costs it least, with a street door and a back door of its own, and a flat beside the hall on
/// every storey above, each with its letterbox in the front strip.
pub(super) fn flats_over(
    t: &Templates,
    mut made: Made,
    place: &str,
    seed: f64,
    storeys: f64,
    residents: &[Option<Furnishing>],
) -> Option<FlatsTemplate> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let spec = cfg.flats.as_ref()?;
    let (p, bx) = place_layout(t, place)?;
    if !(2.0..=3.0).contains(&storeys) {
        return None;
    }
    let hw = spec.narrow_hall;
    let len = stair_len(cfg, info);
    // Too narrow for a flat and a shop, or too shallow for the stairs and a door past them.
    if bx.w - hw < 6.0 || bx.d < len + 3.0 {
        return None;
    }
    // A flat no wider than the class has them (narrower beside a deep hall): over a wide place, roof beside it.
    let across = (bx.w - hw).min(if bx.d >= 12.0 { 8.0 } else { 9.0 });
    let cuts: Vec<(bool, Rect, PublicTemplate, f64)> = [true, false]
        .into_iter()
        .filter_map(|left| {
            let hall = rect(if left { bx.x } else { bx.x + bx.w - hw }, bx.z, hw, bx.d);
            // (Nothing before its doors, nor on the path from its street door.)
            let door = if left { hall.x + hw - 1.0 } else { hall.x };
            let mut clear: Vec<[f64; 2]> = (0..bx.z as i64).map(|z| [door, z as f64]).collect();
            clear.push([door, bx.z + bx.d]);
            let (ground, lost) = cut_out(p, &bx, Some(&hall), &[], info, &clear)?;
            Some((left, hall, ground, lost))
        })
        .collect();
    if cuts.is_empty() {
        return None;
    }
    let mut m = mulberry32((js::to_int32(seed) ^ 0x5be0cd19) as f64);
    let rng: &mut Rng = &mut || m.next();
    // The cheapest; a tie by a draw (JavaScriptCore's sort asks the comparator `(right, left)` of two).
    let best = if cuts.len() == 2 {
        let d = cuts[1].3 - cuts[0].3;
        let c = if d != 0.0 {
            d
        } else if rng() < 0.5 {
            0.5
        } else {
            -0.5
        };
        if c > 0.0 { &cuts[0] } else { &cuts[1] }
    } else {
        &cuts[0]
    };
    let (left, hall, ground) = (best.0, best.1.clone(), best.2.clone());
    let outer = if left { hall.x } else { hall.x + hw - 1.0 };
    let inner = if left { hall.x + hw - 1.0 } else { hall.x };
    // The flat beside the hall (the hall on its left: it is right of it, `left` false).
    let side = Side {
        x: if left { hall.x + hw } else { hall.x - across },
        w: across,
        left: !left,
        seed: js::to_uint32(seed * 2.0 + 1.0) as f64,
    };
    let units = flats_beside(t, &mut made, &hall, &[side], storeys, 1.0, residents)?;
    let shell = stair_hall(
        cfg,
        info,
        &StairHallSpec {
            rect: hrect(&hall),
            storeys,
            up: [outer, inner],
            door: inner,
            back: true,
        },
        t.lamp_tiles.unwrap_or(10.0),
    );
    // Letterboxes on the front strip's free tiles (not on the place's things, nor before its door or under its porch).
    let taken: HashSet<Tile> = ground
        .objects
        .iter()
        .flat_map(|o| thing_tiles(o, info))
        .collect();
    let place_door = &p.doors.as_ref()?[0];
    let outside = letterboxes(cfg, units.len(), inner, bx.z, bx.x, bx.x + bx.w, &|x, z| {
        !taken.contains(&(x as i32, z as i32)) && (x - place_door.x).abs() > 1.0
    });
    if outside.len() < units.len() {
        return None;
    }
    let lot = p.lot.unwrap_or(t.plot);
    let n = units.len();
    let description = format!(
        "{} with {} flat{} over it, up a stair hall of their own.",
        p.name,
        word(n, 4),
        if n == 1 { "" } else { "s" }
    );
    let front = shell[0]
        .doors
        .iter()
        .find(|d| d.axis == Axis::X && d.z == bx.z)
        .cloned()
        .expect("a street door");
    let shell: Vec<FloorPlan> = shell
        .into_iter()
        .enumerate()
        .map(|(k, s)| {
            if k == 0 {
                FloorPlan {
                    doors: front_first(&s.doors, bx.z),
                    ..s
                }
            } else {
                s
            }
        })
        .collect();
    Some(FlatsTemplate {
        id: String::new(),
        name: p.name.clone(),
        description,
        lot: Dims {
            width: lot.width,
            depth: lot.depth,
        },
        storeys,
        bx: bx.clone(),
        hall,
        front,
        entry: [inner + 0.5, bx.z - 1.5],
        shell,
        units,
        bays: vec![],
        outside,
        paths: vec![rect(inner, 0.0, 1.0, bx.z)],
        look: LotLook {
            use_: BuildingUse::Flats,
            storeys,
            roof: RoofShape::Flat,
            look: (rng() * 1024.0).floor(),
        },
        place: Some(place.to_string()),
        ground: Some(ground),
    })
}
