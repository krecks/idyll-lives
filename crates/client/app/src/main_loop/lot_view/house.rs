//! The viewed lot's house in the lot (S-01): `client_scene::house` builds each storey shown as the TS's
//! `pc/house.ts` does, and its parts become the lot's templates. What follows the cutaway is cut here on the CPU for
//! the camera's wall mode by H-03's shader cut: a part that follows the cutaway is a house mesh with its cut stream.

use client_base::assets_types::MaterialEntry;
use client_base::content_index::Content;
use client_base::content_types_a::StairShape;
use client_base::content_types_b::WindowStyleDef;
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::{Axis, MeshArrays, WallEdge};
use client_base::protocol_world::{GameKind, WorldMeshes, WorldStructure};
use client_base::render_types::ViewRect;
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row};
use client_game::bridge::World;
use client_render::gpu::instances::flags;
use client_render::gpu::meshes::Vertex;
use client_render::lot::{Kind, Scene, Surface};
use client_scene::doors;
use client_scene::geometry::Geo;
use client_scene::house::{
    DoorAxis, HouseLooks, HousePart, HousePlanner, HouseSurface, StoreyBuild, materials,
};
use client_scene::math::{compose, quat_yaw_pitch_roll};
use client_scene::nature::{Decor, PETALS, View as DecorView, nature_decor};
use std::collections::HashSet;

/// What of the house drawn lives on with the lot: its door leaves, and its roof's ridge and top for the doves
/// (`client_scene::birds::roof_ridge`, drawn space).
#[derive(Default)]
pub struct Kept {
    pub doors: Vec<HouseDoor>,
    pub ridge: (Vec<f64>, Option<f64>),
    /// The roofs' placements and the storey each is over (`roofVisible` with the walls up).
    pub roofs: Vec<(usize, f64)>,
    /// The closed parts' lids (`placeLids`): each placement and its storey.
    pub lids: Vec<(usize, f64)>,
}

/// A door leaf of the house drawn (`swingDoors`' doors): its placements, the storey's lift, how it turns.
pub struct HouseDoor {
    placed: Vec<usize>,
    /// The storey's lift and shift back over the ground's rows (a translation).
    at: [f64; 3],
    pivot: [f64; 2],
    /// Its doorway's middle (lot rows: the storey is in the row) and the way its wall runs.
    centre: [f64; 2],
    axis: doors::Axis,
    close: f64,
    opens: f64,
    slide: Option<[f64; 2]>,
    /// How far open: 0 shut, 1 open; -1 as built (it takes its first target at once, unheard).
    open: f64,
}

/// The house's doors' frame (`swingDoors`): each opens only for someone of `movers` (`doors::MOVER` floats each, lot
/// rows) going through it, and swings back once they are through, `DOOR_SWING` s a swing at speed 1 (quicker with
/// `rate`, up to 10x), `dt` the frame's seconds; the walkers' hands out to a leaf into `hand` (per resident row), a
/// leaf opening or falling shut into `heard`. A leaf that moved is placed again. Whether any moved.
pub fn swing_doors(
    list: &mut [HouseDoor],
    lot: &mut client_render::lot::Lot,
    movers: &[f64],
    (rate, dt): (f64, f64),
    hand: &mut [f32],
    heard: &mut Vec<client_base::render_types::DoorSound>,
) -> bool {
    if list.is_empty() {
        return false;
    }
    let lead = doors::door_lead(rate);
    let step = (dt / doors::DOOR_SWING * rate.clamp(1.0, 10.0)).min(1.0);
    let size = doors::door_cell(lead);
    let mut near = Default::default();
    doors::mover_cells(movers, size, &mut near);
    let mut swung = false;
    for d in list.iter_mut() {
        let [cx, cz] = d.centre;
        if d.open == 0.0 && !doors::anyone_near(&near, size, cx, cz) {
            continue;
        }
        let way = doors::going_through(movers, d.axis, d.centre, d.open == 1.0, lead, Some(hand));
        let target = if way != 0.0 { 1.0 } else { 0.0 };
        let open = if d.open < 0.0 {
            target
        } else if target > d.open {
            (d.open + step).min(target)
        } else {
            (d.open - step).max(target)
        };
        if open == d.open {
            continue;
        }
        doors::door_heard(heard, d.open, open, d.centre, false);
        d.open = open;
        let m = leaf_matrix(d, client_base::noise::smooth(open));
        for &p in &d.placed {
            lot.set_placement(p, &m);
        }
        swung = true;
    }
    swung
}

