//! The fences the renderer draws (`render/shared/shownFences.ts`): the world's own, and in a town from before real garden
//! fences (no `WorldMeta.gardenFences`) the ones its town would have put up (`garden_fences`), drawn only. The TS keeps
//! the answer per world object; here the caller keeps it (`TownStreet` asks again only when what it is made from changed).

use super::garden_fences::{Blocker, FenceInput, FencePlot, edge_key, town_fences};
use client_base::content_types_b::FenceStyleDef;
use client_base::protocol_build::{FenceEdge, FenceKind};
use client_base::protocol_world::WorldStructure;
use client_base::storeys::ground_depth;
use client_worldgen::garage::Rect;
use std::collections::HashSet;

/// Driveways are paths at least this wide (`game/town.ts` `DRIVEWAY_MIN_WIDTH`).
const DRIVEWAY: f64 = 1.8;

/// Whether `world`'s fences are only its own (`shown_fences` plans none).
pub fn own_only(world: &WorldStructure) -> bool {
    world
        .meta
        .as_ref()
        .is_none_or(|m| m.garden_fences.unwrap_or(false) || m.paths.is_none())
}

/// The fences to draw for `world`.
pub fn shown_fences(world: &WorldStructure, styles: &[FenceStyleDef]) -> Vec<FenceEdge> {
    let own = world.fences.clone().unwrap_or_default();
    if own_only(world) {
        return own;
    }
    let player = world
        .households
        .iter()
        .find(|h| h.player)
        .and_then(|h| h.plot);
    let mut out = own;
    out.extend(planned(world, styles, player));
    out
}

fn planned(
    world: &WorldStructure,
    styles: &[FenceStyleDef],
    player: Option<f64>,
) -> Vec<FenceEdge> {
    let m = world.meta.as_ref().expect("a town");
    let d = ground_depth(&super::layout_of(world));
    let paths: Vec<Rect> = m
        .paths
        .iter()
        .flatten()
        .map(|p| Rect {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
        })
        .collect();
    let streets: Vec<_> = m.streets.iter().flatten().filter(|s| s.w >= s.d).collect();
    let inside = |r: &Rect, p: &Rect| {
        r.x >= p.x - 0.01
            && r.x + r.w <= p.x + p.w + 0.01
            && r.z >= p.z - 0.01
            && r.z + r.d <= p.z + p.d + 0.01
    };
    let mut plots = Vec::new();
    for (i, p) in world.plots.iter().enumerate() {
        let mut facing = m.facing.as_ref().and_then(|f| f.get(i)).copied();
        if facing.is_none() {
            for st in &streets {
                if p.x + p.w <= st.x || p.x >= st.x + st.w {
                    continue;
                }
                if (p.z + p.d - st.z).abs() < 0.05 {
                    facing = Some(2.0);
                } else if (p.z - (st.z + st.d)).abs() < 0.05 {
                    facing = Some(0.0);
                }
            }
        }
        let Some(facing) = facing else { continue };
        let rect = Rect {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
        };
        let drive = paths
            .iter()
            .find(|r| inside(r, &rect) && f64::min(r.w, r.d) >= DRIVEWAY)
            .copied();
        let g = world.garages.iter().flatten().find(|g| g.plot == p.id);
        plots.push(FencePlot {
            rect,
            facing,
            house: p.house,
            home: !p.public,
            drive,
            garage: g.map(|g| Rect {
                x: g.x0,
                z: g.z0,
                w: g.x1 - g.x0,
                d: g.z1 - g.z0,
            }),
            fenced: Some(p.id) != player,
        });
    }
    let mut walls = HashSet::new();
    for e in &world.walls {
        if e.z <= d {
            walls.insert(edge_key(e.axis, e.x, e.z));
        }
    }
    for f in world.fences.iter().flatten() {
        walls.insert(edge_key(f.axis, f.x, f.z));
    }
    let blockers = world
        .objects
        .iter()
        .filter(|o| o.z < d)
        .map(|o| Blocker {
            r: Rect {
                x: o.x,
                z: o.z,
                w: o.w,
                d: o.d,
            },
            use_: false,
        })
        .collect();
    let fields = m
        .world
        .as_ref()
        .and_then(|w| w.fields.clone())
        .unwrap_or_default()
        .into_iter()
        .map(|f| Rect {
            x: f.x,
            z: f.z,
            w: f.w,
            d: f.d,
        })
        .collect();
    let style = |id: &str| styles.iter().position(|s| s.id == id).unwrap_or(0) as f64;
    town_fences(&FenceInput {
        plots,
        fields,
        walls,
        blockers,
        paths,
        on_road: None,
    })
    .into_iter()
    .map(|f| FenceEdge {
        axis: f.axis,
        x: f.x,
        z: f.z,
        kind: if f.gate {
            FenceKind::Gate
        } else {
            FenceKind::Fence
        },
        style: Some(style(f.style)),
    })
    .collect()
}
