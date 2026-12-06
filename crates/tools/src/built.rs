//! `cargo built-dump <out dir>` (was `tools/built/{dump,samples,glb}.ts`): the built world's samples, made by the game's
//! own generators (`client-scene`: `HousePlanner::build`, the street's silhouettes, `far_house` and `far_look`,
//! `TownStreet`, `dress_building`, `write_fences`, `paint_car`), each as the meshes one frame draws of it, written as a
//! `.glb` a sample and `built.json`, which lists them, for `cargo check-glb --built <out dir>`.
//!
//! - **Houses**: each plan as the viewed lot's house (`house.<name>`: every storey, its doors shut, and the lot's garage
//!   and porch), as a neighbour's silhouette (`neighbour.<name>`), as the street's far house (`far.<name>`) and as the
//!   town view's box (`town.<name>`). The plans cover the roofs, one and two storeys, a porch, a garage, diagonal walls,
//!   every wall covering, a floor covering of each finish, and every door and window style.
//! - **The lots' buildings closed** (`building.<use>`, and as the town view's box `buildingFar.<use>`).
//! - **A street** (`street.block`), **fences** (`fence.<style>`) and **cars** (`car.<body>`).
//!
//! A sample's meshes are in the space the renderer draws them in (metres, y up, the game's z mirrored: the world hangs
//! under a root mirrored in z), so a triangle's winding and its normals are glTF's.

use std::collections::HashMap;
use std::path::Path;

use client_base::content_index::Content;
use client_base::js::number_to_string as num;
use client_base::lens::WALL_HEIGHT;
use client_base::pmath;
use client_base::protocol_build::FenceEdge;
use client_base::protocol_town::{BuildingUse, LotLook, RoofShape as LookRoof};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::ViewRect;
use client_base::storeys::StoreyLayout;
use client_scene::cars::{CAR_PAINT, CARS, paint_car};
use client_scene::geometry::Geo;
use client_scene::house::HousePlanner;
use client_scene::house::{
    FarPlot, GarageSpec, HouseLooks, HousePart, HouseSurface, Scheme, StoreyBuild, SurfacePattern,
    WALL_STUB, house_scheme, materials as hm,
};
use client_scene::street::StreetSource;
use client_scene::street::building_dress::dress_building;
use client_scene::street::fences::{FenceOut, write_fences};
use client_scene::street::painter::Painter;
use client_scene::street::plan::{Mode, NO_FOCUS, StreetBase, TownStreet, plan_street};
use client_scene::street::town_buildings::{
    RoofKind, TownBuilding, TownLotHouse, lot_building, lot_look_building, tower_of, unit_meshes,
};
use client_worldgen::housegen::generate_house;
use client_worldgen::housegen_types::GardenSize;
use client_worldgen::junctions_derive::derive_junctions;
use client_worldgen::shipped::{content, templates};
use client_worldgen::town_types::{Axis as TAxis, Door};
use serde_json::{Value, json};

pub const USAGE: &str =
    "usage: cargo built-dump <out dir>   (then cargo check-glb --built <out dir>)";

// ---- the glb writer (was glb.ts) ------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
pub enum Extra {
    Num(f64),
    Bool(bool),
    Str(String),
}
type Extras = Vec<(String, Extra)>;

/// A part as dumped: what one draw call draws.
#[derive(Clone)]
pub struct Mesh {
    pub name: String,
    /// A manifest key or one of the `BUILT_*` names.
    pub material: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub colors: Vec<u8>,
    /// The cutaway attribute, on parts that follow it.
    pub cut: Option<Vec<u8>>,
    pub indices: Vec<u32>,
    pub extras: Extras,
}

const PLAIN: &str = "built.plain";
const GLOW: &str = "built.glow";
const POOLS: &str = "built.lightPool";
const SHADOW: &str = "built.shadow";
const PAINT: &str = "built.roadPaint";

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn bytes_of<T: bytemuck_like::Pod>(v: &[T]) -> Vec<u8> {
    v.iter().flat_map(|x| x.le()).collect()
}
mod bytemuck_like {
    pub trait Pod {
        fn le(&self) -> Vec<u8>;
    }
    impl Pod for f32 {
        fn le(&self) -> Vec<u8> {
            self.to_le_bytes().to_vec()
        }
    }
    impl Pod for u32 {
        fn le(&self) -> Vec<u8> {
            self.to_le_bytes().to_vec()
        }
    }
    impl Pod for u8 {
        fn le(&self) -> Vec<u8> {
            vec![*self]
        }
    }
}

/// The meshes as one `.glb` file: one node and mesh a part, one primitive each (POSITION, NORMAL, TEXCOORD_0, COLOR_0
/// and, where the part follows the cutaway, `_CUT`), one material a name.
pub fn glb_of(meshes: &[Mesh]) -> Vec<u8> {
    let mut chunks: Vec<u8> = vec![];
    let (mut views, mut accessors): (Vec<String>, Vec<String>) = (vec![], vec![]);
    // An accessor over `data` (`width` numbers an element), its bytes on a 4-byte boundary.
    let mut accessor = |data: Vec<u8>,
                        count: usize,
                        component: u32,
                        width: usize,
                        target: u32,
                        extra: &str|
     -> usize {
        views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{},\"target\":{target}}}",
            chunks.len(),
            data.len()
        ));
        chunks.extend(data);
        while !chunks.len().is_multiple_of(4) {
            chunks.push(0);
        }
        let kind = if width == 1 {
            "SCALAR".to_string()
        } else {
            format!("VEC{width}")
        };
        accessors.push(format!("{{\"bufferView\":{},\"componentType\":{component},\"count\":{count},\"type\":\"{kind}\"{extra}}}", views.len() - 1));
        accessors.len() - 1
    };
    let mut materials: Vec<&str> = vec![];
    let (mut nodes, mut prims) = (vec![], vec![]);
    for m in meshes {
        if m.indices.is_empty() {
            continue;
        }
        let at = materials
            .iter()
            .position(|x| *x == m.material)
            .unwrap_or_else(|| {
                materials.push(&m.material);
                materials.len() - 1
            });
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for (i, p) in m.positions.iter().enumerate() {
            lo[i % 3] = lo[i % 3].min(f64::from(*p));
            hi[i % 3] = hi[i % 3].max(f64::from(*p));
        }
        let list = |v: [f64; 3]| format!("[{}]", v.map(num).join(","));
        let mut attrs = vec![
            format!(
                "\"POSITION\":{}",
                accessor(
                    bytes_of(&m.positions),
                    m.positions.len() / 3,
                    5126,
                    3,
                    34962,
                    &format!(",\"min\":{},\"max\":{}", list(lo), list(hi))
                )
            ),
            format!(
                "\"NORMAL\":{}",
                accessor(
                    bytes_of(&m.normals),
                    m.normals.len() / 3,
                    5126,
                    3,
                    34962,
                    ""
                )
            ),
            format!(
                "\"TEXCOORD_0\":{}",
                accessor(bytes_of(&m.uvs), m.uvs.len() / 2, 5126, 2, 34962, "")
            ),
            format!(
                "\"COLOR_0\":{}",
                accessor(
                    m.colors.clone(),
                    m.colors.len() / 4,
                    5121,
                    4,
                    34962,
                    ",\"normalized\":true"
                )
            ),
        ];
        if let Some(cut) = &m.cut {
            attrs.push(format!(
                "\"_CUT\":{}",
                accessor(cut.clone(), cut.len() / 4, 5121, 4, 34962, "")
            ));
        }
        let indices = accessor(bytes_of(&m.indices), m.indices.len(), 5125, 1, 34963, "");
        prims.push(format!("{{\"primitives\":[{{\"attributes\":{{{}}},\"indices\":{indices},\"material\":{at}}}]}}", attrs.join(",")));
        let extras = if m.extras.is_empty() {
            String::new()
        } else {
            let e: Vec<String> = m
                .extras
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}:{}",
                        quote(k),
                        match v {
                            Extra::Num(n) => num(*n),
                            Extra::Bool(b) => b.to_string(),
                            Extra::Str(s) => quote(s),
                        }
                    )
                })
                .collect();
            format!(",\"extras\":{{{}}}", e.join(","))
        };
        nodes.push(format!(
            "{{\"name\":{},\"mesh\":{}{extras}}}",
            quote(&m.name),
            prims.len() - 1
        ));
    }
    let ids: Vec<String> = (0..nodes.len()).map(|i| i.to_string()).collect();
    let mats: Vec<String> = materials
        .iter()
        .map(|n| format!("{{\"name\":{}}}", quote(n)))
        .collect();
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"cargo built-dump\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[{}]}}],\"nodes\":[{}],\"meshes\":[{}],\"materials\":[{}],\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        ids.join(","),
        nodes.join(","),
        prims.join(","),
        mats.join(","),
        accessors.join(","),
        views.join(","),
        chunks.len()
    );
    let mut json = json.into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(0x20);
    }
    let total = 12 + 8 + json.len() + 8 + chunks.len();
    let mut file = Vec::with_capacity(total);
    file.extend(0x4654_6c67u32.to_le_bytes());
    file.extend(2u32.to_le_bytes());
    file.extend((total as u32).to_le_bytes());
    file.extend((json.len() as u32).to_le_bytes());
    file.extend(0x4e4f_534au32.to_le_bytes());
    file.extend(json);
    file.extend((chunks.len() as u32).to_le_bytes());
    file.extend(0x004e_4942u32.to_le_bytes());
    file.extend(chunks);
    file
}

