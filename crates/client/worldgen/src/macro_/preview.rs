//! The menus' preview of a town as the land's settle reads it (townPreview.ts `previewWorld`: its plots and its meta;
//! `FollowParts`), for the slow tests that settle a generated world (connectedStreets, landFirst).
//! shortcut: test-only and only the parts `settle_land` reads (no objects, rooms, walls, meshes); G-08 ports the whole
//! of townPreview.ts and these tests should use it then.

use client_base::content_index::Content;
use client_base::protocol_town::{CentreInfo, PathRect, PlotInfo, WorldMeta};
use serde_json::json;

use crate::land::encode_land;
use crate::land_follow::FollowParts;
use crate::town::{layout_town, lot_paving, plot_kind_of, world_look};
use crate::town_types::{Axis, NeighbourhoodDraft, Templates};

/// `previewWorld(content, t, town, null)`'s width, depth, plots and meta.
pub(crate) fn preview_parts(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
) -> FollowParts {
    let layout = layout_town(content, t, town, None, None, None);
    let (w, d) = (town.width as usize, town.depth as usize);
    // Wall edges: `h` (x, z) runs to (x + 1, z), `v` (x, z) to (x, z + 1); 0 open, 1 wall, 2 door, 3 window.
    let mut h = vec![0u8; w * (d + 1)];
    let mut v = vec![0u8; (w + 1) * d];
    for &[x0, z0, x1, z1] in &layout.walls {
        if z0.max(z1) > d as f64 {
            continue;
        }
        if z0 == z1 {
            for x in x0.min(x1) as usize..x0.max(x1) as usize {
                h[z0 as usize * w + x] = 1;
            }
        } else {
            for z in z0.min(z1) as usize..z0.max(z1) as usize {
                v[z * (w + 1) + x0 as usize] = 1;
            }
        }
    }
    for (list, kind) in [(&layout.doors, 2u8), (&layout.windows, 3)] {
        for o in list.iter() {
            if o.z >= d as f64 {
                continue;
            }
            let (x, z) = (o.x as usize, o.z as usize);
            if o.axis == Axis::X && h[z * w + x] != 0 {
                h[z * w + x] = kind;
            }
            if o.axis == Axis::Z && v[z * (w + 1) + x] != 0 {
                v[z * (w + 1) + x] = kind;
            }
        }
    }
    // Indoors: tiles not reachable from the town's edge without crossing a wall.
    let mut outdoor = vec![0u8; w * d];
    let mut stack: Vec<usize> = Vec::new();
    let visit = |outdoor: &mut Vec<u8>, stack: &mut Vec<usize>, x: usize, z: usize| {
        let i = z * w + x;
        if outdoor[i] == 0 {
            outdoor[i] = 1;
            stack.push(i);
        }
    };
    for x in 0..w {
        visit(&mut outdoor, &mut stack, x, 0);
        visit(&mut outdoor, &mut stack, x, d - 1);
    }
    for z in 0..d {
        visit(&mut outdoor, &mut stack, 0, z);
        visit(&mut outdoor, &mut stack, w - 1, z);
    }
    while let Some(i) = stack.pop() {
        let (x, z) = (i % w, i / w);
        if x > 0 && v[z * (w + 1) + x] == 0 {
            visit(&mut outdoor, &mut stack, x - 1, z);
        }
        if x < w - 1 && v[z * (w + 1) + x + 1] == 0 {
            visit(&mut outdoor, &mut stack, x + 1, z);
        }
        if z > 0 && h[z * w + x] == 0 {
            visit(&mut outdoor, &mut stack, x, z - 1);
        }
        if z < d - 1 && h[(z + 1) * w + x] == 0 {
            visit(&mut outdoor, &mut stack, x, z + 1);
        }
    }
    let indoors = |x: i64, z: i64| {
        x >= 0
            && z >= 0
            && (x as usize) < w
            && (z as usize) < d
            && outdoor[z as usize * w + x as usize] == 0
    };
    let plots: Vec<PlotInfo> = layout
        .plots
        .iter()
        .enumerate()
        .map(|(id, p)| {
            let mut bx: Option<[f64; 4]> = None;
            let mut grow = |ax: f64, az: f64, bxx: f64, bz: f64| {
                bx = Some(match bx {
                    Some(b) => [b[0].min(ax), b[1].min(az), b[2].max(bxx), b[3].max(bz)],
                    None => [ax, az, bxx, bz],
                });
            };
            let (px, pz) = (p.x as i64, p.z as i64);
            let (x1, z1) = (px + p.w as i64, pz + p.d as i64);
            for z in pz..=z1.min(d as i64) {
                for x in px..x1.min(w as i64) {
                    if h[z as usize * w + x as usize] != 0
                        && !(z == pz && !indoors(x, z))
                        && !(z == z1 && !indoors(x, z - 1))
                    {
                        grow(x as f64, z as f64, x as f64 + 1.0, z as f64);
                    }
                }
            }
            for z in pz..z1.min(d as i64) {
                for x in px..=x1.min(w as i64) {
                    if v[z as usize * (w + 1) + x as usize] != 0
                        && !(x == px && !indoors(x, z))
                        && !(x == x1 && !indoors(x - 1, z))
                    {
                        grow(x as f64, z as f64, x as f64, z as f64 + 1.0);
                    }
                }
            }
            PlotInfo {
                id: id as f64,
                name: p.name.clone(),
                x: p.x,
                z: p.z,
                w: p.w,
                d: p.d,
                public: p.public,
                entry: Some(p.entry),
                house: bx,
                roof: None,
                storeys: Some(p.storeys),
                hours: None,
                kind: Some(plot_kind_of(&town.slots[id])),
            }
        })
        .collect();
    let mut meta: WorldMeta =
        serde_json::from_value(json!({})).expect("every meta field is optional");
    meta.kind = Some("town".into());
    meta.name = Some(town.name.clone());
    meta.roads = Some(town.roads.clone());
    meta.greens = Some(town.greens.clone());
    meta.paths = Some(
        layout
            .paths
            .iter()
            .map(|r| PathRect {
                x: r.x,
                z: r.z,
                w: r.w,
                d: r.d,
                look: r.look.clone(),
            })
            .collect(),
    );
    meta.facing = Some(layout.facing.iter().map(|&f| f as u8 as f64).collect());
    meta.seed = Some(town.seed.unwrap_or(1.0));
    meta.world = world_look(town, &layout.fields);
    meta.home = Some(None);
    meta.garden_fences = Some(true);
    if let Some(o) = &town.open {
        meta.zones = Some(o.zones.clone());
        meta.pads = Some(o.pads.clone());
        meta.areas = Some(o.areas.clone());
        meta.places = o.places.clone();
        meta.centre = o.centre.as_ref().map(|c| {
            c.iter()
                .map(|c| CentreInfo {
                    area: c.area,
                    poly: c.poly.clone(),
                    square: c.square.clone(),
                })
                .collect()
        });
        let paving = lot_paving(t, town, &layout.built);
        meta.paving = (!paving.is_empty()).then_some(paving);
        meta.relief = o.relief.clone();
        meta.land = o
            .land
            .as_ref()
            .filter(|l| l.edited || l.seeded == "follow")
            .map(|l| encode_land(l, None));
    }
    let looks: std::collections::BTreeMap<u32, _> = town
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.dress.clone().map(|l| (i as u32, l)))
        .collect();
    if !looks.is_empty() {
        meta.lot_looks = Some(looks);
    }
    FollowParts {
        width: town.width,
        depth: town.depth,
        plots,
        meta: Some(meta),
        junctions: Vec::new(),
    }
}