/// Where door `d`'s parts go `k` of the way open (eased): quick off the frame, slowing as it meets the jamb or the
/// wall; one that slides stays turned shut and slides into the wall. (Its vertices were turned shut about the pivot
/// as built: the turn from there, about the pivot, then the storey's lift.)
fn leaf_matrix(d: &HouseDoor, k: f64) -> [f32; 16] {
    let (turn, [sx, sz]) = match d.slide {
        Some([x, z]) => (0.0, [x * k, z * k]),
        None => (-d.close * d.opens * k, [0.0, 0.0]),
    };
    let (c, s) = (turn.cos(), turn.sin());
    let [px, pz] = d.pivot;
    [
        c,
        0.0,
        -s,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        s,
        0.0,
        c,
        0.0,
        d.at[0] + px + sx - (px * c + pz * s),
        d.at[1],
        d.at[2] + pz + sz - (-px * s + pz * c),
        1.0,
    ]
    .map(|v| v as f32)
}

const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// The windowless rooms of storey `storey` with tiles in `plot` (their lamps lit by day: `Lamps::set_dimmed`), and
/// those tiles, kept out of daylight (`markWindowless`; None: none).
pub(super) fn dark(
    world: &World,
    plot: [f64; 4],
    storey: f64,
) -> (HashSet<u32>, Option<client_render::rooms::DarkTiles>) {
    use client_scene::house::windowless::{dark_tiles, windowless_rooms};
    let diagonals = world.diagonals.as_deref().map_or(&[][..], Vec::as_slice);
    let rooms = windowless_rooms(
        world.width,
        world.depth,
        &world.rooms,
        &world.openings,
        diagonals,
    );
    let [x, z, w, d] = plot;
    let row = storey_row(&super::plot_view(world, plot, storey).layout, storey);
    let view = ViewRect { x, z, w, d };
    let dark = dark_tiles(
        world.width,
        &world.rooms,
        diagonals,
        Some(&view),
        storey,
        row,
        &rooms,
    );
    (
        dark.0.into_iter().map(u32::from).collect(),
        dark.1.map(Into::into),
    )
}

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

/// The stairwells of `world` as the house's storeys read them (`buildLot`): the tiles over each flight of stairs,
/// open to the storey below (the ground's too, over stairs down to the basement: a shaft under them, `pit`), and the
/// tile past each top step, on the storey above (`z * width + x`, lot rows).
fn stairwells(world: &World, content: &Content, layout: &StoreyLayout) -> (Vec<i64>, Vec<i64>) {
    let (mut holes, mut landings) = (Vec::new(), Vec::new());
    for o in world.objects.iter() {
        let Some(def) = content.object(&o.def).filter(|d| d.stairs == Some(true)) else {
            continue;
        };
        let k = storey_of_row(layout, o.z);
        // (Rows from its storey up to the one above.)
        let lift = storey_row(layout, k + 1.0) - storey_row(layout, k);
        for z in 0..o.d as i64 {
            for x in 0..o.w as i64 {
                holes.push(((o.z + lift) as i64 + z) * world.width as i64 + o.x as i64 + x);
            }
        }
        // A spiral winds round its square footprint and steps off its back left corner, to the left.
        let (far, mid_w, mid_d) = (
            o.w - 1.0,
            ((o.w - 1.0) / 2.0).floor(),
            ((o.d - 1.0) / 2.0).floor(),
        );
        let off = if def.stair == Some(StairShape::Spiral) {
            [[-1.0, 0.0], [0.0, far + 1.0], [far + 1.0, far], [far, -1.0]]
        } else {
            [[mid_w, -1.0], [-1.0, mid_d], [mid_w, o.d], [o.w, mid_d]]
        }[o.rot.rem_euclid(4.0) as usize];
        landings.push(((o.z + off[1] + lift) * world.width + o.x + off[0]) as i64);
    }
    (holes, landings)
}