// ---- meshes ---------------------------------------------------------------------------------------------

/// Where a part's geometry goes as it is dumped: `dy` m up and `dz` m along z (a storey on its rows), then turned `turn`
/// about y round `pivot` (a door leaf shut).
#[derive(Clone, Copy, Default)]
struct Placed {
    dy: f64,
    dz: f64,
    turn: f64,
    pivot: [f64; 2],
}

/// A geometry as a dumped mesh: its vertices placed, then mirrored in z as the world root mirrors them (the geometry is
/// first rounded to float32, as the TS's is).
fn mesh_of(name: &str, material: &str, geo: &Geo, extras: Extras, cut: bool, at: Placed) -> Mesh {
    let n = geo.vertex_count();
    let (mut positions, mut normals) = (vec![0f32; n * 3], vec![0f32; n * 3]);
    let (c, s) = (at.turn.cos(), at.turn.sin());
    let [px, pz] = at.pivot;
    let (pos, nor) = (geo.pos(), geo.nor());
    let f = |v: f64| f64::from(v as f32);
    for i in (0..n * 3).step_by(3) {
        // (A turn about y as an entity under the mirrored root makes one: x' = x cos + z sin, z' = z cos - x sin.)
        let (x, z) = (f(pos[i]) - px, f(pos[i + 2]) - pz);
        positions[i] = (px + x * c + z * s) as f32;
        positions[i + 1] = (f(pos[i + 1]) + at.dy) as f32;
        positions[i + 2] = (-(pz + z * c - x * s + at.dz)) as f32;
        let (nx, ny, nz) = (f(nor[i]), f(nor[i + 1]), f(nor[i + 2]));
        normals[i] = (nx * c + nz * s) as f32;
        normals[i + 1] = ny as f32;
        normals[i + 2] = (-(nz * c - nx * s)) as f32;
    }
    Mesh {
        name: name.into(),
        material: material.into(),
        positions,
        normals,
        uvs: geo.uv().iter().map(|v| *v as f32).collect(),
        colors: geo.col().to_vec(),
        cut: cut.then(|| geo.cut().to_vec()),
        indices: geo.idx().to_vec(),
        extras,
    }
}

/// What a house part is drawn with, as a material's name.
fn material_of(part: &HousePart) -> String {
    match &part.surface {
        HouseSurface::Surface { key, .. } => key.clone(),
        HouseSurface::Glass { .. } => hm::CLEAR_GLASS.into(),
        HouseSurface::NeighbourGlass { .. } => hm::GLASS.into(),
        HouseSurface::ContactShadow => SHADOW.into(),
    }
}

/// A house part as a dumped mesh, with what the checks read of it: whether it is a roof, only in the shadow map, a pattern.
fn part_mesh(part: &HousePart, mut extras: Extras, at: Placed) -> Mesh {
    let flag = |on: bool, k: &str, out: &mut Extras| {
        if on {
            out.push((k.into(), Extra::Bool(true)));
        }
    };
    flag(part.roof, "roof", &mut extras);
    flag(part.shadow_only, "shadowOnly", &mut extras);
    flag(part.cast, "cast", &mut extras);
    if let HouseSurface::Surface {
        pattern: Some(p), ..
    } = &part.surface
    {
        extras.push((
            "pattern".into(),
            Extra::Str(
                match p {
                    SurfacePattern::Stripes => "stripes",
                    SurfacePattern::Whitewash => "whitewash",
                }
                .into(),
            ),
        ));
    }
    mesh_of(
        &part.name,
        &material_of(part),
        &part.geo,
        extras,
        part.cut,
        at,
    )
}

/// Meshes of the same name, material and extras as one, as the street draws its chunks' shares of a layer.
fn merged(meshes: Vec<Mesh>) -> Vec<Mesh> {
    let mut by: Vec<(String, Vec<Mesh>)> = vec![];
    for m in meshes {
        if m.indices.is_empty() {
            continue;
        }
        let key = format!(
            "{}|{}|{}|{}",
            m.name,
            m.material,
            m.extras
                .iter()
                .map(|(k, v)| format!(
                    "{k}={}",
                    match v {
                        Extra::Num(n) => num(*n),
                        Extra::Bool(b) => b.to_string(),
                        Extra::Str(s) => s.clone(),
                    }
                ))
                .collect::<Vec<_>>()
                .join(","),
            m.cut.is_some()
        );
        match by.iter_mut().find(|(k, _)| *k == key) {
            Some((_, l)) => l.push(m),
            None => by.push((key, vec![m])),
        }
    }
    by.into_iter()
        .map(|(_, mut list)| {
            if list.len() == 1 {
                return list.remove(0);
            }
            let mut out = list[0].clone();
            let mut v = out.positions.len() / 3;
            for m in &list[1..] {
                out.positions.extend(&m.positions);
                out.normals.extend(&m.normals);
                out.uvs.extend(&m.uvs);
                out.colors.extend(&m.colors);
                if let (Some(a), Some(b)) = (&mut out.cut, &m.cut) {
                    a.extend(b);
                }
                out.indices.extend(m.indices.iter().map(|i| i + v as u32));
                v += m.positions.len() / 3;
            }
            out
        })
        .collect()
}

// ---- samples --------------------------------------------------------------------------------------------

pub struct Sample {
    /// `<kind>.<name>`: its file's name, and its key in the gate's baseline.
    pub key: String,
    pub kind: &'static str,
    /// A far version: the sample it is the far version of.
    pub of: Option<String>,
    pub about: String,
    pub storeys: Option<f64>,
    pub meshes: Vec<Mesh>,
}

type Seg = [f64; 4];
#[derive(Clone, Copy, PartialEq)]
enum Ax {
    X,
    Z,
}
/// A door or a window in a wall: its edge (`X`: along x on grid line `z`; `Z`: along z on grid line `x`).
#[derive(Clone, Copy)]
struct Gap {
    x: f64,
    z: f64,
    axis: Ax,
}
type Thing = (String, f64, f64, f64);
#[derive(Clone, Default)]
struct Floor {
    walls: Vec<Seg>,
    doors: Vec<Gap>,
    windows: Vec<Gap>,
    objects: Vec<Thing>,
}
struct Plan {
    name: String,
    about: String,
    lot: (f64, f64),
    floor: Floor,
    upper: Option<Floor>,
    /// Diagonal walls across tiles: (axis, x, z, kind).
    diagonals: Vec<(&'static str, f64, f64, &'static str)>,
    look: fn(&Scheme) -> bool,
    roof: Option<(&'static str, &'static str)>,
    each: bool,
    painted: Option<&'static str>,
    porch: bool,
    garage: bool,
}

