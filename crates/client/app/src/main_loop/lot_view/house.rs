//! The viewed lot's house in the lot (S-01): `client_scene::house` builds the ground storey as the TS's
//! `pc/house.ts` does, and its parts become the lot's templates. What follows the cutaway is cut here on the CPU for
//! the camera's wall mode by H-03's shader cut: a part that follows the cutaway is a house mesh with its cut stream.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::content_types_b::WindowStyleDef;
use client_base::protocol_build::{Axis, MeshArrays, WallEdge};
use client_base::protocol_world::{GameKind, WorldMeshes, WorldStructure};
use client_base::render_types::ViewRect;
use client_base::storeys::{StoreyLayout, storey_row};
use client_game::bridge::World;
use client_render::gpu::instances::flags;
use client_render::gpu::meshes::Vertex;
use client_render::lot::{Kind, Scene, Surface};
use client_scene::geometry::Geo;
use client_scene::house::{
    HouseLooks, HousePart, HousePlanner, HouseSurface, SilhouetteSpec, StoreyBuild, materials,
};

const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// The world as the house reads it. shortcut: a copy of its walls, rooms and lists (the planner takes a
/// `WorldStructure`); the session (G-10) should hand it a borrowed view instead.
pub(super) fn structure(world: &World) -> WorldStructure {
    let empty = || MeshArrays {
        positions: vec![],
        normals: vec![],
        uvs: vec![],
        indices: vec![],
    };
    WorldStructure {
        version: world.version,
        lot_version: world.lot_version,
        mode: world.mode.unwrap_or(GameKind::Living),
        width: world.width,
        depth: world.depth,
        storeys: world.storeys,
        storey_depth: world.storey_depth,
        basement: world.basement,
        objects: world.objects.iter().map(|o| (**o).clone()).collect(),
        sims: Vec::new(),
        former: None,
        households: (*world.households).clone(),
        plots: (*world.plots).clone(),
        exits: Vec::new(),
        rooms: (*world.rooms).clone(),
        walls: (*world.walls).clone(),
        openings: (*world.openings).clone(),
        diagonals: world.diagonals.as_deref().cloned(),
        fences: None,
        floors: world.floors.as_deref().cloned(),
        meta: world.meta.as_deref().cloned(),
        meshes: WorldMeshes {
            walls: empty(),
            walls_low: empty(),
            floors: empty(),
        },
        staff: None,
        staff_sims: None,
        cars: None,
        garages: world.garages.as_deref().cloned(),
        porches: world.porches.as_deref().cloned(),
        porch_pieces: world.porch_pieces.as_deref().cloned(),
        pull_over_streets: None,
        light_poles: None,
        taxi_bays: None,
        junctions: None,
        parking: None,
        car_parks: None,
        flats: None,
    }
}

/// The content's build looks (`setLooks`); the window styles from the content's text (the index has none).
pub fn looks(content: &Content, windows: Vec<WindowStyleDef>) -> HouseLooks {
    HouseLooks {
        coverings: content.wall_coverings.clone(),
        floors: content.floor_coverings.clone(),
        doors: content.door_styles.clone(),
        windows,
        roofs: Some(content.roof_styles.clone()),
        roof_colors: Some(content.roof_colors.clone()),
    }
}

fn snorm(v: f64) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// A part's vertices in slot `slot`, its colours times the material's (sRGB, and its alpha), turned `turn` radians
/// about y round `pivot` (a door leaf shut).
pub(super) fn vertices(
    geo: &Geo,
    slot: u16,
    tint: [f64; 4],
    turn: Option<([f64; 2], f64)>,
) -> Vec<Vertex> {
    let (p, n, t, c) = (geo.pos(), geo.nor(), geo.uv(), geo.col());
    let (cs, sn) = turn.map_or((1.0, 0.0), |(_, a)| (a.cos(), a.sin()));
    let [px, pz] = turn.map_or([0.0, 0.0], |(p, _)| p);
    (0..geo.vertex_count())
        .map(|i| {
            let (dx, dz) = (p[i * 3] - px, p[i * 3 + 2] - pz);
            let (nx, nz) = (n[i * 3], n[i * 3 + 2]);
            Vertex {
                position: [
                    (px + dx * cs + dz * sn) as f32,
                    p[i * 3 + 1] as f32,
                    (pz + dz * cs - dx * sn) as f32,
                ],
                normal: [
                    snorm(nx * cs + nz * sn),
                    snorm(n[i * 3 + 1]),
                    snorm(nz * cs - nx * sn),
                ],
                slot,
                colour: std::array::from_fn(|k| {
                    (c[i * 4 + k] as f64 * tint[k]).round().clamp(0.0, 255.0) as u8
                }),
                uv: [t[i * 2] as f32, t[i * 2 + 1] as f32],
            }
        })
        .collect()
}

