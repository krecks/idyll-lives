//! `HousePlanner::build`: the viewed lot's house on one storey.

use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2 as SQRT1_2, PI};

use client_base::content_types_b::{DoorLeaf, RoofShape};
use client_base::lens::WALL_HEIGHT;
use client_base::noise::{hash, smoothstep, value_noise};
use client_base::pmath;
use client_base::protocol_build::{
    Axis, DiagDir, DiagonalWall, DoorOrWindow, OpeningKind, WallEdge,
};
use client_base::protocol_town::RoadPlan;
use client_base::protocol_world::WorldStructure;
use client_base::render_types::ViewRect;
use client_base::storeys::{storey_of_row, storey_row};
use client_worldgen::roads::road_index;

use super::boards::{
    CHAMFER, Lay, board, cut_board, eased_board, eased_outline_top, eased_top, glazing_bar, lay_on,
    muntins,
};
use super::roof::{Gutters, add_roof_area, add_roof_shaped, indoor_areas, indoor_rects};
use super::slanted::{
    P2, WallFrame, add_hip_polygon, area, convex_hull, diagonal_ends, half_at, half_centroid,
    half_triangle, post_outline,
};
use super::*;
use crate::geometry::{Cut, EASE, Geo, LOOK, V3};

mod diag_walls;
mod diagonal;
mod door_leaf;
mod doorways;
mod edges;
mod faces;
mod lookups;
mod posts;
mod stages;
mod walls;
mod windows;

use door_leaf::{Hung, leaf, slant_clear, turn_about, turn_y};
use edges::{EdgeKind, Edges, kind_of};
use stages::{LooseParts, Rooms, gather_edges, plan};
use walls::{toned_face, wall_tone};

/// A wall's look as the structure sends it (absent fields: the default).
#[derive(Clone, Copy, Debug, Default)]
struct Look {
    faces: Option<[f64; 2]>,
    form: Option<f64>,
    style: Option<f64>,
    sill: Option<f64>,
    head: Option<f64>,
}

/// Doors or windows side by side in a wall that make one: where the run begins, its edges, this edge's place in it.
#[derive(Clone, Copy, Debug)]
struct Run {
    start: f64,
    len: f64,
    index: f64,
}

/// Something a door leaf keeps clear of: a segment on the ground, `r` its half thickness.
#[derive(Clone, Copy)]
struct Obstacle {
    ends: [P2; 2],
    r: f64,
}

/// What a doorway needs to know of its leaf, before its meshes exist.
struct SwingSpec {
    hinge: [f64; 2],
    centre: [f64; 2],
    axis: DoorAxis,
    close: f64,
    opens: f64,
    front: bool,
    room: f64,
    slide: Option<[f64; 2]>,
}

struct Swinging {
    spec: SwingSpec,
    trim: Geo,
    wood: Geo,
    glass: Geo,
}

/// Where a wall face's cladding goes: the house's exterior, or a covering's bucket.
#[derive(Clone, Copy, PartialEq)]
enum Bucket {
    Ext,
    Covered(usize),
}

/// How far a leaf by its hinge `slant_clear` leaves out (m).
const SLANT_SKIP: f64 = 0.2;
/// Least a double door's leaf by a diagonal opens before it tries its other jamb; one that can't, nor slide, isn't drawn.
const MIN_SWING: f64 = 10.0 / 90.0;
const WOOD: usize = 4;
/// A shrub's or a tree's turn: 6.28, not τ (the recorded houses turn by it).
#[allow(clippy::approx_constant)]
const TURN: f64 = 6.28;

type BoxFn<'a> = &'a dyn Fn(&mut Geo, f64, f64, f64, f64, f64, f64, bool);

/// How a door leaf is laid: `bx` draws a box in leaf space (`s` across its thickness, `y` up, `l` from the hinge
/// outwards), `at` a point, `pane` a glass pane through it.
struct Put<'a> {
    bx: BoxFn<'a>,
    at: &'a dyn Fn(f64, f64, f64) -> V3,
    pane: &'a dyn Fn(&mut Geo, f64, f64, f64, f64),
}

/// The house's (and the street's houses') geometry, engine-neutral.
#[derive(Default)]
pub struct HousePlanner {
    pub(super) looks: HouseLooks,
}