fn boxed(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Seg> {
    vec![
        [x0, z0, x1, z0],
        [x0, z1, x1, z1],
        [x0, z0, x0, z1],
        [x1, z0, x1, z1],
    ]
}
fn along(axis: Ax, at: f64, places: &[f64]) -> Vec<Gap> {
    places
        .iter()
        .map(|p| {
            if axis == Ax::X {
                Gap { x: *p, z: at, axis }
            } else {
                Gap { x: at, z: *p, axis }
            }
        })
        .collect()
}
fn cat<T>(parts: Vec<Vec<T>>) -> Vec<T> {
    parts.into_iter().flatten().collect()
}
fn thing(def: &str, x: f64, z: f64) -> Thing {
    (def.into(), x, z, 0.0)
}
fn gaps(list: &[Door]) -> Vec<Gap> {
    list.iter()
        .map(|d| Gap {
            x: d.x,
            z: d.z,
            axis: if d.axis == TAxis::X { Ax::X } else { Ax::Z },
        })
        .collect()
}
fn things(list: &[client_worldgen::town_types::Placement]) -> Vec<Thing> {
    list.iter()
        .map(|p| (p.def.clone(), p.x, p.z, p.rot))
        .collect()
}

fn plan(name: &str, about: &str, lot: (f64, f64), floor: Floor, look: fn(&Scheme) -> bool) -> Plan {
    Plan {
        name: name.into(),
        about: about.into(),
        lot,
        floor,
        upper: None,
        diagonals: vec![],
        look,
        roof: None,
        each: false,
        painted: None,
        porch: false,
        garage: false,
    }
}

/// The generator's house for a lot size (`housegen.json`): the first of its seeds whose house has as many storeys as asked.
fn generated(
    name: &str,
    about: &str,
    size: &str,
    storeys: usize,
    look: fn(&Scheme) -> bool,
) -> Result<Plan, String> {
    let (t, c) = (templates(), content());
    let sizes = t.lot_sizes.as_ref().ok_or("lotSizes")?;
    let lot = *sizes.get(size).ok_or("lot size")?;
    let cfg = t.r#gen.as_ref().ok_or("housegen")?;
    let info = t.info.as_ref().ok_or("infos")?;
    let mut seed = 7919.0;
    while seed < 7919.0 * 200.0 {
        let found = generate_house(
            cfg,
            info,
            lot,
            t.plot.width,
            size,
            seed,
            c.lamp_tiles,
            c.window_tiles,
            None,
            Some(GardenSize::Roomy),
        );
        seed += 7919.0;
        let Some(h) = found else { continue };
        if h.upper.is_some() != (storeys == 2) {
            continue;
        }
        let at = seed - 7919.0;
        let floor =
            |walls: &[[f64; 4]],
             doors: &[Door],
             windows: Option<&Vec<Door>>,
             objects: &[client_worldgen::town_types::Placement]| Floor {
                walls: walls.to_vec(),
                doors: gaps(doors),
                windows: windows.map(|w| gaps(w)).unwrap_or_default(),
                objects: things(objects),
            };
        let lot = h.lot.unwrap_or(lot);
        let mut p = plan(
            name,
            &format!("{about} (seed {}: {})", num(at), h.name),
            (lot.width, lot.depth),
            floor(&h.walls, &h.doors, h.windows.as_ref(), &h.objects),
            look,
        );
        p.upper = h
            .upper
            .as_ref()
            .map(|u| floor(&u.walls, &u.doors, u.windows.as_ref(), &u.objects));
        p.porch = true;
        return Ok(p);
    }
    Err(format!(
        "no house of {storeys} storeys generated for a {size} lot"
    ))
}

/// The plans, in the order they are dumped.
fn plans() -> Result<Vec<Plan>, String> {
    let t = templates();
    let maple = t
        .houses
        .iter()
        .find(|h| h.id == "maple")
        .ok_or("no maple house")?;
    let (ax, az) = (Ax::X, Ax::Z);
    let mut out = vec![];
    let mut p = plan(
        "cottage",
        "houses.json's Maple Cottage: one storey, a plain box, siding under a gable roof of its own look, a porch",
        (t.plot.width, t.plot.depth),
        Floor {
            walls: maple.walls.clone(),
            doors: gaps(&maple.doors),
            windows: gaps(maple.windows.as_deref().unwrap_or(&[])),
            objects: things(&maple.objects),
        },
        |s| !s.brick && !s.hip && s.shutters,
    );
    p.porch = true;
    out.push(p);
    let mut p = plan(
        "brick",
        "one storey, a plain box in brick under a hip roof of its own look, a garage beside it",
        (22.0, 18.0),
        Floor {
            walls: cat(vec![
                boxed(3.0, 4.0, 12.0, 11.0),
                vec![[8.0, 4.0, 8.0, 11.0], [3.0, 8.0, 8.0, 8.0]],
            ]),
            doors: cat(vec![
                along(ax, 4.0, &[5.0]),
                along(az, 8.0, &[5.0, 9.0]),
                along(ax, 8.0, &[6.0]),
            ]),
            windows: cat(vec![
                along(ax, 4.0, &[3.0, 9.0, 10.0]),
                along(ax, 11.0, &[4.0, 6.0, 9.0, 10.0]),
                along(az, 3.0, &[5.0, 9.0]),
                along(az, 12.0, &[5.0, 6.0, 9.0]),
            ]),
            objects: vec![
                thing("sofa", 4.0, 9.0),
                thing("fridge", 9.0, 5.0),
                thing("bed", 4.0, 5.0),
                thing("toilet", 10.0, 9.0),
            ],
        },
        |s| s.brick && s.hip && s.shutters,
    );
    p.garage = true;
    out.push(p);
    let mut p = plan(
        "painted",
        "one storey, a plain box whose outside the player painted (brick.red) under the roof they chose (flat, navy)",
        (18.0, 16.0),
        Floor {
            walls: cat(vec![
                boxed(3.0, 4.0, 11.0, 10.0),
                vec![[7.0, 4.0, 7.0, 10.0]],
            ]),
            doors: cat(vec![along(ax, 4.0, &[5.0]), along(az, 7.0, &[6.0])]),
            windows: cat(vec![
                along(ax, 4.0, &[3.0, 8.0, 9.0]),
                along(ax, 10.0, &[4.0, 5.0, 8.0, 9.0]),
                along(az, 3.0, &[5.0, 8.0]),
                along(az, 11.0, &[5.0, 8.0]),
            ]),
            objects: vec![thing("sofa", 4.0, 5.0), thing("bed", 8.0, 5.0)],
        },
        |s| !s.brick && !s.hip,
    );
    (p.roof, p.painted, p.porch) = (Some(("flat", "navy")), Some("brick.red"), true);
    out.push(p);
    let mut p = plan(
        "finishes",
        "one storey, an L with diagonal walls: every wall covering inside, a floor of each finish, every door and window style; the roof chosen (steep gable, terracotta)",
        (26.0, 22.0),
        Floor {
            walls: vec![
                [3.0, 3.0, 14.0, 3.0],
                [3.0, 3.0, 3.0, 15.0],
                [3.0, 15.0, 9.0, 15.0],
                [9.0, 15.0, 9.0, 9.0],
                [9.0, 9.0, 14.0, 9.0],
                [15.0, 4.0, 15.0, 8.0],
                [3.0, 6.0, 9.0, 6.0],
                [3.0, 9.0, 9.0, 9.0],
                [3.0, 12.0, 9.0, 12.0],
                [6.0, 3.0, 6.0, 6.0],
                [9.0, 3.0, 9.0, 9.0],
                [12.0, 3.0, 12.0, 9.0],
                [6.0, 9.0, 6.0, 12.0],
            ],
            doors: cat(vec![
                along(ax, 3.0, &[4.0]),
                along(ax, 12.0, &[4.0, 7.0]),
                along(ax, 9.0, &[4.0, 7.0]),
                along(ax, 6.0, &[4.0, 7.0]),
                along(az, 9.0, &[4.0, 7.0]),
                along(az, 12.0, &[5.0]),
                along(ax, 15.0, &[5.0]),
            ]),
            windows: cat(vec![
                along(ax, 3.0, &[7.0, 10.0, 13.0]),
                along(az, 3.0, &[4.0, 7.0, 10.0, 13.0]),
                along(az, 15.0, &[5.0, 7.0]),
                along(ax, 9.0, &[10.0, 12.0]),
                along(ax, 15.0, &[7.0]),
                along(az, 9.0, &[13.0]),
            ]),
            objects: vec![
                thing("toilet", 4.0, 4.0),
                thing("fridge", 7.0, 4.0),
                thing("sofa", 10.0, 4.0),
                thing("bed", 13.0, 5.0),
                thing("bed", 4.0, 7.0),
                thing("sofa", 7.0, 7.0),
                thing("shower", 4.0, 10.0),
                thing("stove", 7.0, 10.0),
                thing("bed", 4.0, 13.0),
            ],
        },
        |s| !s.brick && s.shutters,
    );
    // (Two corners of the wing cut off, one with a window in it; a door across a corner of a room.)
    p.diagonals = vec![
        ("dp", 14.0, 3.0, "window"),
        ("dn", 14.0, 8.0, "wall"),
        ("dp", 10.0, 6.0, "door"),
    ];
    (p.roof, p.each) = (Some(("steepGable", "terracotta")), true);
    out.push(p);
    // The two storeys' common plain box.
    let box2 = || {
        cat(vec![
            boxed(3.0, 3.0, 11.0, 10.0),
            vec![[7.0, 3.0, 7.0, 10.0]],
        ])
    };
    let mut p = plan(
        "two-storey",
        "two storeys, a plain box under the roof chosen (hip, slate)",
        (18.0, 16.0),
        Floor {
            walls: box2(),
            doors: cat(vec![along(ax, 3.0, &[5.0]), along(az, 7.0, &[6.0])]),
            windows: cat(vec![
                along(ax, 3.0, &[4.0, 8.0, 9.0]),
                along(ax, 10.0, &[4.0, 5.0, 8.0, 9.0]),
                along(az, 3.0, &[5.0, 8.0]),
                along(az, 11.0, &[5.0, 8.0]),
            ]),
            objects: vec![thing("sofa", 4.0, 5.0), thing("fridge", 8.0, 5.0)],
        },
        |s| !s.brick,
    );
    p.upper = Some(Floor {
        walls: box2(),
        doors: along(az, 7.0, &[6.0]),
        windows: cat(vec![
            along(ax, 3.0, &[4.0, 5.0, 8.0, 9.0]),
            along(ax, 10.0, &[4.0, 5.0, 8.0, 9.0]),
            along(az, 3.0, &[5.0, 8.0]),
            along(az, 11.0, &[5.0, 8.0]),
        ]),
        objects: vec![thing("bed", 4.0, 5.0), thing("toilet", 8.0, 5.0)],
    });
    (p.roof, p.porch) = (Some(("hip", "slate")), true);
    out.push(p);
    // The three roofs below a smaller upper storey share the lower one.
    let lower = || Floor {
        walls: cat(vec![
            boxed(3.0, 3.0, 13.0, 12.0),
            vec![[8.0, 3.0, 8.0, 12.0]],
        ]),
        doors: cat(vec![along(ax, 3.0, &[5.0]), along(az, 8.0, &[7.0])]),
        windows: cat(vec![
            along(ax, 3.0, &[4.0, 9.0, 11.0]),
            along(ax, 12.0, &[4.0, 6.0, 9.0, 11.0]),
            along(az, 3.0, &[5.0, 9.0]),
            along(az, 13.0, &[5.0, 9.0]),
        ]),
        objects: vec![thing("sofa", 4.0, 5.0), thing("fridge", 9.0, 5.0)],
    };
    let mut p = plan(
        "ring",
        "two storeys, the upper on the middle of the lower: the roof below a ring round it, of its own look",
        (20.0, 18.0),
        lower(),
        |s| !s.brick && s.hip,
    );
    p.upper = Some(Floor {
        walls: boxed(5.0, 5.0, 11.0, 10.0),
        doors: vec![],
        windows: cat(vec![
            along(ax, 5.0, &[6.0, 9.0]),
            along(ax, 10.0, &[6.0, 9.0]),
            along(az, 5.0, &[7.0]),
            along(az, 11.0, &[7.0]),
        ]),
        objects: vec![thing("bed", 6.0, 6.0)],
    });
    out.push(p);
    let mut p = plan(
        "wing",
        "two storeys, the upper along the back of the lower and in from its ends: the roof below a U round it; the roof chosen (low hip, moss)",
        (20.0, 18.0),
        lower(),
        |s| s.brick,
    );
    p.upper = Some(Floor {
        walls: boxed(5.0, 7.0, 11.0, 12.0),
        doors: vec![],
        windows: cat(vec![
            along(ax, 7.0, &[6.0, 9.0]),
            along(ax, 12.0, &[6.0, 9.0]),
            along(az, 5.0, &[9.0]),
            along(az, 11.0, &[9.0]),
        ]),
        objects: vec![thing("bed", 6.0, 8.0)],
    });
    p.roof = Some(("lowHip", "moss"));
    out.push(p);
    let mut p = plan(
        "corner",
        "two storeys, the upper on a corner of the lower: the roof below an L round it; the roof chosen (gable, charcoal)",
        (20.0, 18.0),
        lower(),
        |s| !s.brick,
    );
    p.upper = Some(Floor {
        walls: boxed(3.0, 3.0, 8.0, 8.0),
        doors: vec![],
        windows: cat(vec![
            along(ax, 3.0, &[4.0, 6.0]),
            along(ax, 8.0, &[4.0, 6.0]),
            along(az, 3.0, &[5.0]),
            along(az, 8.0, &[5.0]),
        ]),
        objects: vec![thing("bed", 4.0, 4.0)],
    });
    p.roof = Some(("gable", "charcoal"));
    out.push(p);
    out.push(generated(
        "generated-small",
        "housegen.json's house of one storey for a small lot, of its own look",
        "small",
        1,
        |s| !s.brick,
    )?);
    out.push(generated(
        "generated-tall",
        "housegen.json's house of two storeys for a medium lot, of its own look",
        "medium",
        2,
        |_| true,
    )?);
    Ok(out)
}

// ---- a plan as a world ----------------------------------------------------------------------------------

/// The street in front of a lot: its width, and the rows of a storey before the lot's (m).
const STREET: f64 = 10.0;
/// The lot beside the house's, empty: the one in view when the house is a neighbour's.
const NEXT: f64 = 12.0;

/// A world from JSON, the fields a sample leaves out filled in.
fn world(v: Value) -> Result<WorldStructure, String> {
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let mut w = json!({ "version": 0, "lotVersion": 0, "mode": "living", "exits": [], "sims": [], "households": [], "walls": [], "openings": [], "objects": [], "meshes": { "walls": m, "wallsLow": m, "floors": m } });
    for (k, x) in v.as_object().ok_or("a world object")? {
        w[k] = x.clone();
    }
    serde_json::from_value(w).map_err(|e| format!("a world: {e}"))
}

fn index_of(list: &[String], id: &str) -> Result<usize, String> {
    list.iter()
        .position(|e| e == id)
        .ok_or(format!("no {id} in the content"))
}

/// A plan as the world the renderer is given: its lot at (`ox`, `STREET`) with the street along its -z side and an empty
/// lot beside it, every storey on its rows.
fn world_of(plan: &Plan, ox: f64, c: &Content) -> Result<WorldStructure, String> {
    let (w, d) = plan.lot;
    let big_w = (ox + w + NEXT) as usize;
    let sd = (d + STREET) as usize;
    let floors: Vec<&Floor> = std::iter::once(&plan.floor)
        .chain(plan.upper.as_ref())
        .collect();
    let big_d = sd * floors.len();
    let rows = |k: usize| STREET as usize + k * sd;
    let ox_u = ox as usize;
    // Wall edges: 0 none, 1 a wall, 2 a door, 3 a window.
    let mut h = vec![0u8; big_w * (big_d + 1)];
    let mut v = vec![0u8; (big_w + 1) * big_d];
    for (k, f) in floors.iter().enumerate() {
        for [ax, az, bx, bz] in &f.walls {
            let (ax, az, bx, bz) = (*ax as usize, *az as usize, *bx as usize, *bz as usize);
            if az == bz {
                for x in ax.min(bx)..ax.max(bx) {
                    h[(az + rows(k)) * big_w + ox_u + x] = 1;
                }
            } else if ax == bx {
                for z in az.min(bz)..az.max(bz) {
                    v[(z + rows(k)) * (big_w + 1) + ox_u + ax] = 1;
                }
            } else {
                return Err(format!("{}: a wall segment runs along the grid", plan.name));
            }
        }
        for (list, kind) in [(&f.doors, 2u8), (&f.windows, 3u8)] {
            for g in list {
                let (gx, gz) = (g.x as usize, g.z as usize);
                let (at, edges) = if g.axis == Ax::X {
                    ((gz + rows(k)) * big_w + ox_u + gx, &mut h)
                } else {
                    ((gz + rows(k)) * (big_w + 1) + ox_u + gx, &mut v)
                };
                if edges[at] != 1 {
                    return Err(format!(
                        "{}: a {} at {}, {} on storey {k} is in no wall, or in another's place",
                        plan.name,
                        if kind == 2 { "door" } else { "window" },
                        g.x,
                        g.z
                    ));
                }
                edges[at] = kind;
            }
        }
    }
    // Diagonal walls by tile; a tile one splits has two halves: half 0 touches its -z side (and its +x side for `dp`, its
    // -x side for `dn`), half 1 the two others.
    let mut diagonal_at: HashMap<usize, &str> = HashMap::new();
    for g in &plan.diagonals {
        diagonal_at.insert((g.2 as usize + rows(0)) * big_w + ox_u + g.1 as usize, g.0);
    }
    let half_on = |t: usize, s: usize| -> usize {
        match diagonal_at.get(&t) {
            None => 0,
            Some(&"dp") => [0, 0, 1, 1][s],
            Some(_) => [0, 1, 1, 0][s],
        }
    };
    // Rooms: what can't be reached from the edge of a storey's rows without crossing a wall (doors and windows are walls).
    let mut label = vec![-1i32; big_w * big_d * 2];
    let flood = |label: &mut Vec<i32>, t: usize, half: usize, id: i32| {
        let mut stack = vec![t * 2 + half];
        while let Some(node) = stack.pop() {
            let (tile, hf) = (node >> 1, node & 1);
            if label[node] >= 0 {
                continue;
            }
            label[node] = id;
            if !diagonal_at.contains_key(&tile) {
                label[node ^ 1] = id;
            }
            let (x, z) = ((tile % big_w) as i64, (tile / big_w) as i64);
            let first = (z / sd as i64) * sd as i64;
            for s in 0..4usize {
                if diagonal_at.contains_key(&tile) && half_on(tile, s) != hf {
                    continue;
                }
                let (nx, nz) = (x + [0, 1, 0, -1][s], z + [-1, 0, 1, 0][s]);
                if nx < 0 || nx >= big_w as i64 || nz < first || nz >= first + sd as i64 {
                    continue;
                }
                let (xu, zu) = (x as usize, z as usize);
                let wall = match s {
                    0 => h[zu * big_w + xu],
                    2 => h[(zu + 1) * big_w + xu],
                    1 => v[zu * (big_w + 1) + xu + 1],
                    _ => v[zu * (big_w + 1) + xu],
                };
                if wall != 0 {
                    continue;
                }
                let next = nz as usize * big_w + nx as usize;
                stack.push(next * 2 + half_on(next, (s + 2) % 4));
            }
        }
    };
    for k in 0..floors.len() {
        for x in 0..big_w {
            for z in [k * sd, k * sd + sd - 1] {
                for half in 0..2 {
                    flood(&mut label, z * big_w + x, half, 0);
                }
            }
        }
        for z in k * sd..(k + 1) * sd {
            for x in [0, big_w - 1] {
                for half in 0..2 {
                    flood(&mut label, z * big_w + x, half, 0);
                }
            }
        }
    }
    let mut next = 1;
    for node in 0..label.len() {
        if label[node] < 0 {
            flood(&mut label, node >> 1, node & 1, next);
            next += 1;
        }
    }
    let rooms: Vec<i32> = (0..big_w * big_d)
        .map(|t| label[t * 2].max(label[t * 2 + 1]))
        .collect();
    let room = |x: i64, z: i64| -> i64 {
        if x >= 0 && z >= 0 && x < big_w as i64 && z < big_d as i64 {
            i64::from(rooms[z as usize * big_w + x as usize])
        } else {
            0
        }
    };

    // The walls as the simulation lists them, with their coverings: a plan with `each` has every wall covering in turn on
    // its inside faces; one `painted`, that covering on its outside faces.
    let covering_ids: Vec<String> = c.wall_coverings.iter().map(|w| w.id.clone()).collect();
    let painted = match plan.painted {
        Some(p) => index_of(&covering_ids, p)? as f64 + 1.0,
        None => 0.0,
    };
    let (mut faces, mut doors, mut windows) = (0usize, 0usize, 0usize);
    let mut cover = |inside: bool| -> f64 {
        if inside {
            if plan.each {
                faces += 1;
                ((faces - 1) % c.wall_coverings.len()) as f64 + 1.0
            } else {
                0.0
            }
        } else {
            painted
        }
    };
    let (mut walls, mut openings) = (vec![], vec![]);
    let mut add = |axis: &str, x: usize, z: usize, e: u8| {
        if e == 0 {
            return;
        }
        // (Face 0 looks towards -z or -x: the tile before the edge sees it.)
        let (before, after) = if axis == "h" {
            (room(x as i64, z as i64 - 1), room(x as i64, z as i64))
        } else {
            (room(x as i64 - 1, z as i64), room(x as i64, z as i64))
        };
        let look = [cover(before != 0), cover(after != 0)];
        let mut wall = json!({ "axis": axis, "x": x, "z": z });
        if look[0] != 0.0 || look[1] != 0.0 {
            wall["faces"] = json!(look);
        }
        walls.push(wall.clone());
        for (kind, on) in [("door", e == 2), ("window", e == 3)] {
            if on {
                let mut o = wall.clone();
                o["kind"] = json!(kind);
                if plan.each {
                    let n = if kind == "door" {
                        (doors, c.door_styles.len())
                    } else {
                        (windows, c.window_styles.len())
                    };
                    o["style"] = json!(n.0 % n.1);
                    if kind == "door" {
                        doors += 1
                    } else {
                        windows += 1
                    }
                }
                openings.push(o);
            }
        }
    };
    for z in 0..=big_d {
        for x in 0..big_w {
            add("h", x, z, h[z * big_w + x]);
        }
    }
    for z in 0..big_d {
        for x in 0..=big_w {
            add("v", x, z, v[z * (big_w + 1) + x]);
        }
    }
    let mut diagonals = vec![];
    for (i, g) in plan.diagonals.iter().enumerate() {
        let t = (g.2 as usize + rows(0)) * big_w + ox_u + g.1 as usize;
        let of = [label[t * 2], label[t * 2 + 1]];
        let look = [cover(of[0] != 0), cover(of[1] != 0)];
        let mut o = json!({ "axis": g.0, "x": ox + g.1, "z": g.2 + rows(0) as f64, "kind": g.3, "rooms": of });
        if look[0] != 0.0 || look[1] != 0.0 {
            o["faces"] = json!(look);
        }
        if plan.each && g.3 != "wall" {
            o["style"] = json!(
                (i + 3)
                    % if g.3 == "door" {
                        c.door_styles.len()
                    } else {
                        c.window_styles.len()
                    }
            );
        }
        diagonals.push(o);
    }
    // On a plan with `each`, every finish of floor covering: the first covering of each, in turn tile by tile over the
    // rooms (there are more finishes than rooms).
    let mut laid = vec![];
    if plan.each {
        let mut finishes: Vec<&str> = vec![];
        for f in &c.floor_coverings {
            let name = f.finish.as_str();
            if !finishes.contains(&name) {
                finishes.push(name);
            }
        }
        let firsts: Vec<usize> = finishes
            .iter()
            .map(|f| {
                c.floor_coverings
                    .iter()
                    .position(|c| c.finish.as_str() == *f)
                    .unwrap_or(0)
            })
            .collect();
        let mut k = 0;
        for z in 0..big_d {
            for x in 0..big_w {
                if room(x as i64, z as i64) != 0 {
                    laid.push(json!([x, z, firsts[k % firsts.len()] + 1]));
                    k += 1;
                }
            }
        }
    }
    let mut placed = vec![];
    for (k, f) in floors.iter().enumerate() {
        for (i, o) in f.objects.iter().enumerate() {
            let (fw, fd) = c
                .object(&o.0)
                .and_then(|d| d.footprint)
                .unwrap_or((1.0, 1.0));
            let (pw, pd) = if o.3 % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
            placed.push(json!({ "id": k * 1000 + i, "def": o.0, "x": ox + o.1, "z": o.2 + rows(k) as f64, "rot": o.3, "w": pw, "d": pd, "quality": 0, "sellValue": null }));
        }
    }
    // The house's box of walls (the ground storey's), its front door (the plan's first) and the path from it to the street.
    let (mut x0, mut z0, mut x1, mut z1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for [ax, az, bx, bz] in &plan.floor.walls {
        (x0, z0, x1, z1) = (
            x0.min(*ax).min(*bx),
            z0.min(*az).min(*bz),
            x1.max(*ax).max(*bx),
            z1.max(*az).max(*bz),
        );
    }
    let front = plan
        .floor
        .doors
        .first()
        .filter(|f| f.axis == Ax::X && f.z == z0)
        .ok_or(format!(
            "{}: its first door is its front door, in the wall along the street",
            plan.name
        ))?;
    let roof = match plan.roof {
        Some((style, colour)) => {
            let styles: Vec<String> = c.roof_styles.iter().map(|r| r.id.clone()).collect();
            let colours: Vec<String> = c.roof_colors.iter().map(|r| r.id.clone()).collect();
            Some([index_of(&styles, style)?, index_of(&colours, colour)?])
        }
        None => None,
    };
    let mut home = json!({ "id": 0, "name": plan.name, "x": ox, "z": STREET, "w": w, "d": d, "public": false, "entry": [ox + front.x + 0.5, STREET + 1.0], "house": [ox + x0, STREET + z0, ox + x1, STREET + z1] });
    if let Some(r) = roof {
        home["roof"] = json!(r);
    }
    if plan.upper.is_some() {
        home["storeys"] = json!(2);
    }
    let plots = json!([home, { "id": 1, "name": "next door", "x": ox + w, "z": STREET, "w": NEXT, "d": d, "public": false, "entry": null, "house": null }]);
    let road = json!({ "points": [[-40, STREET / 2.0], [big_w as f64 + 40.0, STREET / 2.0]], "width": STREET, "ends": ["out", "out"] });
    let mut out = json!({
        "width": big_w, "depth": big_d, "objects": placed, "plots": plots, "rooms": rooms, "walls": walls, "openings": openings, "diagonals": diagonals, "fences": [],
        "meta": { "kind": "town", "name": "Sample", "roads": [road], "paths": [{ "x": ox + front.x, "z": STREET, "w": 1, "d": z0 }], "facing": [0, 0], "seed": 1, "gardenFences": true },
        "garages": if plan.garage { json!([{ "plot": 0, "x0": ox + x1 + 2.0, "z0": STREET + z0, "x1": ox + x1 + 6.0, "z1": STREET + z0 + 6.0 }]) } else { json!([]) },
        "porches": if plan.porch { json!([{ "plot": 0, "axis": "h", "x": ox + front.x, "z": STREET + z0, "out": -1 }]) } else { json!([]) },
        "cars": [],
    });
    if plan.upper.is_some() {
        out["storeys"] = json!(2);
        out["storeyDepth"] = json!(sd);
    }
    if !laid.is_empty() {
        out["floors"] = json!(laid);
    }
    world(out)
}

/// A planner with the content's looks, as the renderer gives them.
fn planner_of(c: &Content) -> HousePlanner {
    let mut planner = HousePlanner::new();
    planner.set_looks(HouseLooks {
        coverings: c.wall_coverings.clone(),
        floors: c.floor_coverings.clone(),
        doors: c.door_styles.clone(),
        windows: c.window_styles.clone(),
        roofs: Some(c.roof_styles.clone()),
        roof_colors: Some(c.roof_colors.clone()),
    });
    planner
}

fn street_options<'a>(
    has: &'a dyn Fn(&str) -> bool,
    vary: &'a dyn Fn(&str) -> f64,
    lived: bool,
    ground: bool,
    fence_styles: &'a [client_base::content_types_b::FenceStyleDef],
) -> StreetSource<'a> {
    StreetSource {
        has,
        vary,
        lived,
        look: None,
        ground,
        fence_styles,
    }
}

