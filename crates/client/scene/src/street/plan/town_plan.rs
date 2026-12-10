//! The town planned as a whole: its streets, plots' layout and garages.

use super::*;

/// Lays the whole street out and writes it as one plan, with the viewed lot (`view`: x, z, w, d; the menus' town: None,
/// its player's lot `WorldMeta.home`) as the focus.
pub fn plan_street(
    planner: &HousePlanner,
    world: &WorldStructure,
    view: Option<[f64; 4]>,
    options: &StreetSource,
) -> StreetPlan {
    let base = StreetBase::new(world);
    let mode = if view.is_some() {
        Mode::Game
    } else {
        Mode::Town
    };
    let mut street = TownStreet::new(planner, world, &base, options, mode, None);
    let focus = match view {
        Some([x, z, w, d]) => {
            let v = Rect { x, z, w, d };
            world
                .plots
                .iter()
                .find(|p| overlaps(&rect_of(p), &v, -0.01))
                .map_or(NO_FOCUS, |p| p.id)
        }
        None => world
            .meta
            .as_ref()
            .and_then(|m| m.home)
            .flatten()
            .unwrap_or(NO_FOCUS),
    };
    let all: Vec<ChunkPlan> = street
        .chunk_ids()
        .into_iter()
        .map(|id| street.chunk(id, focus))
        .collect();
    merge_plans(all, &street)
}

/// Chunk plans as one street plan (the batches' order: the foliage first, then the rest as they come).
pub fn merge_plans(chunks: Vec<ChunkPlan>, street: &TownStreet) -> StreetPlan {
    let mut silhouettes = SilhouettePlan {
        parts: Vec::new(),
        homes: Vec::new(),
        lamps: Vec::new(),
    };
    let (mut walk, mut props, mut glow, mut pools, mut shadows) =
        (Geo::new(), Geo::new(), Geo::new(), Geo::new(), Geo::new());
    let mut batches: Batches = FOLIAGE
        .iter()
        .map(|k| (k.to_string(), Vec::new()))
        .collect();
    let mut lot = None;
    let mut specs = Vec::new();
    for c in chunks {
        merge_silhouettes(&mut silhouettes, &c.silhouettes, 0.0);
        specs.extend(c.specs);
        walk.merge(&c.walk, 0.0);
        props.merge(&c.props, 0.0);
        glow.merge(&c.glow, 0.0);
        pools.merge(&c.pools, 0.0);
        shadows.merge(&c.shadows, 0.0);
        if lot.is_none() {
            lot = c.lot;
        }
        for (k, items) in c.batches {
            batch(&mut batches, &k).extend(items);
        }
    }
    StreetPlan {
        silhouettes,
        specs,
        walk,
        props,
        glow,
        pools,
        shadows,
        lot,
        batches: batches
            .into_iter()
            .map(|(k, l)| {
                let c = casts_shadow(&k);
                (k, l, c)
            })
            .collect(),
        footprints: street.footprints.clone(),
        stand_ins: street.stand_ins.clone(),
    }
}

/// The town's streets running along x, as rects.
pub(super) fn streets_of(world: &WorldStructure) -> Vec<Rect> {
    let meta = world.meta.as_ref();
    meta.and_then(|m| m.streets.as_ref())
        .into_iter()
        .flatten()
        .filter(|s| s.w >= s.d)
        .map(|s| Rect {
            x: s.x,
            z: s.z,
            w: s.w,
            d: s.d,
        })
        .collect()
}