/// The flights of stairs down to the basement of the plot `[x, z, w, d]` (`stairwells` in `buildLot`): each one's
/// tiles on the ground's rows (x, z, w, d).
pub fn stairs_down(world: &World, content: &Content, [x, z, w, d]: [f64; 4]) -> Vec<[f64; 4]> {
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    let below = storey_row(&layout, -1.0);
    (world.objects.iter())
        .filter(|o| {
            content.object(&o.def).and_then(|d| d.stairs) == Some(true)
                && storey_of_row(&layout, o.z) == -1.0
        })
        .map(|o| [o.x, o.z - below, o.w, o.d])
        .filter(|[sx, sz, sw, sd]| {
            let (cx, cz) = (sx + sw / 2.0, sz + sd / 2.0);
            cx >= x && cz >= z && cx <= x + w && cz <= z + d
        })
        .collect()
}

/// The garden dressing by species (`natureDecor`'s).
pub type Garden = Vec<(String, Decor)>;

/// The basement's pit (and the ground dug away over it) reaches this far past the plot (m), clear of walls on its edge.
pub const PIT_MARGIN: f64 = 0.3;

/// The storey `add` gives the roofs' placements: past every storey, so `storey_shown` shows them only with the house
/// drawn whole (`townWhole`: the view's storey taken as this).
pub const ROOF: f64 = f64::INFINITY;