fn layout_of(w: &WorldStructure) -> StoreyLayout {
    StoreyLayout {
        depth: w.depth,
        storey_depth: w.storey_depth,
        storeys: w.storeys,
        basement: w.basement,
    }
}

fn bool_extra(k: &str) -> (String, Extra) {
    (k.into(), Extra::Bool(true))
}

/// A plan's four samples: the viewed house, the neighbour's silhouette, the street's far house, the town view's box.
fn house_samples(plan: &Plan, c: &Content) -> Result<Vec<Sample>, String> {
    let planner = planner_of(c);
    // The lot's place: the first along x whose look is the plan's (not on the world's edge: a row house's wall stands on its lot's).
    let mut ox = 2.0;
    while !(plan.look)(&house_scheme(ox, STREET)) {
        ox += 1.0;
        if ox > 4000.0 {
            return Err(format!("{}: no lot has its look", plan.name));
        }
    }
    let world = world_of(plan, ox, c)?;
    let (home, next) = (&world.plots[0], &world.plots[1]);
    let count = world.storeys.unwrap_or(1.0) as usize;
    let sd = world.storey_depth.unwrap_or(world.depth);
    let w = world.width;
    let about = format!("{} (lot at x {})", plan.about, num(ox));

    // The viewed house: every storey as the renderer builds it, lifted to its height and back over the ground's rows, its
    // door leaves shut; then the lot's own share of the street, its garage and porch.
    let mut near = vec![];
    for k in 0..count {
        let covered = |x: f64, z: f64| {
            k + 1 < count
                && world
                    .rooms
                    .get(((z + sd) * w + x) as usize)
                    .copied()
                    .unwrap_or(0)
                    != 0
        };
        let view = ViewRect {
            x: home.x,
            z: home.z + k as f64 * sd,
            w: home.w,
            d: home.d,
        };
        let build = StoreyBuild {
            upper: k > 0,
            covered: Some(&covered),
            holes: Some(&[]),
            landings: Some(&[]),
            ..StoreyBuild::default()
        };
        let built = planner
            .build(&world, Some(&view), &build)
            .ok_or(format!("{}: no house on storey {k}", plan.name))?;
        let at = Placed {
            dy: k as f64 * WALL_HEIGHT,
            dz: -(k as f64) * sd,
            ..Placed::default()
        };
        let storey = ("storey".to_string(), Extra::Num(k as f64));
        for part in &built.parts {
            near.push(part_mesh(part, vec![storey.clone()], at));
        }
        // (The TS lists each door leaf's parts in `parts` after the others: here they are the doors'.)
        for door in &built.doors {
            for part in &door.parts {
                near.push(part_mesh(
                    part,
                    vec![storey.clone(), bool_extra("door")],
                    Placed {
                        turn: door.close,
                        pivot: door.pivot,
                        ..at
                    },
                ));
            }
        }
    }
    let (has, vary) = (
        &(|_: &str| true) as &dyn Fn(&str) -> bool,
        &(|_: &str| 0.0) as &dyn Fn(&str) -> f64,
    );
    let opts = street_options(has, vary, false, false, &[]);
    let viewed = plan_street(
        &planner,
        &world,
        Some([home.x, home.z, home.w, home.d]),
        &opts,
    );
    if let Some(lot) = &viewed.lot {
        for part in &lot.silhouettes.parts {
            near.push(part_mesh(
                part,
                vec![("storey".into(), Extra::Num(0.0)), bool_extra("lot")],
                Placed::default(),
            ));
        }
    }
    // From next door: the street's silhouette of it.
    let seen = plan_street(
        &planner,
        &world,
        Some([next.x, next.z, next.w, next.d]),
        &opts,
    );
    let neighbour: Vec<Mesh> = seen
        .silhouettes
        .parts
        .iter()
        .map(|p| part_mesh(p, vec![], Placed::default()))
        .collect();

    // Far off: the street's far house, and the town view's box.
    let garage = world
        .garages
        .as_ref()
        .and_then(|g| g.iter().find(|g| g.plot == home.id));
    let house = home.house.ok_or("a house")?;
    let layout = layout_of(&world);
    let storeys = home.storeys.unwrap_or(1.0);
    let plot = FarPlot {
        x: home.x,
        z: home.z,
        house,
        roof: home.roof,
        storeys: home.storeys,
        cover: Some(planner.exterior_cover(&world.walls, &layout, house, storeys)),
        boxes: Some(planner.storey_boxes(&world.rooms, world.width, &layout, house, storeys)),
        garage: garage.map(|g| GarageSpec {
            x0: g.x0,
            z0: g.z0,
            x1: g.x1,
            z1: g.z1,
            door: None,
        }),
    };
    let mut far = Geo::new();
    planner.far_house(&mut far, &plot);
    let look = planner.far_look(&plot);
    let town = lot_building(
        &TownLotHouse {
            id: home.id,
            chunk: 0.0,
            r#box: look.r#box,
            storeys,
            wall: look.wall,
            roof: look.roof,
            shape: match look.shape {
                client_base::content_types_b::RoofShape::Gable => RoofKind::Gable,
                client_base::content_types_b::RoofShape::Hip => RoofKind::Hip,
                client_base::content_types_b::RoofShape::Flat => RoofKind::Flat,
            },
            parts: look.parts,
            pad: 0.0,
            look: None,
            hours: None,
            flats: false,
        },
        &|_, _| 0.0,
        false,
    );
    let key = format!("house.{}", plan.name);
    let s = |key: String, kind: &'static str, of: Option<String>, meshes: Vec<Mesh>| Sample {
        key,
        kind,
        of,
        about: about.clone(),
        storeys: Some(count as f64),
        meshes,
    };
    Ok(vec![
        // (Each part of the viewed house is a draw of its own: a room's glass, a door's leaf.)
        s(
            key.clone(),
            "house",
            None,
            near.into_iter().filter(|m| !m.indices.is_empty()).collect(),
        ),
        s(
            format!("neighbour.{}", plan.name),
            "neighbour",
            Some(key.clone()),
            merged(neighbour),
        ),
        s(
            format!("far.{}", plan.name),
            "far",
            Some(key.clone()),
            vec![mesh_of(
                "farHouses",
                PLAIN,
                &far,
                vec![],
                false,
                Placed::default(),
            )],
        ),
        s(
            format!("town.{}", plan.name),
            "town",
            Some(key),
            merged(town.iter().flat_map(unit_meshes_of).collect()),
        ),
    ])
}