/// The town's roads: the meta's, or older towns' straight streets along x.
fn town_roads(world: &WorldStructure) -> Vec<RoadPlan> {
    let Some(meta) = &world.meta else {
        return Vec::new();
    };
    if let Some(roads) = &meta.roads {
        return roads.clone();
    }
    meta.streets
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|s| s.w >= s.d)
        .filter_map(|s| serde_json::from_value(serde_json::json!({ "points": [[s.x, s.z + s.d / 2.0], [s.x + s.w, s.z + s.d / 2.0]], "width": s.d, "ends": ["out", "out"] })).ok())
        .collect()
}

/// A preview's faces or tiles in one part, coloured `color`, in surface `key`.
fn laid(
    name: &str,
    parts: &[&Geo],
    color: &str,
    key: &str,
    cut: bool,
    pattern: Option<SurfacePattern>,
) -> Option<HousePart> {
    let mut geo = Geo::new();
    geo.color(color, 1.0);
    for p in parts {
        geo.append(p);
    }
    if geo.empty() {
        return None;
    }
    Some(HousePart {
        geo,
        name: name.into(),
        surface: HouseSurface::of(key, pattern),
        cut,
        cast: false,
        roof: false,
        shadow_only: false,
        glass: false,
    })
}

/// The context of one `build`: the world, its lookups and the meshes being written.
struct Build<'w> {
    planner: &'w HousePlanner,
    world: &'w WorldStructure,
    view: Option<&'w ViewRect>,
    plinth: f64,
    w: f64,
    d: f64,
    diag_at: HashMap<i64, &'w DiagonalWall>,
    standing_at: Option<HashMap<i64, &'w DiagonalWall>>,
    edges: Edges,
    own: Option<Edges>,
    looks: HashMap<(u8, i64, i64), Look>,
    kinds: HashMap<i64, RoomKind>,
    scheme: Scheme,
    ext: Geo,
    int: Geo,
    wainscot: Geo,
    stone: Geo,
    trim: Geo,
    ao: Geo,
    covered: Vec<Geo>,
    glass_by_room: Ordered<i64, Geo>,
    swinging: Vec<Swinging>,
    faces: Ordered<String, Geo>,
    floors: Ordered<String, Geo>,
    flips: HashMap<(u8, i64, i64), bool>,
}

/// An edge as a map key (`Axis` has no `Hash`).
pub(super) fn key3(axis: Axis, x: f64, z: f64) -> (u8, i64, i64) {
    (axis as u8, x as i64, z as i64)
}

fn n2s(v: f64) -> String {
    client_base::js::number_to_string(v)
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::H => "h",
        Axis::V => "v",
    }
}

fn diag_name(a: DiagDir) -> &'static str {
    match a {
        DiagDir::Dp => "dp",
        DiagDir::Dn => "dn",
    }
}

impl<'w> Build<'w> {}

/// The recorded surface `key` of `map`, cut as `cut` (kind, masks).
fn recorded(map: &mut Ordered<String, Geo>, key: String, cut: (u32, u32, u32)) -> &mut Geo {
    let g = map.entry(key, Geo::new);
    g.cutting(cut.0, cut.1, cut.2);
    g
}

/// The tile in front of door edge (axis, x, z) on the side `into`.
fn tile_in_front(axis: Axis, x: f64, z: f64, into: f64) -> (f64, f64) {
    if axis == Axis::H {
        (x, if into > 0.0 { z } else { z - 1.0 })
    } else {
        (if into > 0.0 { x } else { x - 1.0 }, z)
    }
}

impl HousePlanner {
    pub fn new() -> HousePlanner {
        HousePlanner::default()
    }

    /// The content's wall coverings, door, window and roof styles (structures refer to them by index).
    pub fn set_looks(&mut self, looks: HouseLooks) {
        self.looks = looks;
    }

    /// A house's scheme with the roof the player chose (if any) for its colour, shape and pitch.
    pub fn scheme_with(&self, scheme: Scheme, roof: Option<[f64; 2]>) -> Scheme {
        let style = roof.and_then(|r| self.looks.roofs.as_ref()?.get(r[0] as usize));
        let colour = roof
            .and_then(|r| self.looks.roof_colors.as_ref()?.get(r[1] as usize))
            .map(|c| c.color.clone());
        let shape = style.map_or(
            if scheme.hip {
                RoofShape::Hip
            } else {
                RoofShape::Gable
            },
            |s| s.shape,
        );
        let pitch = if shape == RoofShape::Flat {
            FLAT_PITCH
        } else {
            match style.and_then(|s| s.pitch) {
                Some(p) => tan_deg(p),
                None => pitch(),
            }
        };
        Scheme {
            roof: colour.unwrap_or(scheme.roof.clone()),
            hip: shape == RoofShape::Hip,
            shape,
            pitch,
            ..scheme
        }
    }

