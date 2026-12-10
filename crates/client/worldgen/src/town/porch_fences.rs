//! The front porch of a house, the trees a lot's paving crowds out, and its garden fences.

use super::*;

/// The porch over a layout's front door (plot coordinates), turned onto the town: where the door stands in the front
/// of the box of its walls (sim-core `porches.rs`). On the door's street side.
pub fn front_porch(walls: &[Wall], front: &Door, turn: &Turner, plot: f64) -> Option<PorchInfo> {
    if !porched_front(walls, front) {
        return None;
    }
    let e = turn.edge(front, 0.0);
    // The way out of the door (towards the street, -z on the plot), turned.
    let [ax, az] = turn.point([front.x + 0.5, front.z]);
    let [bx, bz] = turn.point([front.x + 0.5, front.z - 1.0]);
    let sign = |v: f64| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            v
        }
    };
    Some(if e.axis == Axis::X {
        PorchInfo {
            plot,
            axis: EdgeAxis::H,
            x: e.x,
            z: e.z,
            out: sign(bz - az),
        }
    } else {
        PorchInfo {
            plot,
            axis: EdgeAxis::V,
            x: e.x,
            z: e.z,
            out: sign(bx - ax),
        }
    })
}

/// Whether a layout's front door gets a porch: in a wall along x at the front of the box of its walls.
fn porched_front(walls: &[Wall], front: &Door) -> bool {
    if front.axis != Axis::X || walls.is_empty() {
        return false;
    }
    let (x0, x1) = wall_xs(walls);
    let (z0, _) = wall_zs(walls);
    front.z == z0 && front.x >= x0 && front.x < x1
}

/// The tiles the posts of the porch over a layout's front door stand on (plot coordinates), where it has one.
pub fn front_porch_posts(walls: &[Wall], front: Option<&Door>) -> Vec<[f64; 2]> {
    match front {
        Some(f) if porched_front(walls, f) => vec![[f.x - 1.0, f.z - 2.0], [f.x + 1.0, f.z - 2.0]],
        _ => Vec::new(),
    }
}

/// Takes out the trees whose crowns would grow into a house, their own lot's or a neighbour's (content `crown`,
/// `crown_clear`): the town's ground-storey walls (those below `depth` are upper storeys and the basement).
pub fn drop_crowded_trees(
    content: &Content,
    walls: &[Wall],
    objects: &mut Vec<Placement>,
    depth: f64,
) {
    let crown_of = |def: &str| content.object(def).and_then(|o| o.crown).unwrap_or(0.0);
    if !objects.iter().any(|o| crown_of(&o.def) > 0.0) {
        return;
    }
    let edges = unit_edges(walls.iter().filter(|w| w[1].max(w[3]) <= depth));
    // Only the walls round each tree are looked at.
    let mut near: HashMap<(i64, i64), Vec<Edge>> = HashMap::new();
    for e in edges {
        near.entry(((e.xf() / 8.0).floor() as i64, (e.zf() / 8.0).floor() as i64))
            .or_default()
            .push(e);
    }
    let mut i = objects.len();
    while i > 0 {
        i -= 1;
        let o = &objects[i];
        let def = content.object(&o.def);
        let crown = def.and_then(|d| d.crown).unwrap_or(0.0);
        if crown <= 0.0 || o.z >= depth {
            continue;
        }
        let (fw, fd) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let (w, d) = if o.rot % 2.0 != 0.0 {
            (fd, fw)
        } else {
            (fw, fd)
        };
        let (cx, cz) = (o.x + w / 2.0, o.z + d / 2.0);
        let (kx, kz) = ((cx / 8.0).floor() as i64, (cz / 8.0).floor() as i64);
        let round = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (kx + dx, kz + dz)))
            .flat_map(|k| near.get(&k).into_iter().flatten().copied());
        if !crown_clear(round, cx, cz, crown) {
            objects.remove(i);
        }
    }
}

fn grect(r: &Rect) -> crate::garage::Rect {
    crate::garage::Rect {
        x: r.x,
        z: r.z,
        w: r.w,
        d: r.d,
    }
}