fn roof_name(r: RoofKind) -> &'static str {
    match r {
        RoofKind::Gable => "gable",
        RoofKind::Hip => "hip",
        RoofKind::Flat => "flat",
        RoofKind::Mansard => "mansard",
        RoofKind::Spire => "spire",
    }
}

/// A building as the town view draws it: the unit walls and its roof's unit mesh, each scaled, turned and put in place as
/// its copy's matrix does, in its copy's colours (a unit mesh's red says wall or roof, its green the tone).
fn unit_meshes_of(b: &TownBuilding) -> Vec<Mesh> {
    let units = unit_meshes();
    let copy = |name: String, unit: &Geo, up: f64, y: f64| -> Mesh {
        let mut geo = Geo::new();
        let (pos, nor, uv, col, idx) = (unit.pos(), unit.nor(), unit.uv(), unit.col(), unit.idx());
        let f = |v: f64| f64::from(v as f32);
        for i in 0..unit.vertex_count() {
            let (x, h, z) = (f(pos[i * 3]), f(pos[i * 3 + 1]), f(pos[i * 3 + 2]));
            // (A normal goes through the matrix's inverse transpose: each axis by the other two's scale.)
            let (nx, ny, nz) = (
                f(nor[i * 3]) / b.w,
                f(nor[i * 3 + 1]) / up,
                f(nor[i * 3 + 2]) / b.d,
            );
            let (wx, wz) = (nx * b.ux - nz * b.uz, nx * b.uz + nz * b.ux);
            let l = {
                let l = wx.hypot(ny).hypot(wz);
                if l == 0.0 { 1.0 } else { l }
            };
            let of = if col[i * 4] > 127 {
                b.wall
            } else {
                b.roof_color
            };
            let tone = f64::from(col[i * 4 + 1]) / 255.0;
            (geo.r, geo.g, geo.b, geo.a) = (
                of[0] * tone,
                of[1] * tone,
                of[2] * tone,
                f64::from(col[i * 4 + 3]) / 255.0,
            );
            geo.point(
                [
                    b.cx + x * b.ux * b.w - z * b.uz * b.d,
                    y + h * up,
                    b.cz + x * b.uz * b.w + z * b.ux * b.d,
                ],
                [wx / l, ny / l, wz / l],
                f(uv[i * 2]),
                f(uv[i * 2 + 1]),
            );
        }
        for t in idx.chunks(3) {
            geo.face(t[0] as usize, t[1] as usize, t[2] as usize);
        }
        mesh_of(&name, PLAIN, &geo, vec![], false, Placed::default())
    };
    let roof = match b.roof {
        RoofKind::Gable => &units.gable,
        RoofKind::Hip => &units.hip,
        RoofKind::Flat => &units.flat,
        RoofKind::Mansard => &units.mansard,
        RoofKind::Spire => &units.spire,
    };
    vec![
        copy("town.walls".into(), &units.walls, b.top - b.base, b.base),
        copy(format!("town.{}", roof_name(b.roof)), roof, b.rise, b.top),
    ]
}