/// Each plot's neighbours left and right along its street edge, where they touch.
pub(super) fn plot_sides(plots: &[PlotLayout]) -> Vec<(Option<usize>, Option<usize>)> {
    // Rows of plots along one street edge: who is left and right of whom.
    let mut rows_of: Vec<((bool, i64), Vec<usize>)> = Vec::new();
    for (i, l) in plots.iter().enumerate() {
        let k = (l.turned, (l.edge * 1e6).round() as i64);
        match rows_of.iter_mut().find(|(rk, _)| *rk == k) {
            Some((_, row)) => row.push(i),
            None => rows_of.push((k, vec![i])),
        }
    }
    let mut sides = vec![(None, None); plots.len()];
    for (_, row) in &mut rows_of {
        row.sort_by(|a, b| {
            plots[*a]
                .plot
                .x
                .partial_cmp(&plots[*b].plot.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (k, &i) in row.iter().enumerate() {
            let p = &plots[i].plot;
            let left = (k > 0
                && (plots[row[k - 1]].plot.x + plots[row[k - 1]].plot.w - p.x).abs() < 0.01)
                .then(|| row[k - 1]);
            let right = (k + 1 < row.len() && (p.x + p.w - plots[row[k + 1]].plot.x).abs() < 0.01)
                .then(|| row[k + 1]);
            sides[i] = (left, right);
        }
    }
    sides
}

/// Every plot laid out (`PlotLayout`; a plot the town gives no street side is left out). `facing_of`: one plot's, given.
pub(super) fn layout(
    world: &WorldStructure,
    streets: &[Rect],
    paths: &[PathRect],
    facing_of: Option<f64>,
) -> Vec<PlotLayout> {
    let mut out = Vec::new();
    for (i, info) in world.plots.iter().enumerate() {
        let mut facing = facing_of.or_else(|| {
            world
                .meta
                .as_ref()
                .and_then(|m| m.facing.as_ref())
                .and_then(|f| f.get(i))
                .copied()
        });
        if facing.is_none() {
            for st in streets {
                if info.x + info.w <= st.x || info.x >= st.x + st.w {
                    continue;
                }
                if (info.z + info.d - st.z).abs() < 0.05 {
                    facing = Some(2.0);
                } else if (info.z - (st.z + st.d)).abs() < 0.05 {
                    facing = Some(0.0);
                }
            }
        }
        let facing = match facing {
            Some(f) => f,
            // (A town with no street at all — a lone lot, the bench states' — faces -z: its share, the porch and the
            // dressing of the lot in view, is drawn for it as for any other. A town with streets leaves a plot none
            // of them gives a side to out, as before.)
            None if streets.is_empty() => 0.0,
            None => continue,
        };
        let turned = facing % 2.0 == 1.0;
        let lr = local_rect(turned, rect_of(info));
        let plot = PlotInfo {
            x: lr.x,
            z: lr.z,
            w: lr.w,
            d: lr.d,
            ..info.clone()
        };
        let front = if facing == 2.0 || facing == 1.0 {
            1.0
        } else {
            -1.0
        };
        let inside = |r: &PathRect| {
            r.x >= info.x - 0.01
                && r.x + r.w <= info.x + info.w + 0.01
                && r.z >= info.z - 0.01
                && r.z + r.d <= info.z + info.d + 0.01
        };
        let own: Vec<Rect> = paths
            .iter()
            .filter(|r| inside(r))
            .map(|r| {
                local_rect(
                    turned,
                    Rect {
                        x: r.x,
                        z: r.z,
                        w: r.w,
                        d: r.d,
                    },
                )
            })
            .collect();
        let path = own.iter().find(|r| r.w < DRIVEWAY_MIN_WIDTH).copied();
        let drive = own.iter().find(|r| r.w >= DRIVEWAY_MIN_WIDTH).copied();
        let house = info.house.map(|h| {
            local_rect(
                turned,
                Rect {
                    x: h[0],
                    z: h[1],
                    w: h[2] - h[0],
                    d: h[3] - h[1],
                },
            )
        });
        let base = if info.public {
            if info.house.is_some() {
                Kind::Shop
            } else {
                Kind::Park
            }
        } else if info.house.is_some() {
            Kind::House
        } else {
            Kind::Empty
        };
        out.push(PlotLayout {
            edge: if front > 0.0 { plot.z + plot.d } else { plot.z },
            plot,
            info: info.clone(),
            turned,
            kind: base,
            base,
            front,
            house: house.map(|h| [h.x, h.z, h.x + h.w, h.z + h.d]),
            door: path.map(|p| p.x + p.w / 2.0),
            path,
            drive,
        });
    }
    out
}

/// A garage at the inner end of the driveway, beside the house, when it fits clear of `blocked` (as laid out).
pub(super) fn garage(l: &PlotLayout, blocked: &[Rect]) -> Option<crate::cars::Garage> {
    let (drive, house) = (l.drive?, l.house?);
    let b: Vec<Rect> = blocked.iter().map(|b| local_rect(l.turned, *b)).collect();
    garage_for(
        &rect_of(&l.plot),
        &crate::cars::Garage {
            x0: house[0],
            z0: house[1],
            x1: house[2],
            z1: house[3],
        },
        &drive,
        l.front,
        &b,
    )
}

/// The outward normal (x, z) of a garage's door facing `rot`.
pub fn garage_door(rot: f64) -> [f64; 2] {
    [[0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]][(((rot % 4.0) + 4.0) % 4.0) as usize]
}

fn door_rot([x, z]: [f64; 2]) -> f64 {
    if z > 0.0 {
        0.0
    } else if x > 0.0 {
        1.0
    } else if z < 0.0 {
        2.0
    } else {
        3.0
    }
}

/// The garage plot `plot_id` could have at the inner end of its driveway.
pub fn driveway_garage(
    world: &WorldStructure,
    plot_id: f64,
    blocked: &[Rect],
) -> Option<([f64; 4], f64, Rect)> {
    let i = world.plots.iter().position(|p| p.id == plot_id)?;
    let streets: Vec<Rect> = world
        .meta
        .as_ref()
        .and_then(|m| m.streets.as_ref())
        .into_iter()
        .flatten()
        .filter(|s| s.w >= s.d)
        .map(|s| Rect {
            x: s.x,
            z: s.z,
            w: s.w,
            d: s.d,
        })
        .collect();
    let one = WorldStructure {
        plots: vec![world.plots[i].clone()],
        ..world.clone()
    };
    let paths = world
        .meta
        .as_ref()
        .and_then(|m| m.paths.clone())
        .unwrap_or_default();
    let l = layout(
        &one,
        &streets,
        &paths,
        world
            .meta
            .as_ref()
            .and_then(|m| m.facing.as_ref())
            .and_then(|f| f.get(i))
            .copied(),
    )
    .into_iter()
    .next()?;
    let (drive, house) = (l.drive?, l.house?);
    let b: Vec<Rect> = blocked.iter().map(|b| local_rect(l.turned, *b)).collect();
    let g = garage_at(
        &rect_of(&l.plot),
        &crate::cars::Garage {
            x0: house[0],
            z0: house[1],
            x1: house[2],
            z1: house[3],
        },
        &drive,
        l.front,
        &b,
    )?;
    Some((
        town_box(l.turned, [g.x0, g.z0, g.x1, g.z1]),
        door_rot(if l.turned {
            [-l.front, 0.0]
        } else {
            [0.0, l.front]
        }),
        town_rect(l.turned, drive),
    ))
}
