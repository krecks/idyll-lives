//! The 3D preview of a neighbourhood draft for the menus: a port of web/src/game/townPreview.ts. The same layout
//! `assemble_town` hands the simulation, turned into the structure the renderer draws (wall edges, openings, rooms,
//! plots with their house outlines, objects), as sim-core reports a loaded town.

use std::collections::BTreeMap;

use client_base::content_index::Content;
use client_base::protocol_build::{
    Axis as EdgeAxis, DoorOrWindow, FenceEdge, FenceKind, MeshArrays, ObjectPlacement, Opening,
    WallEdge,
};
use client_base::protocol_town::{
    CentreInfo, FlatInfo, HouseholdInfo, PathRect, PlotInfo, WorldMeta,
};
use client_base::protocol_world::{CarInfo, GameKind, GarageInfo, WorldMeshes, WorldStructure};
use serde_json::json;

use crate::land::encode_land;
use crate::land_follow::FollowParts;
use crate::town::{layout_town, lot_paving, plot_kind_of, world_look};
use crate::town_types::{Axis, NeighbourhoodDraft, Templates};

/// A menu preview's walls and floors: none.
fn empty_mesh() -> MeshArrays {
    MeshArrays {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    }
}

/// World structure of a draft (`player_slot` is drawn as the player's house, as in the game).
pub fn preview_world(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player_slot: Option<usize>,
) -> WorldStructure {
    let layout = layout_town(content, t, town, player_slot, None, None);
    let (w, d) = (town.width as usize, town.depth as usize);
    // Wall edges, as sim-core stores them: `h` (x, z) runs to (x + 1, z), `v` (x, z) to (x, z + 1); 0 open, 1 wall,
    // 2 door, 3 window. The town from the street: ground storeys only.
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
    let mut walls: Vec<WallEdge> = Vec::new();
    let mut openings: Vec<Opening> = Vec::new();
    let mut add = |axis: EdgeAxis, x: usize, z: usize, e: u8| {
        if e == 0 {
            return;
        }
        let edge = WallEdge {
            axis,
            x: x as f64,
            z: z as f64,
            faces: None,
            form: None,
        };
        if e > 1 {
            let kind = if e == 2 {
                DoorOrWindow::Door
            } else {
                DoorOrWindow::Window
            };
            openings.push(Opening {
                edge: edge.clone(),
                kind,
                style: None,
                sill: None,
                head: None,
            });
        }
        walls.push(edge);
    };
    for z in 0..=d {
        for x in 0..w {
            add(EdgeAxis::H, x, z, h[z * w + x]);
        }
    }
    for z in 0..d {
        for x in 0..=w {
            add(EdgeAxis::V, x, z, v[z * (w + 1) + x]);
        }
    }
    // Indoors: tiles not reachable from the town's edge without crossing a wall (doors count as walls).
    let mut outdoor = vec![0u8; w * d];
    let mut stack: Vec<usize> = Vec::new();
    let visit = |outdoor: &mut Vec<u8>, stack: &mut Vec<usize>, x: usize, z: usize| {
        let i = z * w + x;
        if outdoor[i] == 0 {
            outdoor[i] = 1;
            stack.push(i);
        }
    };
    if w > 0 && d > 0 {
        for x in 0..w {
            visit(&mut outdoor, &mut stack, x, 0);
            visit(&mut outdoor, &mut stack, x, d - 1);
        }
        for z in 0..d {
            visit(&mut outdoor, &mut stack, 0, z);
            visit(&mut outdoor, &mut stack, w - 1, z);
        }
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
    let rooms: Vec<u16> = outdoor
        .iter()
        .map(|&o| if o != 0 { 0 } else { 1 })
        .collect();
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
            // Bounding box of the walls on the plot (sim-core `house_bounds`): a wall on the plot's own edge only where
            // the plot's tile beside it is indoors.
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
    let objects: Vec<ObjectPlacement> = layout
        .objects
        .iter()
        .filter(|o| o.z < d as f64)
        .enumerate()
        .map(|(id, o)| {
            let (fw, fd) = content
                .object(&o.def)
                .and_then(|def| def.footprint)
                .unwrap_or((1.0, 1.0));
            let (ow, od) = if o.rot % 2.0 == 0.0 {
                (fw, fd)
            } else {
                (fd, fw)
            };
            ObjectPlacement {
                id: id as f64,
                def: o.def.clone(),
                x: o.x,
                z: o.z,
                rot: o.rot,
                turn: o.turn,
                offset: o.offset,
                size: None,
                tall: None,
                lift: None,
                w: ow,
                d: od,
                quality: 0.0,
                colors: None,
                sell_value: None,
                wear: None,
                open: None,
                growth: None,
                running: None,
                repair_cost: None,
            }
        })
        .collect();
    // The town's garden fences, as the simulation reports them (styles by index).
    let style = |id: &str| {
        content
            .fence_styles
            .iter()
            .position(|f| f.id == id)
            .unwrap_or(0) as f64
    };
    let fences: Vec<FenceEdge> = layout
        .fences
        .iter()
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
        .collect();
    let meta = preview_meta(t, town, &layout, player_slot);
    // Each flat a plot of its own after the lots on the ground, and the households in them.
    let flats: Vec<FlatInfo> = layout
        .flats
        .iter()
        .map(|f| FlatInfo {
            id: f.id as f64,
            of: f.of as f64,
            storey: f.storey,
            x: f.rect.x,
            z: f.rect.z,
            w: f.rect.w,
            d: f.rect.d,
            name: f.name.clone(),
            door: f.door,
        })
        .collect();
    let flat_id = |slot: f64, flat: Option<f64>| match flat {
        None => slot,
        Some(u) => layout
            .flats
            .iter()
            .find(|f| f.of as f64 == slot && f.unit as f64 == u)
            .map_or(slot, |f| f.id as f64),
    };
    let open = town.open.as_ref();
    WorldStructure {
        version: 0.0,
        lot_version: 0.0,
        mode: GameKind::Living,
        width: town.width,
        depth: town.depth,
        storeys: None,
        storey_depth: None,
        basement: None,
        objects,
        sims: Vec::new(),
        former: None,
        households: town
            .households
            .iter()
            .enumerate()
            .map(|(id, x)| HouseholdInfo {
                id: id as f64,
                name: x.household.name.clone(),
                plot: Some(flat_id(x.slot, x.flat)),
                player: false,
            })
            .collect(),
        plots,
        exits: Vec::new(),
        rooms,
        walls,
        openings,
        diagonals: None,
        fences: Some(fences),
        floors: None,
        meta: Some(meta),
        meshes: WorldMeshes {
            walls: empty_mesh(),
            walls_low: empty_mesh(),
            floors: empty_mesh(),
        },
        staff: None,
        staff_sims: None,
        cars: Some(
            layout
                .cars
                .iter()
                .map(|c| CarInfo {
                    plot: c.plot as f64,
                    x: c.car.x,
                    z: c.car.z,
                    yaw: c.car.yaw,
                    body: c.car.body as f64,
                    paint: c.car.paint as f64,
                    age: None,
                })
                .collect(),
        ),
        garages: Some(
            layout
                .garages
                .iter()
                .map(|g| GarageInfo {
                    plot: g.plot as f64,
                    x0: g.x0,
                    z0: g.z0,
                    x1: g.x1,
                    z1: g.z1,
                    rot: None,
                })
                .collect(),
        ),
        porches: Some(layout.porches.clone()),
        porch_pieces: None,
        pull_over_streets: None,
        light_poles: None,
        taxi_bays: None,
        junctions: None,
        parking: open
            .filter(|o| !o.parking.is_empty())
            .map(|o| o.parking.clone()),
        car_parks: open
            .and_then(|o| o.car_parks.clone())
            .filter(|c| !c.is_empty()),
        flats: (!flats.is_empty()).then_some(flats),
    }
}

/// The preview's `meta` (`TownMeta`, and a big world's land and areas as the town file carries them).
fn preview_meta(
    t: &Templates,
    town: &NeighbourhoodDraft,
    layout: &crate::town::TownLayout,
    player_slot: Option<usize>,
) -> WorldMeta {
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
    meta.home = Some(player_slot.map(|s| s as f64));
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
    let looks: BTreeMap<u32, _> = town
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.dress.clone().map(|l| (i as u32, l)))
        .collect();
    if !looks.is_empty() {
        meta.lot_looks = Some(looks);
    }
    meta
}

