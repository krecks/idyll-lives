//! The viewed lot's house in the lot (S-01): `client_scene::house` builds the ground storey as the TS's
//! `pc/house.ts` does, and its parts become the lot's templates. What follows the cutaway is cut here on the CPU for
//! the camera's look (`shaders/cutaway.ts`'s rule): shortcut: the vertex format has no cut attribute yet, so the
//! lot is remade when the look changes; H-03's shader cut replaces it.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::content_types_b::WindowStyleDef;
use client_base::protocol_build::MeshArrays;
use client_base::protocol_world::{GameKind, WorldMeshes, WorldStructure};
use client_base::render_types::ViewRect;
use client_base::storeys::{StoreyLayout, storey_row};
use client_game::bridge::World;
use client_render::gpu::instances::flags;
use client_render::gpu::meshes::Vertex;
use client_render::lot::{Camera, Kind, Scene, Surface};
use client_scene::geometry::{Cut, Geo};
use client_scene::house::{
    HouseLooks, HousePart, HousePlanner, HouseSurface, StoreyBuild, WALL_STUB, materials,
};

const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// A part that follows the cutaway, kept uncut with its cut data: made into a template for each look.
pub struct CutMesh {
    kind: Kind,
    vertices: Vec<Vertex>,
    cut: Vec<[u8; 4]>,
    indices: Vec<u32>,
}

/// The world as the house reads it. shortcut: a copy of its walls, rooms and lists (the planner takes a
/// `WorldStructure`); the session (G-10) should hand it a borrowed view instead.
fn structure(world: &World) -> WorldStructure {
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
fn vertices(geo: &Geo, slot: u16, tint: [f64; 4], turn: Option<([f64; 2], f64)>) -> Vec<Vertex> {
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
) -> Vec<CutMesh> {
    let structure = structure(world);
    let [x, z, w, d] = plot;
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
        return Vec::new();
    };
    let mut cut = Vec::new();
    let mut put = |scene: &mut Scene, part: &HousePart, turn: Option<([f64; 2], f64)>| {
        if part.geo.empty() || part.roof {
            return;
        }
        let (key, kind) = match &part.surface {
            HouseSurface::Surface { key, .. } => (Some(key.as_str()), Kind::Opaque),
            HouseSurface::Glass { .. } | HouseSurface::NeighbourGlass { .. } => {
                (Some(materials::CLEAR_GLASS), Kind::Glass)
            }
            HouseSurface::ContactShadow => (None, Kind::Glass),
        };
        let entry = key.and_then(material);
        let surface = entry.as_ref().map_or(Surface::plain(1.0, 0.0), Surface::of);
        let tint = entry.as_ref().map_or([1.0; 4], |e| {
            let [r, g, b] = client_scene::model_parts_b::hex_color(&e.color);
            [r, g, b, e.alpha.unwrap_or(1.0)]
        });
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
        // The sun's map sees the walls whole; the camera, cut.
        if casts != 0
            && let Some(t) = scene.mesh(kind, vs.clone(), indices.clone())
        {
            scene.place(t, &IDENTITY, casts);
        }
        cut.push(CutMesh {
            kind,
            vertices: vs,
            cut: part
                .geo
                .cut()
                .chunks(4)
                .map(|k| [k[0], k[1], k[2], k[3]])
                .collect(),
            indices,
        });
    };
    for part in &plan.parts {
        put(scene, part, None);
    }
    for door in &plan.doors {
        for part in &door.parts {
            put(scene, part, Some((door.pivot, door.close)));
        }
    }
    cut
}

/// The cutaway's look bits for `camera` (`PlayCanvasRenderer.updateCutaway`): the way it looks in xz past ±0.3.
pub fn look(camera: &Camera) -> u32 {
    let (dx, dz) = (
        camera.target[0] - camera.eye[0],
        camera.target[2] - camera.eye[2],
    );
    let l = (dx * dx + dz * dz).sqrt().max(1e-6);
    let (dx, dz) = (dx / l, dz / l);
    u32::from(dx > 0.3)
        | u32::from(dx < -0.3) << 1
        | u32::from(dz > 0.3) << 2
        | u32::from(dz < -0.3) << 3
}

/// `base` with the house's cut parts as the cutaway shows them looking `bits`: a vertex is cut where both its masks
/// have a bit of the look; a clamped one comes down to the stub (less its sink), a hidden one's triangles go.
pub fn cut_scene(base: &Scene, parts: &[CutMesh], bits: u32) -> Scene {
    let mut scene = base.clone();
    for p in parts {
        let cut = |k: &[u8; 4]| u32::from(k[0]) & bits != 0 && u32::from(k[2]) & bits != 0;
        let mut vs = p.vertices.clone();
        for (v, k) in vs.iter_mut().zip(&p.cut) {
            if cut(k) && u32::from(k[1]) == Cut::Clamp {
                v.position[1] = v.position[1].min((WALL_STUB - f64::from(k[3]) * 0.001) as f32);
            }
        }
        let hidden = |i: u32| {
            let k = &p.cut[i as usize];
            cut(k) && u32::from(k[1]) == Cut::Hide
        };
        let indices: Vec<u32> = p
            .indices
            .chunks(3)
            .filter(|t| !t.iter().any(|&i| hidden(i)))
            .flatten()
            .copied()
            .collect();
        if let Some(t) = scene.mesh(p.kind, vs, indices) {
            scene.place(t, &IDENTITY, flags::SHOWN);
        }
    }
    scene
}