/// Adds the ground storey's house of the plot `[x, z, w, d]` to `scene`: what does not follow the cutaway, and the full
/// walls for the sun's map, placed; what does, returned to be cut for each look (`cut_scene`).
pub fn add(
    scene: &mut Scene,
    world: &World,
    plot: [f64; 4],
    looks: HouseLooks,
    material: &dyn Fn(&str) -> Option<MaterialEntry>,
    layers: bool,
) {
    let mut structure = structure(world);
    let [x, z, w, d] = plot;
    // The neighbour's walls standing on the plot's edge are its house's, not this one's: an edge on the plot's
    // outline with a room only on its outer side is left out (the TS draws it too, hidden in the neighbour's house).
    let room = |tx: f64, tz: f64| {
        tx >= 0.0
            && tz >= 0.0
            && tx < world.width
            && world
                .rooms
                .get((tz * world.width + tx) as usize)
                .is_some_and(|r| *r != 0)
    };
    let neighbours = |e: &WallEdge| {
        let (inner, outer) = match e.axis {
            Axis::V if e.x == x => ((e.x, e.z), (e.x - 1.0, e.z)),
            Axis::V if e.x == x + w => ((e.x - 1.0, e.z), (e.x, e.z)),
            Axis::H if e.z == z => ((e.x, e.z), (e.x, e.z - 1.0)),
            Axis::H if e.z == z + d => ((e.x, e.z - 1.0), (e.x, e.z)),
            _ => return false,
        };
        !room(inner.0, inner.1) && room(outer.0, outer.1)
    };
    structure.walls.retain(|e| !neighbours(e));
    structure.openings.retain(|o| !neighbours(&o.edge));
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    // (Tiles with a room upstairs: no roof over them here; the roofs are drawn only with walls up anyway.)
    let up = storey_row(&layout, 1.0);
    let covered = |cx: f64, cz: f64| {
        world.storeys.unwrap_or(1.0) > 1.0
            && world
                .rooms
                .get(((cz + up) * world.width + cx) as usize)
                .is_some_and(|r| *r != 0)
    };
    let mut planner = HousePlanner::new();
    planner.set_looks(looks);
    let Some(plan) = planner.build(
        &structure,
        Some(&ViewRect { x, z, w, d }),
        &StoreyBuild {
            covered: Some(&covered),
            ..Default::default()
        },
    ) else {
        return;
    };
    let put = |scene: &mut Scene, part: &HousePart, turn: Option<([f64; 2], f64)>| {
        if part.geo.empty() || part.roof {
            return;
        }
        let (key, kind) = match &part.surface {
            HouseSurface::Surface { key, .. } => (Some(key.as_str()), Kind::Opaque),
            HouseSurface::Glass { .. } | HouseSurface::NeighbourGlass { .. } => {
                (Some(materials::CLEAR_GLASS), Kind::Glass)
            }
            // (Black by its vertices' alpha: `overlay.wgsl`.)
            HouseSurface::ContactShadow => (None, Kind::Contact),
        };
        let entry = key.and_then(material);
        let surface = entry
            .as_ref()
            .map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, layers));
        // (The entry's colour is the slot's; the vertices carry its alpha.)
        let tint = [
            1.0,
            1.0,
            1.0,
            entry.as_ref().map_or(1.0, |e| e.alpha.unwrap_or(1.0)),
        ];
        let slot = scene.surface(surface);
        let vs = vertices(&part.geo, slot, tint, turn);
        let indices = part.geo.idx().to_vec();
        let casts = if part.cast { flags::CASTS_SUN } else { 0 };
        if part.shadow_only {
            if let Some(t) = scene.mesh(kind, vs, indices) {
                scene.place(t, &IDENTITY, casts);
            }
            return;
        }
        if !part.cut {
            if let Some(t) = scene.mesh(kind, vs, indices) {
                scene.place(t, &IDENTITY, flags::SHOWN | casts);
            }
            return;
        }
        // The walls cast whole and are cut in the shader by the wall mode in view.
        let cuts = part
            .geo
            .cut()
            .chunks(4)
            .map(|k| [k[0], k[1], k[2], k[3]])
            .collect();
        let cut = match kind {
            Kind::Glass => Kind::HouseGlass,
            Kind::Contact => Kind::HouseContact,
            _ => Kind::House,
        };
        let t = scene.house_part(cut, vs, indices, cuts);
        if let Some(t) = t {
            scene.place(t, &IDENTITY, flags::SHOWN | casts);
        }
    };
    for part in &plan.parts {
        put(scene, part, None);
    }
    for door in &plan.doors {
        for part in &door.parts {
            put(scene, part, Some((door.pivot, door.close)));
        }
    }
    // Its porches and porch pieces (`street.ts`'s viewed lot's share, `dressingOnly`); they go with their wall.
    // shortcut: no garage (its door's side needs the street's plot layout) and no porch lamps; P2's street brings both.
    let Some(info) = world.plots.iter().find(|p| p.x == x && p.z == z) else {
        return;
    };
    let porches: Vec<_> = (world.porches.as_deref())
        .into_iter()
        .flatten()
        .filter(|p| p.plot == info.id)
        .cloned()
        .collect();
    let pieces: Vec<_> = (world.porch_pieces.as_deref())
        .into_iter()
        .flatten()
        .filter(|p| p.plot == info.id)
        .cloned()
        .collect();
    let (Some([x0, z0, x1, z1]), false) = (info.house, porches.is_empty() && pieces.is_empty())
    else {
        return;
    };
    let walled = |axis: Axis, ex: f64, ez: f64| {
        let on = |e: &WallEdge| e.axis == axis && e.x == ex && e.z == ez;
        world.walls.iter().any(on) || world.openings.iter().any(|o| on(&o.edge))
    };
    let spec = SilhouetteSpec {
        x0,
        z0,
        x1,
        z1,
        lot: [info.x, info.z],
        home: true,
        dressing_only: true,
        porches: Some(porches),
        pieces: Some(pieces),
        walled: Some(&walled),
        roof: info.roof,
        storeys: info.storeys,
        ..Default::default()
    };
    for part in &planner.silhouettes(&[spec], &[], Some(&layout)).parts {
        put(scene, part, None);
    }
}