    fn window_spec(&self, style: Option<f64>) -> WindowSpec {
        self.looks
            .windows
            .get(style.unwrap_or(0.0) as usize)
            .map_or_else(WindowSpec::classic, WindowSpec::of)
    }

    /// Build mode's Paint tool: wall faces as wall covering `cover` (1-based) would dress them. None when nothing shows.
    pub fn cover_preview(&self, parts: &[&Geo], cover: f64) -> Option<HousePart> {
        let def = self.looks.coverings.get((cover - 1.0) as usize)?;
        laid(
            "preview-cover",
            parts,
            &def.color,
            finish_material(def.finish),
            true,
            finish_pattern(finish_name(def.finish)),
        )
    }

    /// Build mode's Floor tool: floor tiles laid with floor covering `floor` (1-based).
    pub fn floor_preview(&self, parts: &[&Geo], floor: f64) -> Option<HousePart> {
        let def = self.looks.floors.get((floor - 1.0) as usize)?;
        laid(
            "preview-floor-laid",
            parts,
            &def.color,
            &floor_material(&def.finish)?,
            false,
            finish_pattern(&def.finish),
        )
    }

    /// The viewed lot's house on one storey (`view`: the lot's tiles on that storey's rows; None: the whole world).
    pub fn build(
        &self,
        world: &WorldStructure,
        view: Option<&ViewRect>,
        storey: &StoreyBuild,
    ) -> Option<HousePlan> {
        let plinth = if storey.basement {
            WALL_HEIGHT
        } else if storey.upper {
            0.0
        } else {
            PLINTH
        };
        let (w, d) = (world.width, world.depth);
        let mut diag_at = HashMap::new();
        for g in world.diagonals.as_deref().unwrap_or(&[]) {
            diag_at.insert((g.z * w + g.x) as i64, g);
        }
        let standing_at = storey.standing.map(|s| {
            s.diagonals
                .iter()
                .map(|g| ((g.z * w + g.x) as i64, g))
                .collect::<HashMap<_, _>>()
        });
        let (edges, own, looks) = gather_edges(world, view, storey, w);
        let Rooms {
            occupied,
            kinds,
            room_tiles,
            extent,
            layout,
            scheme,
        } = self.rooms(world, view, &diag_at, &standing_at);
        let mut ext = Geo::new();
        ext.color(&scheme.wall, 1.0);
        let mut trim = Geo::new();
        trim.color(TRIM, 1.0);
        let mut ao = Geo::new();
        ao.color("#000000", 1.0);
        let mut b = Build {
            planner: self,
            world,
            view,
            plinth,
            w,
            d,
            diag_at,
            standing_at,
            edges,
            own,
            looks,
            kinds,
            scheme: scheme.clone(),
            ext,
            int: Geo::new(),
            wainscot: Geo::new(),
            stone: Geo::new(),
            trim,
            ao,
            covered: (0..FINISHES.len()).map(|_| Geo::new()).collect(),
            glass_by_room: Ordered::default(),
            swinging: Vec::new(),
            faces: Ordered::default(),
            floors: Ordered::default(),
            flips: HashMap::new(),
        };
        let preview = storey.preview;
        let bounds = view.cloned().unwrap_or(ViewRect {
            x: 0.0,
            z: 0.0,
            w,
            d,
        });
        b.walls(&bounds, preview);
        let finish = b.lay_floors(&bounds, storey, preview);
        let railings = b.railings(storey);
        let (roof, roof_trim, gables) = b.roofs(storey, &layout, extent, preview);
        let lid = b.ceiling_shadow(extent, preview);
        let (shrubs, trees) = b.garden(&occupied, storey, extent, preview);
        let loose = LooseParts {
            finish,
            railings,
            roof,
            roof_trim,
            gables,
            lid,
        };
        Some(plan(b, loose, room_tiles, shrubs, trees, preview))
    }
}

impl Build<'_> {}