// ---- the lots' buildings closed -------------------------------------------------------------------------

/// A building of each use a lot's look has: its size (m along its ridge and across), its roof, its storeys, its look.
const BUILDINGS: [(BuildingUse, &str, f64, f64, LookRoof, f64, f64); 10] = [
    (
        BuildingUse::Flats,
        "flats",
        16.0,
        11.0,
        LookRoof::Flat,
        3.0,
        2.0,
    ),
    (
        BuildingUse::Shop,
        "shop",
        10.0,
        8.0,
        LookRoof::Flat,
        2.0,
        3.0,
    ),
    (
        BuildingUse::Cafe,
        "cafe",
        12.0,
        9.0,
        LookRoof::Hip,
        2.0,
        4.0,
    ),
    (
        BuildingUse::Restaurant,
        "restaurant",
        14.0,
        10.0,
        LookRoof::Mansard,
        2.0,
        5.0,
    ),
    (
        BuildingUse::Office,
        "office",
        18.0,
        12.0,
        LookRoof::Flat,
        3.0,
        6.0,
    ),
    (
        BuildingUse::School,
        "school",
        24.0,
        12.0,
        LookRoof::Hip,
        2.0,
        7.0,
    ),
    (
        BuildingUse::Church,
        "church",
        18.0,
        10.0,
        LookRoof::Gable,
        3.0,
        8.0,
    ),
    (
        BuildingUse::Hall,
        "hall",
        16.0,
        11.0,
        LookRoof::Mansard,
        2.0,
        9.0,
    ),
    (
        BuildingUse::Workshop,
        "workshop",
        12.0,
        9.0,
        LookRoof::Gable,
        1.0,
        10.0,
    ),
    (
        BuildingUse::Farm,
        "farm",
        13.0,
        9.0,
        LookRoof::Hip,
        2.0,
        11.0,
    ),
];