/// The town's garden fences, hedges and field fences, from its layout (the player's lot's too: theirs to change).
pub(super) fn garden_fences_of(
    content: &Content,
    town: &NeighbourhoodDraft,
    layout: &TownLayout,
    drive_of: &HashMap<usize, Rect>,
    room_for: &HashMap<usize, Rect>,
    barns: &[Rect],
) -> Vec<TownFence> {
    let dd = town.depth;
    // Wall edges on the ground storey (and the edges in front of things, below): no fence there.
    let mut walls: HashSet<(u8, i64, i64)> =
        unit_edges(layout.walls.iter().filter(|w| w[1].max(w[3]) <= dd))
            .into_iter()
            .map(|e| edge_key(if e.h { EdgeAxis::H } else { EdgeAxis::V }, e.xf(), e.zf()))
            .collect();
    // What stands on the ground (not a rug, nor what hangs on a wall or stands on a top), and the garages.
    let mut blockers: Vec<Blocker> = layout
        .garages
        .iter()
        .map(|g| rect(g.x0, g.z0, g.x1 - g.x0, g.z1 - g.z0))
        .chain(barns.iter().cloned())
        .map(|r| Blocker {
            r: grect(&r),
            use_: false,
        })
        .collect();
    for o in &layout.objects {
        if o.z >= dd {
            continue;
        }
        let def = content.object(&o.def);
        if def
            .and_then(|d| d.layer)
            .is_some_and(|l| l != client_base::content_types_a::Layer::Floor)
        {
            continue;
        }
        let (fw, fd) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        blockers.push(Blocker {
            r: crate::garage::Rect {
                x: o.x,
                z: o.z,
                w,
                d,
            },
            use_: def.is_some_and(|d| !d.interactions.is_empty()),
        });
        // Nor between a thing and the tiles in front of it, nor round one set off its tile's middle.
        let sides = [
            (true, o.z + d, o.x, w),
            (false, o.x + w, o.z, d),
            (true, o.z, o.x, w),
            (false, o.x, o.z, d),
        ];
        for (k, (h, line, from, n)) in sides.into_iter().enumerate() {
            if k as f64 != o.rot % 4.0 && o.offset.is_none() {
                continue;
            }
            let mut i = 0.0;
            while i < n {
                walls.insert(if h {
                    edge_key(EdgeAxis::H, from + i, line)
                } else {
                    edge_key(EdgeAxis::V, line, from + i)
                });
                i += 1.0;
            }
        }
    }
    let plots = town
        .slots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let p = &layout.plots[i];
            let home = s.kind == SlotKind::House;
            let si = s.index as usize;
            let garage = layout
                .garages
                .iter()
                .find(|g| g.plot == si)
                .map(|g| rect(g.x0, g.z0, g.x1 - g.x0, g.z1 - g.z0))
                .or_else(|| room_for.get(&si).cloned());
            let b = layout.built[i].as_ref();
            FencePlot {
                rect: crate::garage::Rect {
                    x: p.x,
                    z: p.z,
                    w: p.w,
                    d: p.d,
                },
                facing: f64::from(s.facing as u8),
                house: b.filter(|_| home).map(|b| [b.x, b.z, b.x + b.w, b.z + b.d]),
                home,
                drive: drive_of.get(&si).map(grect),
                garage: garage.as_ref().map(grect),
                fenced: true,
            }
        })
        .collect();
    let roads = RoadIndex::new(&town.roads);
    let on_road = |x: f64, z: f64| roads.on_road(x, z, 0.0, None);
    town_fences(&FenceInput {
        plots,
        fields: layout.fields.iter().map(grect).collect(),
        walls,
        blockers,
        paths: layout.paths.iter().map(grect).collect(),
        on_road: Some(&on_road),
    })
}

/// How far (m) a way out of a lot at `x` along its front (plot coordinates; `turn`: the lot's) runs on across the verge
/// till it is on a road (`on_road`): `reach` m at most, over no other lot of `rects` (but lot `own`'s) past 12 m. None:
/// it gets to none.
pub(super) fn verge_reach(
    turn: &Turner,
    x: f64,
    reach: f64,
    rects: &[Rect],
    own: usize,
    on_road: &dyn Fn(f64, f64) -> bool,
) -> Option<f64> {
    let mut k = 1.0;
    while k <= reach {
        let [px, pz] = turn.point([x, -k + 0.5]);
        if k > 12.0
            && rects
                .iter()
                .enumerate()
                .any(|(i, p)| i != own && px > p.x && px < p.x + p.w && pz > p.z && pz < p.z + p.d)
        {
            return None;
        }
        if on_road(px, pz) {
            return Some(k);
        }
        k += 1.0;
    }
    None
}

/// Where the line of a driveway or a bay `r` (plot coordinates, its street end at z = 0; `turn`: its lot's) meets its
/// road (`drive_meets`).
pub fn line_meets(
    roads: &[RoadPlan],
    index: &RoadIndex,
    turn: &Turner,
    r: &Rect,
) -> Option<DriveMeet> {
    let (a, b) = (
        turn.point([r.x + r.w / 2.0, 0.0]),
        turn.point([r.x + r.w / 2.0, -1.0]),
    );
    drive_meets(roads, index, a, [b[0] - a[0], b[1] - a[1]], DRIVE_REACH)
}