/// The dug-out ground under `[x, z, w, d]` grown by `margin` (`buildPit`): earth walls round it, faced both ways
/// (today's are double-sided), and a floor under the basement's; the soil's own colour on the floor, the walls a
/// shade darker.
fn pit([x, z, w, d]: [f64; 4], margin: f64) -> Geo {
    let [x0, z0, x1, z1] = [x - margin, z - margin, x + w + margin, z + d + margin];
    let (y0, y1) = (-WALL_HEIGHT - 0.03, 0.0);
    let mut geo = Geo::new();
    geo.color("#FFFFFF", 1.0);
    geo.poly(
        &[[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        [0.0, 1.0, 0.0],
        None,
        None,
        None,
    );
    geo.color("#B4A898", 1.0);
    for (quad, n) in [
        (
            [[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]],
            [0.0, 0.0, 1.0],
        ),
        (
            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 0.0, -1.0],
        ),
        (
            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
            [1.0, 0.0, 0.0],
        ),
        (
            [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
            [-1.0, 0.0, 0.0],
        ),
    ] {
        geo.poly(&quad, n, None, None, None);
        geo.poly(&quad, n.map(|v: f64| -v), None, None, None);
    }
    geo
}

/// Adds the house of the plot `[x, z, w, d]` to `scene` on every storey, the basement's too, each lifted (or
/// lowered) to its height over the ground's rows (`buildLot`): what does not follow the cutaway and the full walls
/// for the sun's map as they are, what follows it as house meshes cut in the shader, every storey's alike; and in a
/// world with basements the pit dug under the plot (`buildPit`, the basement's) and a shaft round each flight of
/// stairs down (the ground's). Returns each placement made with its storey: those of the storeys not shown are kept
/// out of sight (`applyStoreys`; the roofs under `ROOF`), and the ground storey's garden dressing split into species (`natureDecor`: its
/// shrubs and lot trees, placed by `garden`).
pub fn add(
    scene: &mut Scene,
    world: &World,
    plot: [f64; 4],
    content: &Content,
    looks: HouseLooks,
    material: &dyn Fn(&str) -> Option<MaterialEntry>,
    layers: bool,
) -> (Vec<(usize, f64)>, Garden, Kept) {
    let mut structure = structure(world);
    let [x, z, w, d] = plot;
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    let count = world.storeys.unwrap_or(1.0);
    // The storeys built: the ground, then upstairs as far as there are walls, then the basement if it has walls.
    let has_walls =
        |z: f64| (world.walls.iter()).any(|e| e.z >= z && e.z <= z + d && e.x >= x && e.x <= x + w);
    let mut storeys: Vec<(f64, f64)> = (0..count.max(1.0) as u32)
        .map(|k| (f64::from(k), storey_row(&layout, f64::from(k))))
        .take_while(|&(k, shift)| k == 0.0 || has_walls(z + shift))
        .collect();
    let below = storey_row(&layout, -1.0);
    if world.basement.is_some() && has_walls(z + below) {
        storeys.push((-1.0, below));
    }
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
            Axis::H if storeys.iter().any(|(_, s)| e.z == z + s) => ((e.x, e.z), (e.x, e.z - 1.0)),
            Axis::H if storeys.iter().any(|(_, s)| e.z == z + s + d) => {
                ((e.x, e.z - 1.0), (e.x, e.z))
            }
            _ => return false,
        };
        !room(inner.0, inner.1) && room(outer.0, outer.1)
    };
    structure.walls.retain(|e| !neighbours(e));
    structure.openings.retain(|o| !neighbours(&o.edge));
    let (holes, landings) = stairwells(world, content, &layout);
    let mut planner = HousePlanner::new();
    planner.set_looks(looks);
    let put =
        |scene: &mut Scene, part: &HousePart, turn: Option<([f64; 2], f64)>, at: &[f64; 16]| {
            if part.geo.empty() {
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
                    scene.place(t, at, casts);
                }
                return;
            }
            if !part.cut {
                if let Some(t) = scene.mesh(kind, vs, indices) {
                    scene.place(t, at, flags::SHOWN | casts);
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
                scene.place(t, at, flags::SHOWN | casts);
            }
        };
    let mut levels = Vec::new();
    let mut decor = Vec::new();
    let mut leaves = Vec::new();
    // (The roofs' vertices, drawn space: the ridge the doves sit on.)
    let mut roof_points: Vec<[f64; 3]> = Vec::new();
    let mut roof_storeys = Vec::new();
    for &(k, shift) in &storeys {
        let first = scene.placed.len();
        // No roof where a room upstairs stands on this one (the ground covers the whole basement).
        let up = storey_row(&layout, k + 1.0) - shift;
        let covered = |cx: f64, cz: f64| {
            k < 0.0
                || k + 1.0 < count
                    && world
                        .rooms
                        .get(((cz + up) * world.width + cx) as usize)
                        .is_some_and(|r| *r != 0)
        };
        let Some(plan) = planner.build(
            &structure,
            Some(&ViewRect {
                x,
                z: z + shift,
                w,
                d,
            }),
            &StoreyBuild {
                upper: k != 0.0,
                basement: k < 0.0,
                covered: Some(&covered),
                holes: Some(&holes),
                landings: Some(&landings),
                ..Default::default()
            },
        ) else {
            if k == 0.0 {
                break;
            }
            continue;
        };
        // Lifted to its height, back over the ground's rows.
        let mut at = IDENTITY;
        (at[13], at[14]) = (k * WALL_HEIGHT, -shift);
        let mut roofs = Vec::new();
        for part in &plan.parts {
            let before = scene.placed.len();
            put(scene, part, None, &at);
            if part.roof {
                roofs.extend(before..scene.placed.len());
                let p = part.geo.pos();
                roof_points.extend(
                    (0..p.len() / 3)
                        .map(|i| [p[i * 3], p[i * 3 + 1] + at[13], p[i * 3 + 2] + at[14]]),
                );
            }
        }
        for door in &plan.doors {
            let before = scene.placed.len();
            for part in &door.parts {
                put(scene, part, Some((door.pivot, door.close)), &at);
            }
            leaves.push(HouseDoor {
                placed: (before..scene.placed.len()).collect(),
                at: [0.0, at[13], at[14]],
                pivot: door.pivot,
                centre: door.centre,
                axis: match door.axis {
                    DoorAxis::H => doors::Axis::H,
                    DoorAxis::V => doors::Axis::V,
                    DoorAxis::Slant(d) => doors::Axis::Diagonal(d),
                },
                close: door.close,
                opens: door.opens,
                slide: door.slide,
                open: -1.0,
            });
        }
        // (The roofs kept out of the storeys' veil (`ROOF`): shown with the house drawn whole from the town view, and
        // with the walls up over the storeys in view, `roofs`.)
        roof_storeys.extend(roofs.iter().map(|&p| (p, k)));
        levels.extend(
            (first..scene.placed.len()).map(|p| (p, if roofs.contains(&p) { ROOF } else { k })),
        );
        if k == 0.0 {
            let view = Some(DecorView { x, z, w, d });
            decor = nature_decor("model.bush", &plan.shrubs, None, None);
            decor.extend(nature_decor(
                "model.tree",
                &plan.trees,
                Some(&structure),
                view,
            ));
        }
    }
    // The pit under the plot, seen with the basement in view (the ground over it dug away), and a shaft round each
    // flight of stairs down, seen from the ground up through its stairwell.
    if world.basement.is_some() {
        let soil = material("material.soil");
        let slot = scene.surface(
            soil.as_ref()
                .map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, layers)),
        );
        let shafts = stairs_down(world, content, plot).into_iter();
        let shafts = shafts.map(|rect| (rect, 0.0, 0.0));
        for (rect, margin, k) in std::iter::once((plot, PIT_MARGIN, -1.0)).chain(shafts) {
            let geo = pit(rect, margin);
            if let Some(t) = scene.mesh(
                Kind::Opaque,
                vertices(&geo, slot, [1.0; 4], None),
                geo.idx().to_vec(),
            ) {
                scene.place(t, &IDENTITY, flags::SHOWN | flags::CASTS_SUN);
                levels.push((scene.placed.len() - 1, k));
            }
        }
    }
    // (Its porches, porch pieces and garage are the street's viewed lot's share: `client_render::street`, R-17.)
    let ridge = client_scene::birds::roof_ridge(|f| {
        for &[x, y, z] in &roof_points {
            f(x, y, z);
        }
    });
    (
        levels,
        decor,
        Kept {
            doors: leaves,
            ridge,
            roofs: roof_storeys,
            lids: Vec::new(),
        },
    )
}