fn building_samples(b: &(BuildingUse, &str, f64, f64, LookRoof, f64, f64)) -> Vec<Sample> {
    let &(use_, name, w, d, roof, storeys, look) = b;
    // (Its road to the south.)
    let (cx, cz) = (100.0, 50.0);
    let t = lot_look_building(
        [cx - w / 2.0, cz - d / 2.0, cx + w / 2.0, cz + d / 2.0],
        &LotLook {
            use_,
            storeys,
            roof,
            look,
        },
        storeys,
        0.0,
        &|_, _| 0.0,
        None,
        false,
    );
    let dress = dress_building(&t, use_, Some([cx, cz + 30.0]), None, None);
    let roof_name = match roof {
        LookRoof::Gable => "gable",
        LookRoof::Hip => "hip",
        LookRoof::Flat => "flat",
        LookRoof::Mansard => "mansard",
    };
    let about = format!(
        "a {name}, {} m by {} m, {} storey{} under a {roof_name} roof, look {}",
        num(w),
        num(d),
        num(storeys),
        if storeys == 1.0 { "" } else { "s" },
        num(look)
    );
    let mut near: Vec<Mesh> = dress
        .parts
        .iter()
        .map(|p| part_mesh(p, vec![], Placed::default()))
        .collect();
    near.extend(dress.panes.iter().enumerate().map(|(k, g)| {
        mesh_of(
            "buildingPanes",
            hm::GLASS,
            g,
            vec![("set".into(), Extra::Num(k as f64))],
            false,
            Placed::default(),
        )
    }));
    let key = format!("building.{name}");
    let far: Vec<TownBuilding> = if t.church {
        vec![t.clone(), tower_of(&t)]
    } else {
        vec![t.clone()]
    };
    vec![
        Sample {
            key: key.clone(),
            kind: "building",
            of: None,
            about: about.clone(),
            storeys: Some(storeys),
            meshes: merged(near),
        },
        Sample {
            key: format!("buildingFar.{name}"),
            kind: "buildingFar",
            of: Some(key),
            about,
            storeys: Some(storeys),
            meshes: merged(far.iter().flat_map(unit_meshes_of).collect()),
        },
    ]
}

// ---- a street -------------------------------------------------------------------------------------------

/// A fence of `style` round the rectangle (x0, z0)..(x1, z1), a gate in the middle of its -z side.
fn fence_round(x0: f64, z0: f64, x1: f64, z1: f64, style: usize) -> Vec<Value> {
    let mut out = vec![];
    let gate = ((x0 + x1) / 2.0).floor();
    let mut x = x0;
    while x < x1 {
        out.push(json!({ "axis": "h", "x": x, "z": z0, "kind": if x == gate { "gate" } else { "fence" }, "style": style }));
        out.push(json!({ "axis": "h", "x": x, "z": z1, "kind": "fence", "style": style }));
        x += 1.0;
    }
    let mut z = z0;
    while z < z1 {
        out.push(json!({ "axis": "v", "x": x0, "z": z, "kind": "fence", "style": style }));
        out.push(json!({ "axis": "v", "x": x1, "z": z, "kind": "fence", "style": style }));
        z += 1.0;
    }
    out
}

/// A made-up block: a street along x crossed by another (four arms: lit), a lane off it that bends and ends in a turning
/// circle, a country road off the cross street over a bridge; lots along the street, a box house on each, each garden in
/// another fence style, a car parked on each.
fn street_world(c: &Content) -> Result<WorldStructure, String> {
    let (w, d) = (240usize, 200usize);
    let line = |x0: f64, z0: f64, x1: f64, z1: f64, n: usize| -> Vec<[f64; 2]> {
        (0..=n)
            .map(|i| {
                [
                    x0 + ((x1 - x0) * i as f64) / n as f64,
                    z0 + ((z1 - z0) * i as f64) / n as f64,
                ]
            })
            .collect()
    };
    let pi = std::f64::consts::PI;
    let mut bend = line(60.0, 105.0, 60.0, 150.0, 9);
    bend.extend((0..8).map(|i| {
        [
            60.0 + 20.0 * (1.0 - pmath::cos(((i + 1) as f64 * pi) / 16.0)),
            150.0 + 20.0 * pmath::sin(((i + 1) as f64 * pi) / 16.0),
        ]
    }));
    bend.extend(line(80.0, 170.0, 120.0, 170.0, 8).into_iter().skip(1));
    let roads = json!([
        { "points": line(0.0, 100.0, w as f64, 100.0, 24), "width": 10, "ends": ["out", "out"], "name": "High Street" },
        { "points": line(160.0, 0.0, 160.0, d as f64, 20), "width": 10, "ends": ["out", "out"], "name": "Cross Street" },
        { "points": bend, "width": 8, "ends": ["join", "dead"], "kind": "lane", "name": "Bend Lane" },
        { "points": line(165.0, 40.0, 240.0, 40.0, 15), "width": 7, "ends": ["join", "out"], "kind": "country", "bridge": [30, 60] },
    ]);
    let (mut walls, mut openings, mut plots, mut paths, mut fences, mut porches, mut cars) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut rooms = vec![0usize; w * d];
    for i in 0..c.fence_styles.len() {
        // Lots 22 m wide north of the street (z 73..95), the house's front door in its +z wall.
        let (x, z, lw, ld) = (8 + i * 24, 73usize, 22usize, 22usize);
        let (x0, z0, x1, z1) = (x + 5, z + 5, x + 15, z + 13);
        for u in x0..x1 {
            walls.push(json!({ "axis": "h", "x": u, "z": z0 }));
            walls.push(json!({ "axis": "h", "x": u, "z": z1 }));
        }
        for u in z0..z1 {
            walls.push(json!({ "axis": "v", "x": x0, "z": u }));
            walls.push(json!({ "axis": "v", "x": x1, "z": u }));
        }
        for u in z0..z1 {
            for t in x0..x1 {
                rooms[u * w + t] = i + 1;
            }
        }
        openings.push(json!({ "axis": "h", "x": x0 + 4, "z": z1, "kind": "door" }));
        openings.push(json!({ "axis": "h", "x": x0 + 1, "z": z1, "kind": "window" }));
        openings.push(json!({ "axis": "h", "x": x0 + 7, "z": z1, "kind": "window" }));
        openings.push(json!({ "axis": "v", "x": x0, "z": z0 + 3, "kind": "window" }));
        let mut p = json!({ "id": i, "name": i.to_string(), "x": x, "z": z, "w": lw, "d": ld, "public": false, "entry": [x0 as f64 + 4.5, (z + ld - 1) as f64], "house": [x0, z0, x1, z1] });
        if i % 2 == 1 {
            p["storeys"] = json!(2);
        }
        plots.push(p);
        paths.push(json!({ "x": x0 + 4, "z": z1, "w": 1, "d": z + ld - z1 }));
        fences.extend(fence_round(
            (x + 1) as f64,
            (z + 1) as f64,
            (x + lw - 1) as f64,
            (z + ld - 1) as f64,
            i,
        ));
        porches.push(json!({ "plot": i, "axis": "h", "x": x0 + 4, "z": z1, "out": 1 }));
        cars.push(json!({ "plot": i, "x": x as f64 + 18.5, "z": (z + 16) as f64, "yaw": 0, "body": i % CARS.len(), "paint": i % CAR_PAINT.len() }));
    }
    let facing: Vec<u8> = plots.iter().map(|_| 2).collect();
    let mut world = world(json!({
        "width": w, "depth": d, "plots": plots, "rooms": rooms, "walls": walls, "openings": openings, "fences": fences,
        "meta": { "kind": "town", "name": "Sample", "roads": roads, "paths": paths, "facing": facing, "seed": 1, "gardenFences": true },
        "porches": porches, "cars": cars,
    }))?;
    let roads = world
        .meta
        .as_ref()
        .and_then(|m| m.roads.clone())
        .ok_or("roads")?;
    world.junctions = Some(derive_junctions(&roads));
    Ok(world)
}