/// `preview_world`'s parts the land's settle reads (`FollowParts`: its size, plots and meta), for the settles.
pub fn preview_parts(content: &Content, t: &Templates, town: &NeighbourhoodDraft) -> FollowParts {
    let world = preview_world(content, t, town, None);
    FollowParts {
        width: world.width,
        depth: world.depth,
        plots: world.plots,
        meta: world.meta,
        junctions: Vec::new(),
    }
}

/// The main town's centre in `world`: its square once the world has one (`meta.centre`), else the middle of its area,
/// else the world's.
pub fn town_centre(world: &WorldStructure) -> [f64; 3] {
    let meta = world.meta.as_ref();
    let main = meta.and_then(|m| m.areas.as_ref()).and_then(|a| a.first());
    let square = meta
        .and_then(|m| m.centre.as_ref())
        .and_then(|c| c.iter().find(|c| c.area == 0.0).or(c.first()));
    let mid = |pts: &[[f64; 2]]| {
        let n = pts.len() as f64;
        [
            pts.iter().fold(0.0, |a, p| a + p[0]) / n,
            pts.iter().fold(0.0, |a, p| a + p[1]) / n,
        ]
    };
    let [cx, cz] = match (square, main) {
        (Some(s), _) if !s.poly.is_empty() => mid(&s.poly),
        (_, Some(m)) => [m.x + m.w / 2.0, m.z + m.d / 2.0],
        _ => [world.width / 2.0, world.depth / 2.0],
    };
    [cx, 0.0, cz]
}