/// Places the garden dressing `decor` (`add`'s) with the models `templates` names, each copy turned and scaled as
/// `placeDecor` does, casting but the fallen petals; returns the placements, all of the ground storey (the garden
/// goes with the ground dug away over the basement).
pub fn garden(
    scene: &mut Scene,
    decor: &[(String, Decor)],
    templates: &dyn Fn(&str) -> Option<usize>,
) -> Vec<(usize, f64)> {
    let mut levels = Vec::new();
    for (key, items) in decor {
        let Some(t) = templates(key) else { continue };
        let casts = if key == PETALS { 0 } else { flags::CASTS_SUN };
        for &[x, z, s, yaw] in items {
            let mut at = IDENTITY;
            compose(
                s,
                s,
                s,
                &quat_yaw_pitch_roll(yaw, 0.0, 0.0),
                x,
                0.0,
                z,
                &mut at,
            );
            scene.place(t, &at, flags::SHOWN | casts);
            levels.push((scene.placed.len() - 1, 0.0));
        }
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leaf's placement turns the parts built shut about its pivot as `vertices` turns them: `k` of the way open
    /// is the turn `close * (1 - opens * k)`; one that slides keeps its turn and moves along `slide`.
    #[test]
    fn a_leaf_opens_about_its_pivot_as_built() {
        let mut geo = Geo::default();
        geo.point([3.0, 1.0, 4.0], [0.0, 1.0, 0.0], 0.0, 0.0);
        let (pivot, close, opens) = ([2.5, 4.2], 0.7, 0.9);
        let shut = vertices(&geo, 0, [1.0; 4], Some((pivot, close)))[0].position;
        let mut d = HouseDoor {
            placed: Vec::new(),
            at: [0.0, 2.8, -10.0],
            pivot,
            centre: [3.0, 4.0],
            axis: doors::Axis::H,
            close,
            opens,
            slide: None,
            open: 0.0,
        };
        let k = 0.6;
        let want =
            vertices(&geo, 0, [1.0; 4], Some((pivot, close * (1.0 - opens * k))))[0].position;
        let m = leaf_matrix(&d, k);
        let [x, y, z] = shut;
        let got = [
            m[0] * x + m[4] * y + m[8] * z + m[12],
            m[1] * x + m[5] * y + m[9] * z + m[13],
            m[2] * x + m[6] * y + m[10] * z + m[14],
        ];
        let lifted = [want[0], want[1] + 2.8, want[2] - 10.0];
        assert!(
            (0..3).all(|i| (got[i] - lifted[i]).abs() < 1e-4),
            "{got:?} vs {lifted:?}"
        );
        d.slide = Some([0.8, 0.0]);
        let m = leaf_matrix(&d, 1.0);
        assert_eq!([m[0], m[12], m[13], m[14]], [1.0, 0.8, 2.8, -10.0]);
    }
}