/// The street's block as the game draws it with no lot in view: every chunk's share, each layer as one mesh.
fn street_sample(c: &Content) -> Result<Sample, String> {
    let world = street_world(c)?;
    let planner = planner_of(c);
    let (has, vary) = (
        &(|_: &str| true) as &dyn Fn(&str) -> bool,
        &(|_: &str| 0.0) as &dyn Fn(&str) -> f64,
    );
    let opts = street_options(has, vary, true, true, &c.fence_styles);
    let base = StreetBase::new(&world);
    let mut street = TownStreet::new(&planner, &world, &base, &opts, Mode::Game, None);
    let mut meshes = vec![];
    let none = Placed::default();
    for id in street.chunk_ids() {
        let ch = street.chunk(id, NO_FOCUS);
        for part in &ch.silhouettes.parts {
            meshes.push(part_mesh(part, vec![], none));
        }
        for (_, panes) in &ch.silhouettes.homes {
            meshes.push(mesh_of(
                "silhouetteWindowsLit",
                hm::GLASS,
                panes,
                vec![],
                false,
                none,
            ));
        }
        meshes.push(mesh_of(
            "sidewalks",
            "material.sidewalk",
            &ch.walk,
            vec![],
            false,
            none,
        ));
        meshes.push(mesh_of("props", PLAIN, &ch.props, vec![], false, none));
        meshes.push(mesh_of("glow", GLOW, &ch.glow, vec![], false, none));
        meshes.push(mesh_of("lightPools", POOLS, &ch.pools, vec![], false, none));
        meshes.push(mesh_of(
            "contactShadows",
            SHADOW,
            &ch.shadows,
            vec![],
            false,
            none,
        ));
        for g in &ch.ground {
            meshes.push(mesh_of(
                &g.name,
                if g.paint { PAINT } else { &g.material },
                &g.geo,
                if g.toned {
                    vec![bool_extra("toned")]
                } else {
                    vec![]
                },
                false,
                none,
            ));
        }
    }
    Ok(Sample { key: "street.block".into(), kind: "street", of: None, about: "two streets crossing, a lane that bends to a dead end, a country road over a bridge, six lots with a house, a fenced garden and a parked car each".into(), storeys: None, meshes: merged(meshes) })
}

/// A fence style round a garden 6 m by 4 m, with its gate.
fn fence_sample(c: &Content, style: usize) -> Result<Option<Sample>, String> {
    let def = &c.fence_styles[style];
    // (A hedge is the hedge model's copies, not built here; its gate is a wooden one.)
    let mut p = Painter::new(Geo::new());
    let edges: Vec<FenceEdge> = fence_round(2.0, 2.0, 8.0, 6.0, style)
        .into_iter()
        .map(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut hedges = vec![];
    write_fences(
        &mut p,
        &edges,
        &c.fence_styles,
        FenceOut {
            gates: None,
            hedges: Some(&mut hedges),
            ..Default::default()
        },
    );
    if p.geo.empty() {
        if format!("{:?}", def.kind) == "Hedge" {
            return Ok(None);
        }
        return Err(format!("fence style {} draws nothing", def.id));
    }
    Ok(Some(Sample {
        key: format!("fence.{}", def.id),
        kind: "fence",
        of: None,
        about: format!("{}: round 6 m by 4 m, a gate in it", def.label),
        storeys: None,
        meshes: vec![mesh_of(
            "fences",
            PLAIN,
            &p.geo,
            vec![],
            false,
            Placed::default(),
        )],
    }))
}

/// A car body parked, in the street's paint: the family cars used, the others' ages by turns (used, new, old).
fn car_sample(body: usize) -> Sample {
    let mut p = Painter::new(Geo::new());
    let age = if body < 4 { 1 } else { (body % 3) as u8 };
    paint_car(
        p.at(0.0, 0.0, 0.0, 0.0),
        &CARS[body],
        CAR_PAINT[body],
        false,
        true,
        age,
    );
    let name = CARS[body].id;
    Sample {
        key: format!("car.{name}"),
        kind: "car",
        of: None,
        about: format!(
            "the {name} parked, paint {}, {}",
            CAR_PAINT[body],
            ["old", "used", "new"][age as usize]
        ),
        storeys: None,
        meshes: vec![mesh_of(
            "car",
            PLAIN,
            &p.geo,
            vec![],
            false,
            Placed::default(),
        )],
    }
}

/// Every sample, in the order it is dumped.
pub fn samples() -> Result<Vec<Sample>, String> {
    let c = content();
    let mut out = vec![];
    for plan in plans()? {
        out.extend(house_samples(&plan, c)?);
    }
    for b in &BUILDINGS {
        out.extend(building_samples(b));
    }
    out.push(street_sample(c)?);
    for i in 0..c.fence_styles.len() {
        out.extend(fence_sample(c, i)?);
    }
    for i in 0..CARS.len() {
        out.push(car_sample(i));
    }
    Ok(out)
}

/// What the gate reads beside the meshes (`built.json`): the samples, and the two measures of the cutaway it applies.
pub fn index(list: &[Sample]) -> String {
    let rows: Vec<String> = list
        .iter()
        .map(|s| {
            let mut f = vec![
                format!("      \"key\": {}", quote(&s.key)),
                format!("      \"kind\": {}", quote(s.kind)),
            ];
            if let Some(of) = &s.of {
                f.push(format!("      \"of\": {}", quote(of)));
            }
            if let Some(n) = s.storeys.filter(|n| *n != 0.0) {
                f.push(format!("      \"storeys\": {}", num(n)));
            }
            f.push(format!("      \"about\": {}", quote(&s.about)));
            format!("    {{\n{}\n    }}", f.join(",\n"))
        })
        .collect();
    format!(
        "{{\n  \"about\": {},\n  \"storey\": {},\n  \"stub\": {},\n  \"samples\": [\n{}\n  ]\n}}\n",
        quote(
            "The built world's samples (cargo built-dump): metres, y up, the game's z mirrored as PlayCanvas draws it."
        ),
        num(WALL_HEIGHT),
        num(WALL_STUB),
        rows.join(",\n")
    )
}

pub fn main_with(args: &[String]) -> i32 {
    let Some(out) = args.first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    match dump(Path::new(out)) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("built-dump: {e}");
            1
        }
    }
}

fn dump(out: &Path) -> Result<String, String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    // (A sample gone from the set leaves no file behind for the gate to find.)
    for e in std::fs::read_dir(out).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".glb") || name == "built.json" {
            std::fs::remove_file(e.path()).map_err(|e| e.to_string())?;
        }
    }
    let list = samples()?;
    let (mut triangles, mut bytes) = (0usize, 0usize);
    for s in &list {
        if !s.meshes.iter().any(|m| !m.indices.is_empty()) {
            return Err(format!("{} draws nothing", s.key));
        }
        let glb = glb_of(&s.meshes);
        std::fs::write(out.join(format!("{}.glb", s.key)), &glb).map_err(|e| e.to_string())?;
        bytes += glb.len();
        triangles += s.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
    }
    std::fs::write(out.join("built.json"), index(&list)).map_err(|e| e.to_string())?;
    Ok(format!(
        "{} samples, {triangles} triangles, {} MB -> {}",
        list.len(),
        crate::worldsample::fixed(bytes as f64 / 1e6, 1),
        out.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glb_has_its_header_length_and_its_nodes() {
        let m = Mesh {
            name: "tri".into(),
            material: PLAIN.into(),
            positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            normals: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            uvs: vec![0.0; 6],
            colors: vec![255; 12],
            cut: Some(vec![0; 12]),
            indices: vec![0, 1, 2],
            extras: vec![("roof".into(), Extra::Bool(true))],
        };
        let glb = glb_of(&[
            m.clone(),
            Mesh {
                indices: vec![],
                ..m
            },
        ]);
        assert_eq!(&glb[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
            glb.len()
        );
        let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: Value = serde_json::from_slice(&glb[20..20 + n]).unwrap();
        assert_eq!(json["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(json["nodes"][0]["extras"]["roof"], true);
        assert_eq!(json["meshes"][0]["primitives"][0]["attributes"]["_CUT"], 4);
    }
}
