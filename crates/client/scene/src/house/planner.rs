//! `HousePlanner::build`: the viewed lot's house on one storey.

use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2 as SQRT1_2, PI};

use client_base::content_types_b::{DoorLeaf, RoofShape};
use client_base::lens::WALL_HEIGHT;
use client_base::noise::{hash, smoothstep, value_noise};
use client_base::pmath;
use client_base::protocol_build::{
    Axis, DiagonalAxis, DiagonalWall, DoorOrWindow, OpeningKind, WallEdge,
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

mod diagonal;
mod stages;

use stages::{LooseParts, Rooms, gather_edges, plan};

/// What stands on a grid edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeKind {
    Wall,
    Door,
    Window,
}

fn kind_of(k: DoorOrWindow) -> EdgeKind {
    match k {
        DoorOrWindow::Door => EdgeKind::Door,
        DoorOrWindow::Window => EdgeKind::Window,
    }
}

/// Wall edges of the lot: `h` edges run along x at a grid line z, `v` edges along z (in the order first set).
struct Edges {
    stride: i64,
    h: Ordered<i64, (f64, f64, EdgeKind)>,
    v: Ordered<i64, (f64, f64, EdgeKind)>,
}

impl Edges {
    fn new(stride: f64) -> Edges {
        Edges {
            stride: stride as i64,
            h: Ordered::default(),
            v: Ordered::default(),
        }
    }
    fn key(&self, x: f64, z: f64) -> i64 {
        (z as i64 + 2) * self.stride + x as i64 + 2
    }
    fn set(&mut self, axis: Axis, x: f64, z: f64, kind: EdgeKind) {
        let k = self.key(x, z);
        match axis {
            Axis::H => self.h.set(k, (x, z, kind)),
            Axis::V => self.v.set(k, (x, z, kind)),
        }
    }
    fn get(&self, axis: Axis, x: f64, z: f64) -> Option<EdgeKind> {
        let k = self.key(x, z);
        match axis {
            Axis::H => self.h.get(&k),
            Axis::V => self.v.get(&k),
        }
        .map(|e| e.2)
    }
    fn all(&self, axis: Axis) -> Vec<(f64, f64, EdgeKind)> {
        match axis {
            Axis::H => &self.h,
            Axis::V => &self.v,
        }
        .items
        .iter()
        .map(|(_, e)| *e)
        .collect()
    }
}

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

/// Point `p` (x, z) turned about y by `turn` radians about `pivot`.
fn turn_y(p: P2, pivot: P2, turn: f64) -> P2 {
    let (c, s) = (pmath::cos(turn), pmath::sin(turn));
    let (dx, dz) = (p[0] - pivot[0], p[1] - pivot[1]);
    [pivot[0] + dx * c + dz * s, pivot[1] + dz * c - dx * s]
}

/// The point a turn about y carries `from` to `to` about.
fn turn_about(from: P2, to: P2, turn: f64) -> P2 {
    let (c, s) = (pmath::cos(turn), pmath::sin(turn));
    let [rx, rz] = turn_y(from, [0.0, 0.0], turn);
    let (bx, bz) = (to[0] - rx, to[1] - rz);
    let a = 1.0 - c;
    let det = a * a + s * s;
    [(a * bx + s * bz) / det, (a * bz - s * bx) / det]
}

fn point_gap(p: P2, a: P2, b: P2) -> f64 {
    let (wx, wz) = (b[0] - a[0], b[1] - a[1]);
    let t = 0f64.max(1f64.min(((p[0] - a[0]) * wx + (p[1] - a[1]) * wz) / (wx * wx + wz * wz)));
    pmath::hypot(p[0] - a[0] - t * wx, p[1] - a[1] - t * wz)
}

fn segment_gap(a: P2, b: P2, c: P2, d: P2) -> f64 {
    let side = |o: P2, p: P2, q: P2| (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0]);
    if side(c, d, a) * side(c, d, b) < 0.0 && side(a, b, c) * side(a, b, d) < 0.0 {
        return 0.0;
    }
    point_gap(a, c, d)
        .min(point_gap(b, c, d))
        .min(point_gap(c, a, b))
        .min(point_gap(d, a, b))
}

/// How far a door leaf can swing open (a fraction of its quarter turn) and keep clear of `obstacles`.
fn slant_clear(leaf: [P2; 2], knob: P2, pivot: P2, close: f64, obstacles: &[Obstacle]) -> f64 {
    let mut open = 0.0;
    for deg in 0..=90 {
        let deg = deg as f64;
        let turn = close * (1.0 - deg / 90.0);
        let (a, b, k) = (
            turn_y(leaf[0], pivot, turn),
            turn_y(leaf[1], pivot, turn),
            turn_y(knob, pivot, turn),
        );
        for o in obstacles {
            let reach = o.r + LEAF_T / 2.0 + 0.01;
            if segment_gap(a, b, o.ends[0], o.ends[1]) < reach
                || point_gap(k, o.ends[0], o.ends[1]) < reach + 0.035
            {
                return open / 90.0;
            }
        }
        open = deg;
    }
    1.0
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

/// An indoor wall face's tone at height `y`, `corner` m from the room's nearest corner, at (`wx`, `wz`).
fn wall_tone(y: f64, corner: f64, wx: f64, wz: f64) -> V3 {
    let l = &*HOUSE_LOOK;
    let foot = 1.0 - smoothstep(0.0, l.wall_foot_reach, y);
    let into = 1.0 - smoothstep(0.0, l.wall_corner_reach, corner);
    let vary =
        (value_noise(wx / 2.3 + y / 1.9, wz / 2.3 - y / 1.9, 613.0, 0.0) - 0.5) * 2.0 * l.wall_vary;
    tone_tint(
        (1.0 - l.wall_foot * foot) * (1.0 - l.wall_corner * into) * (1.0 - l.wall_vary + vary),
        0.0,
    )
}

/// A wall face `a0`..`a1` along, `y0`..`y1` high, toned by `tone` at its vertices (rows up the wall, two columns where
/// a corner is near); `cut`: its ends cut across at 45° (an eased outside corner).
fn toned_face(
    g: &mut Geo,
    p: &dyn Fn(f64, f64) -> V3,
    a0: f64,
    a1: f64,
    y0: f64,
    y1: f64,
    n: V3,
    tone: &dyn Fn(f64, f64) -> V3,
    split: bool,
    uv: Option<&dyn Fn(V3) -> [f64; 2]>,
    cut: [f64; 2],
) {
    let mut ys = vec![y0];
    ys.extend(
        [WALL_STUB, 0.8, 1.4]
            .into_iter()
            .filter(|y| *y > y0 + 0.01 && *y < y1 - 0.01),
    );
    ys.push(y1);
    let [c0, c1] = cut;
    let r#as = if split && a1 - a0 > 0.3 {
        vec![a0 + c0, (a0 + a1) / 2.0, a1 - c1]
    } else {
        vec![a0 + c0, a1 - c1]
    };
    let o = p(0.0, 0.0);
    let unit = p(1.0, 0.0);
    let along = [unit[0] - o[0], unit[1] - o[1], unit[2] - o[2]];
    let uvs = |pts: &[V3]| uv.map(|f| pts.iter().map(|q| f(*q)).collect::<Vec<_>>());
    for j in 0..ys.len() - 1 {
        for i in 0..r#as.len() - 1 {
            let c = [
                (r#as[i], ys[j]),
                (r#as[i + 1], ys[j]),
                (r#as[i + 1], ys[j + 1]),
                (r#as[i], ys[j + 1]),
            ];
            let pts: Vec<V3> = c.iter().map(|(a, y)| p(*a, *y)).collect();
            let tints: Vec<V3> = c.iter().map(|(a, y)| tone(*a, *y)).collect();
            g.poly(&pts, n, uvs(&pts).as_deref(), None, Some(&tints));
        }
        for (k, end, s) in [(c0, a0, 1.0), (c1, a1, -1.0)] {
            if k == 0.0 {
                continue;
            }
            let mid = |y: f64| -> V3 {
                let q = p(end + (s * k) / 2.0, y);
                [q[0] - (n[0] * k) / 2.0, q[1], q[2] - (n[2] * k) / 2.0]
            };
            let pts = [
                p(end + s * k, ys[j]),
                mid(ys[j]),
                mid(ys[j + 1]),
                p(end + s * k, ys[j + 1]),
            ];
            let m = [
                (n[0] - s * along[0]) * SQRT1_2,
                0.0,
                (n[2] - s * along[2]) * SQRT1_2,
            ];
            let tints: Vec<V3> = [ys[j], ys[j], ys[j + 1], ys[j + 1]]
                .iter()
                .map(|y| tone(end, *y))
                .collect();
            g.poly(&pts, m, uvs(&pts).as_deref(), None, Some(&tints));
        }
    }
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

fn diag_name(a: DiagonalAxis) -> &'static str {
    match a {
        DiagonalAxis::Dp => "dp",
        DiagonalAxis::Dn => "dn",
    }
}

impl<'w> Build<'w> {
    fn room(&self, x: f64, z: f64) -> f64 {
        if x >= 0.0 && z >= 0.0 && x < self.w && z < self.d {
            self.world
                .rooms
                .get((z * self.w + x) as usize)
                .copied()
                .unwrap_or(0) as f64
        } else {
            0.0
        }
    }
    fn in_view(&self, x: f64, z: f64) -> bool {
        self.view
            .is_none_or(|v| x >= v.x && z >= v.z && x < v.x + v.w && z < v.z + v.d)
    }
    fn diagonal(&self, x: f64, z: f64) -> Option<&'w DiagonalWall> {
        if !(x >= 0.0 && z >= 0.0 && x < self.w && z < self.d) {
            return None;
        }
        let k = (z * self.w + x) as i64;
        self.diag_at
            .get(&k)
            .copied()
            .or_else(|| self.standing_at.as_ref().and_then(|m| m.get(&k).copied()))
    }
    /// Room at a world point (the half of a split tile it lies in).
    fn room_p(&self, px: f64, pz: f64) -> f64 {
        let (x, z) = (px.floor(), pz.floor());
        match self.diagonal(x, z) {
            Some(d) => d.rooms[half_at(d.axis, px - x, pz - z)],
            None => self.room(x, z),
        }
    }
    /// Diagonal walls ending at grid corner (x, z), with their unit direction away from it.
    fn diagonals_at(&self, x: f64, z: f64) -> Vec<(&'w DiagonalWall, P2)> {
        let mut out = Vec::new();
        let mut add = |tx: f64, tz: f64, axis: DiagonalAxis, dx: f64, dz: f64| {
            if let Some(d) = self.diagonal(tx, tz)
                && d.axis == axis
            {
                out.push((d, [dx * SQRT1_2, dz * SQRT1_2]));
            }
        };
        add(x, z, DiagonalAxis::Dp, 1.0, 1.0);
        add(x - 1.0, z - 1.0, DiagonalAxis::Dp, -1.0, -1.0);
        add(x - 1.0, z, DiagonalAxis::Dn, -1.0, 1.0);
        add(x, z - 1.0, DiagonalAxis::Dn, 1.0, -1.0);
        out
    }
    fn diagonal_at_node(&self, x: f64, z: f64) -> bool {
        !self.diagonals_at(x, z).is_empty()
    }
    /// Whether a wall stands on an edge and is drawn here (a preview's own, not one standing round it).
    fn drawn(&self, axis: Axis, x: f64, z: f64) -> bool {
        self.own
            .as_ref()
            .unwrap_or(&self.edges)
            .get(axis, x, z)
            .is_some()
            && self.edges.get(axis, x, z).is_some()
    }
    fn look_of(&self, axis: Axis, x: f64, z: f64) -> Look {
        self.looks
            .get(&key3(axis, x, z))
            .copied()
            .unwrap_or_default()
    }
    /// A door's top on an edge (m): the player's, else the usual.
    fn door_head(&self, axis: Axis, x: f64, z: f64) -> f64 {
        self.look_of(axis, x, z)
            .head
            .map_or(DOOR_HEIGHT, |h| h / 100.0)
    }
    /// A window on an edge: its style, with the player's sill and top.
    fn window_of(&self, axis: Axis, x: f64, z: f64) -> WindowSpec {
        let l = self.look_of(axis, x, z);
        let mut spec = self.planner.window_spec(l.style);
        if let Some(s) = l.sill {
            spec.sill = s / 100.0;
        }
        if let Some(h) = l.head {
            spec.head = h / 100.0;
        }
        spec
    }
    /// The next edge along the line, and whether the node between is clear.
    fn along(&self, axis: Axis, x: f64, z: f64, step: f64) -> (f64, f64, bool) {
        let (nx, nz) = if axis == Axis::H {
            (x + step, z)
        } else {
            (x, z + step)
        };
        let (px, pz) = if axis == Axis::H {
            (if step > 0.0 { x + 1.0 } else { x }, z)
        } else {
            (x, if step > 0.0 { z + 1.0 } else { z })
        };
        let crossed = if axis == Axis::H {
            self.edges
                .get(Axis::V, px, pz)
                .or(self.edges.get(Axis::V, px, pz - 1.0))
        } else {
            self.edges
                .get(Axis::H, px, pz)
                .or(self.edges.get(Axis::H, px - 1.0, pz))
        };
        (nx, nz, crossed.is_none() && !self.diagonal_at_node(px, pz))
    }
    /// Two edges make one opening: the same kind, style and size, nothing crossing between.
    fn joins(&self, axis: Axis, x: f64, z: f64, step: f64) -> bool {
        let kind = self.edges.get(axis, x, z);
        if kind != Some(EdgeKind::Door) && kind != Some(EdgeKind::Window) {
            return false;
        }
        let (nx, nz, open) = self.along(axis, x, z, step);
        if !open || self.edges.get(axis, nx, nz) != kind {
            return false;
        }
        let (a, b) = (self.look_of(axis, x, z), self.look_of(axis, nx, nz));
        a.style.unwrap_or(0.0) == b.style.unwrap_or(0.0) && a.sill == b.sill && a.head == b.head
    }
    /// The run an opening belongs to (windows: as long as they go; doors: in pairs).
    fn run_of(&self, axis: Axis, x: f64, z: f64) -> Run {
        let pos = if axis == Axis::H { x } else { z };
        let mut start = pos;
        let (mut cx, mut cz) = (x, z);
        while self.joins(axis, cx, cz, -1.0) {
            start -= 1.0;
            (cx, cz) = if axis == Axis::H {
                (cx - 1.0, cz)
            } else {
                (cx, cz - 1.0)
            };
        }
        let mut len = 1.0;
        (cx, cz) = if axis == Axis::H {
            (start, z)
        } else {
            (x, start)
        };
        while self.joins(axis, cx, cz, 1.0) {
            len += 1.0;
            (cx, cz) = if axis == Axis::H {
                (cx + 1.0, cz)
            } else {
                (cx, cz + 1.0)
            };
        }
        if self.edges.get(axis, x, z) == Some(EdgeKind::Door) {
            let pair = ((pos - start) / 2.0).floor() * 2.0;
            return Run {
                start: start + pair,
                len: 2f64.min(len - pair),
                index: pos - start - pair,
            };
        }
        Run {
            start,
            len,
            index: pos - start,
        }
    }
    /// Whether the grid node lies inside a wide window or a double door (no post there).
    fn in_run(&self, x: f64, z: f64) -> bool {
        for axis in [Axis::H, Axis::V] {
            let (ex, ez) = if axis == Axis::H {
                (x - 1.0, z)
            } else {
                (x, z - 1.0)
            };
            if !self.joins(axis, ex, ez, 1.0) {
                continue;
            }
            let r = self.run_of(axis, ex, ez);
            if r.index < r.len - 1.0 {
                return true;
            }
        }
        false
    }
    /// The covering of one face of the wall on an edge; None where there's no wall.
    fn face_at(&self, axis: Axis, x: f64, z: f64, side: usize) -> Option<f64> {
        self.edges.get(axis, x, z)?;
        Some(self.look_of(axis, x, z).faces.map_or(0.0, |f| f[side]))
    }
    /// How tall the wall on an edge stands (0 where there's none).
    fn height_of(&self, axis: Axis, x: f64, z: f64) -> f64 {
        match self.edges.get(axis, x, z) {
            None => 0.0,
            Some(EdgeKind::Wall) if self.look_of(axis, x, z).form.is_some_and(|f| f != 0.0) => {
                HALF_WALL_HEIGHT
            }
            Some(_) => WALL_HEIGHT,
        }
    }
    fn room_wall(&self, r: f64) -> &'static str {
        let kind = self
            .kinds
            .get(&(r as i64))
            .copied()
            .unwrap_or(RoomKind::Living);
        pick(
            room_walls(kind),
            self.scheme.seed_x + r,
            self.scheme.seed_z,
            11.0 + r,
        )
    }
    /// Looking along which directions this edge hides the room behind it.
    fn edge_mask(&self, axis: Axis, x: f64, z: f64) -> u32 {
        let bit = |r: f64, b: u32| if r != 0.0 { b } else { 0 };
        if axis == Axis::H {
            bit(self.room_p(x + 0.5, z + 0.25), LOOK::PosZ)
                | bit(self.room_p(x + 0.5, z - 0.25), LOOK::NegZ)
        } else {
            bit(self.room_p(x + 0.25, z + 0.5), LOOK::PosX)
                | bit(self.room_p(x - 0.25, z + 0.5), LOOK::NegX)
        }
    }

    fn bucket(&mut self, b: Bucket) -> &mut Geo {
        match b {
            Bucket::Ext => &mut self.ext,
            Bucket::Covered(i) => &mut self.covered[i],
        }
    }
    fn wall_geos(&mut self, f: impl Fn(&mut Geo)) {
        for g in [
            &mut self.ext,
            &mut self.int,
            &mut self.wainscot,
            &mut self.stone,
            &mut self.trim,
            &mut self.ao,
        ] {
            f(g);
        }
        for g in &mut self.covered {
            f(g);
        }
    }
    /// The bucket for a covering (0: none, the automatic look), tinted.
    fn cover_geo(&mut self, cover: f64) -> Option<Bucket> {
        if cover == 0.0 || cover.is_nan() {
            return None;
        }
        let c = self.planner.looks.coverings.get((cover - 1.0) as usize)?;
        let i = finish_index(c.finish);
        self.covered[i].color(&c.color, 1.0);
        Some(Bucket::Covered(i))
    }
    /// The recorded surface `key`, cut like the wall being drawn.
    fn surface(&mut self, key: String) -> &mut Geo {
        let (kind, a, b) = (self.ext.kind, self.ext.mask_a, self.ext.mask_b);
        let g = self.faces.entry(key, Geo::new);
        g.cutting(kind, a, b);
        g
    }

    /// One wall face (a rectangle on the plane of a wall side) from `a0` to `a1` along, `y0` to `y1` high, facing `n`
    /// into room `r`; `key` names it in the surfaces; `butt`: ends that go on in its plane; `eased`: its surface stops
    /// that far short of `y1`; `cut`: an end that is an indoor outside corner.
    fn face(
        &mut self,
        axis: Axis,
        plane: f64,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        n: V3,
        r: f64,
        cover: f64,
        key: Option<String>,
        butt: &str,
        eased: f64,
        cut: [f64; 2],
    ) {
        let h = WALL_HEIGHT;
        let p = |a: f64, y: f64| -> V3 {
            if axis == Axis::H {
                [a, y, plane]
            } else {
                [plane, y, a]
            }
        };
        let yt = y1 - eased;
        let free = format!(
            "{} {}",
            if butt.contains("a0") { "" } else { "a0" },
            if butt.contains("a1") { "" } else { "a1" }
        );
        let k0 = ((a0 + a1) / 2.0 + 1e-6).floor();
        let meets = |k: f64| {
            let r = |v: f64| client_base::js::round(v);
            if axis == Axis::H {
                self.edges
                    .get(
                        Axis::V,
                        k,
                        r(if n[2] < 0.0 {
                            plane + T - 1.0
                        } else {
                            plane - T
                        }),
                    )
                    .is_some()
            } else {
                self.edges
                    .get(
                        Axis::H,
                        r(if n[0] < 0.0 {
                            plane + T - 1.0
                        } else {
                            plane - T
                        }),
                        k,
                    )
                    .is_some()
            }
        };
        let corners: Vec<f64> = [k0, k0 + 1.0].into_iter().filter(|k| meets(*k)).collect();
        let tone = |a: f64, y: f64| {
            let c = if corners.is_empty() {
                9.0
            } else {
                corners
                    .iter()
                    .map(|k| (a - k).abs())
                    .fold(f64::INFINITY, f64::min)
            };
            wall_tone(
                y,
                c,
                if axis == Axis::H { a } else { plane },
                if axis == Axis::H { plane } else { a },
            )
        };
        let split = !corners.is_empty();
        let own = self.cover_geo(cover);
        let mark = |b: &mut Build, y0: f64, y1: f64| {
            if let Some(key) = &key
                && y1 > y0
            {
                let s = |a: f64, y: f64| -> V3 {
                    if axis == Axis::H {
                        [a, y, plane + n[2] * PROUD]
                    } else {
                        [plane + n[0] * PROUD, y, a]
                    }
                };
                b.surface(key.clone()).poly(
                    &[s(a0, y0), s(a1, y0), s(a1, y1), s(a0, y1)],
                    n,
                    None,
                    None,
                    None,
                );
            }
        };
        let lay = lay_on(axis, plane, n);
        if r == 0.0 {
            let q = |a: f64, y: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, y, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, y, a]
                }
            };
            let plinth = self.plinth;
            if y0 < plinth {
                if plinth < y1 {
                    board(
                        &mut self.stone,
                        &lay,
                        a0,
                        a1,
                        y0,
                        plinth,
                        0.03,
                        &format!("y1 {free}"),
                        &format!("y0 {butt}"),
                        None,
                        None,
                    );
                } else {
                    self.stone.poly(
                        &[
                            p(a0, y0),
                            p(a1, y0),
                            p(a1, plinth.min(y1)),
                            p(a0, plinth.min(y1)),
                        ],
                        n,
                        None,
                        None,
                        None,
                    );
                }
            }
            let yb = y0.max(plinth);
            if yt > yb {
                self.bucket(own.unwrap_or(Bucket::Ext)).poly(
                    &[p(a0, yb), p(a1, yb), p(a1, yt), p(a0, yt)],
                    n,
                    None,
                    None,
                    None,
                );
            }
            mark(self, yb, yt);
            if y1 >= h - 0.01 {
                let k = self.trim.kind;
                self.trim.kind = Cut::Hide;
                let shifted = |a: f64, y: f64, d: f64| lay(a, y, d - eased);
                let l: Lay = if eased != 0.0 { &shifted } else { &lay };
                board(
                    &mut self.trim,
                    l,
                    a0,
                    a1,
                    h - 0.2,
                    h.min(y1),
                    0.025 + eased,
                    &format!("y1 {free}"),
                    &format!("y0 {butt}"),
                    None,
                    None,
                );
                self.trim.kind = k;
            }
            if y0 < 0.01 {
                self.ao.poly(
                    &[
                        q(a0, 0.012, 0.0),
                        q(a1, 0.012, 0.0),
                        q(a1, 0.012, 0.45),
                        q(a0, 0.012, 0.45),
                    ],
                    [0.0, 1.0, 0.0],
                    None,
                    Some(&[0.32, 0.32, 0.0, 0.0]),
                    None,
                );
            }
            return;
        }
        mark(self, y0, yt);
        match own {
            Some(b) => toned_face(
                self.bucket(b),
                &p,
                a0,
                a1,
                y0,
                yt,
                n,
                &tone,
                split,
                None,
                cut,
            ),
            None => {
                let tint = self.room_wall(r);
                let bath = self.kinds.get(&(r as i64)) == Some(&RoomKind::Bath);
                let sp = if bath { 1.25f64.max(y0).min(yt) } else { y0 };
                if sp > y0 {
                    toned_face(
                        self.wainscot.color("#F4F4F2", 1.0),
                        &p,
                        a0,
                        a1,
                        y0,
                        sp,
                        n,
                        &tone,
                        split,
                        None,
                        cut,
                    );
                }
                if yt > sp {
                    toned_face(
                        self.int.color(tint, 1.0),
                        &p,
                        a0,
                        a1,
                        sp,
                        yt,
                        n,
                        &tone,
                        split,
                        None,
                        cut,
                    );
                }
            }
        }
        if y0 < 0.01 {
            board(
                &mut self.trim,
                &lay,
                a0,
                a1,
                0.0,
                0.1,
                0.014,
                &format!("y1 {free}"),
                &format!("y0 {butt}"),
                None,
                None,
            );
            let q = |a: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, 0.013, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, 0.013, a]
                }
            };
            self.ao.poly(
                &[q(a0, 0.014), q(a1, 0.014), q(a1, 0.34), q(a0, 0.34)],
                [0.0, 1.0, 0.0],
                None,
                Some(&[0.3, 0.3, 0.0, 0.0]),
                None,
            );
        }
    }

    /// A wall's top, drawn by `draw` in the cut wall's tone (a half wall's a ledge, finished as the trim is).
    fn capped(&mut self, y: f64, draw: impl FnOnce(&mut Geo)) {
        if (y - HALF_WALL_HEIGHT).abs() > 0.01 {
            self.trim.color(&HOUSE_LOOK.cap, 1.0);
        }
        draw(&mut self.trim);
        self.trim.color(TRIM, 1.0);
    }

    /// Both faces, the cap and the cutaway data of one wall segment from `s0` to `s1` along the edge.
    fn segment(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        y0: f64,
        y1: f64,
        kind: u32,
        s0: Option<f64>,
        s1: Option<f64>,
        cap: bool,
    ) {
        let mask = self.edge_mask(axis, x, z);
        self.wall_geos(|g| {
            g.cutting(kind, mask, LOOK::All);
        });
        let base = if axis == Axis::H { x } else { z };
        let a0 = s0.unwrap_or(base + T);
        let a1 = s1.unwrap_or(base + 1.0 - T);
        let [c0, c1] = self.look_of(axis, x, z).faces.unwrap_or([0.0, 0.0]);
        let eased = if cap { CHAMFER } else { 0.0 };
        if cap {
            self.wall_geos(|g| {
                g.sink_under(Some(y1), CHAMFER);
            });
        }
        let (a, xs, zs) = (axis_name(axis), n2s(x), n2s(z));
        if axis == Axis::H {
            let (r0, r1) = (
                self.room_p(x + 0.5, z - 0.25),
                self.room_p(x + 0.5, z + 0.25),
            );
            self.face(
                Axis::H,
                z - T,
                a0,
                a1,
                y0,
                y1,
                [0.0, 0.0, -1.0],
                r0,
                c0,
                Some(format!("{a}:{xs}:{zs}:0")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            self.face(
                Axis::H,
                z + T,
                a0,
                a1,
                y0,
                y1,
                [0.0, 0.0, 1.0],
                r1,
                c1,
                Some(format!("{a}:{xs}:{zs}:1")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            if cap {
                self.capped(y1, |t| {
                    eased_top(t, a0, z - T, a1, z + T, y1, "nx px", None)
                });
            }
        } else {
            let (r0, r1) = (
                self.room_p(x - 0.25, z + 0.5),
                self.room_p(x + 0.25, z + 0.5),
            );
            self.face(
                Axis::V,
                x - T,
                a0,
                a1,
                y0,
                y1,
                [-1.0, 0.0, 0.0],
                r0,
                c0,
                Some(format!("{a}:{xs}:{zs}:0")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            self.face(
                Axis::V,
                x + T,
                a0,
                a1,
                y0,
                y1,
                [1.0, 0.0, 0.0],
                r1,
                c1,
                Some(format!("{a}:{xs}:{zs}:1")),
                "a0 a1",
                eased,
                [0.0, 0.0],
            );
            if cap {
                self.capped(y1, |t| {
                    eased_top(t, x - T, a0, x + T, a1, y1, "nz pz", None)
                });
            }
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }

    /// A wall with a window: solid below the sill and above the head, piers either side (in a wide window, at its ends).
    fn window_wall(&mut self, axis: Axis, x: f64, z: f64, win: &WindowSpec, run: Run) {
        let (sill, head) = (win.sill, win.head);
        let h = WALL_HEIGHT;
        let base = if axis == Axis::H { x } else { z };
        let (first, last) = (run.index == 0.0, run.index == run.len - 1.0);
        let g0 = if first { base + win.inset } else { base };
        let g1 = if last {
            base + 1.0 - win.inset
        } else {
            base + 1.0
        };
        let (s0, s1) = (
            if first { None } else { Some(base) },
            if last { None } else { Some(base + 1.0) },
        );
        self.segment(axis, x, z, 0.0, sill, Cut::Clamp, s0, s1, true);
        self.segment(axis, x, z, head, h, Cut::Hide, s0, s1, true);
        if first {
            self.segment(axis, x, z, sill, head, Cut::Hide, None, Some(g0), false);
        }
        if last {
            self.segment(axis, x, z, sill, head, Cut::Hide, Some(g1), None, false);
        }
        let p = |a: f64, y: f64, d: f64| -> V3 {
            if axis == Axis::H {
                [a, y, z + d]
            } else {
                [x + d, y, a]
            }
        };
        let na: V3 = if axis == Axis::H {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        if first {
            self.trim.poly(
                &[
                    p(g0, sill, -T),
                    p(g0, sill, T),
                    p(g0, head, T),
                    p(g0, head, -T),
                ],
                na,
                None,
                None,
                None,
            );
        }
        if last {
            self.trim.poly(
                &[
                    p(g1, sill, -T),
                    p(g1, head, -T),
                    p(g1, head, T),
                    p(g1, sill, T),
                ],
                [-na[0], 0.0, -na[2]],
                None,
                None,
                None,
            );
        }
        self.trim.poly(
            &[
                p(g0, head, -T),
                p(g0, head, T),
                p(g1, head, T),
                p(g1, head, -T),
            ],
            [0.0, -1.0, 0.0],
            None,
            None,
            None,
        );
        self.trim.poly(
            &[
                p(g0, sill + 0.002, -T),
                p(g1, sill + 0.002, -T),
                p(g1, sill + 0.002, T),
                p(g0, sill + 0.002, T),
            ],
            [0.0, 1.0, 0.0],
            None,
            None,
            None,
        );
    }

    /// Whether the wall continues plainly past one end of an edge (room for a shutter).
    fn plain_end(&self, axis: Axis, x: f64, z: f64, end: f64) -> bool {
        let step = if end != 0.0 { 1.0 } else { -1.0 };
        let next = if axis == Axis::H {
            self.edges.get(Axis::H, x + step, z)
        } else {
            self.edges.get(Axis::V, x, z + step)
        };
        let nx = if axis == Axis::H { x + end } else { x };
        let nz = if axis == Axis::H { z } else { z + end };
        let cross = if axis == Axis::H {
            self.edges
                .get(Axis::V, nx, nz)
                .or(self.edges.get(Axis::V, nx, nz - 1.0))
        } else {
            self.edges
                .get(Axis::H, nx, nz)
                .or(self.edges.get(Axis::H, nx - 1.0, nz))
        };
        next == Some(EdgeKind::Wall) && cross.is_none() && !self.diagonal_at_node(nx, nz)
    }

    /// Where a diagonal door's leaf stands open: `into` (+1: towards half 1), `hinge` along the diagonal, its centre line.
    fn diag_leaf(&self, d: &DiagonalWall) -> (f64, f64, [P2; 2]) {
        let [a, b] = diagonal_ends(d.axis, d.x, d.z);
        let f = WallFrame::new(a[0], a[1], b[0], b[1]);
        let sides: [(Axis, f64, f64); 2] = if d.axis == DiagonalAxis::Dp {
            [(Axis::H, d.x, d.z), (Axis::V, d.x, d.z)]
        } else {
            [(Axis::V, d.x, d.z), (Axis::H, d.x, d.z + 1.0)]
        };
        let k: Vec<i32> = sides
            .iter()
            .map(|&(axis, ex, ez)| match self.edges.get(axis, ex, ez) {
                Some(EdgeKind::Door) => 2,
                Some(_) => 1,
                None => 0,
            })
            .collect();
        let (k0, k1) = (k[0], k[1]);
        let mut into = if d.rooms[0] == 0.0 { 1.0 } else { -1.0 };
        if if into > 0.0 { k0 < k1 } else { k1 < k0 } {
            into = -into;
        }
        let hinge = f.length / 2.0 - (0.5 - T) + 0.02;
        let at = |l: f64| -> P2 {
            let p = f.at(hinge + LEAF_T / 2.0, 0.0, into * (T + 0.01 + l));
            [p[0], p[2]]
        };
        (into, hinge, [at(0.0), at(FILL)])
    }
    /// What a door leaf swinging into tile (x, z) keeps clear of.
    fn obstacles_at(&self, x: f64, z: f64) -> Option<Vec<Obstacle>> {
        let d = self.diagonal(x, z)?;
        let wall = Obstacle {
            ends: diagonal_ends(d.axis, d.x, d.z),
            r: T,
        };
        Some(if d.kind == OpeningKind::Door {
            vec![
                wall,
                Obstacle {
                    ends: self.diag_leaf(d).2,
                    r: LEAF_T / 2.0 + 0.035,
                },
            ]
        } else {
            vec![wall]
        })
    }
    /// The wall a leaf of a door's run can slide open into past the run's end `end`, as its cutaway mask.
    fn pocket(&self, axis: Axis, x: f64, z: f64, run: Run, end: f64) -> Option<u32> {
        let next = if end < 0.0 {
            run.start - 1.0
        } else {
            run.start + run.len
        };
        let (bx, bz) = if axis == Axis::H {
            (next, z)
        } else {
            (x, next)
        };
        if self.edges.get(axis, bx, bz) != Some(EdgeKind::Wall)
            || self.height_of(axis, bx, bz) < WALL_HEIGHT
        {
            return None;
        }
        let (px, pz) = if axis == Axis::H {
            (bx - 1.0, bz)
        } else {
            (bx, bz - 1.0)
        };
        if end < 0.0 && self.edges.get(axis, px, pz) == Some(EdgeKind::Door) {
            return None;
        }
        Some(self.edge_mask(axis, bx, bz))
    }
    /// Whether a door (its whole run) swings the other way from usual (diagonals in front on the usual side only).
    fn flipped(&mut self, axis: Axis, x: f64, z: f64, run: Run) -> bool {
        let (sx, sz) = if axis == Axis::H {
            (run.start, z)
        } else {
            (x, run.start)
        };
        let key = key3(axis, sx, sz);
        if let Some(f) = self.flips.get(&key) {
            return *f;
        }
        let usual = if (if axis == Axis::H {
            self.room_p(sx + 0.5, sz - 0.25)
        } else {
            self.room_p(sx - 0.25, sz + 0.5)
        }) == 0.0
        {
            1.0
        } else {
            -1.0
        };
        let crossed = |into: f64| {
            (0..run.len as i64).any(|k| {
                let k = k as f64;
                let (ex, ez) = if axis == Axis::H {
                    (sx + k, sz)
                } else {
                    (sx, sz + k)
                };
                let (tx, tz) = tile_in_front(axis, ex, ez, into);
                self.diagonal(tx, tz).is_some()
            })
        };
        let flip = crossed(usual) && !crossed(-usual);
        self.flips.insert(key, flip);
        flip
    }

    /// Frames, sill and shutters on both faces around a window's opening, a pane set into it from each side, glazing
    /// bars (a wide window: each metre's, and a mullion between).
    fn window(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        mask: u32,
        shutters: [bool; 2],
        win: &WindowSpec,
        len: f64,
    ) {
        let (sill, head) = (win.sill, win.head);
        let base = if axis == Axis::H { x } else { z };
        let a0 = base + win.inset;
        let a1 = base + len - win.inset;
        let recess = 0.03;
        self.trim
            .cutting(Cut::Hide, mask, LOOK::All)
            .color(TRIM, 1.0);
        let mid = move |a: f64, y: f64, d: f64| -> V3 {
            if axis == Axis::H {
                [a, y, z + d]
            } else {
                [x + d, y, a]
            }
        };
        {
            let trim = &mut self.trim;
            let mut bar = |b0: f64, b1: f64, y0: f64, y1: f64| {
                glazing_bar(trim, &mid, b0, b1, y0, y1, T - recess)
            };
            let n = len as i64;
            for k in 0..n {
                let kf = k as f64;
                muntins(
                    win,
                    if k == 0 { a0 } else { base + kf },
                    if k == n - 1 { a1 } else { base + kf + 1.0 },
                    &mut bar,
                );
                if k > 0 {
                    bar(base + kf - 0.03, base + kf + 0.03, sill, head);
                }
            }
        }
        for sign in [-1.0, 1.0] {
            let n: V3 = if axis == Axis::H {
                [0.0, 0.0, sign]
            } else {
                [sign, 0.0, 0.0]
            };
            let plane = if axis == Axis::H {
                z + sign * T
            } else {
                x + sign * T
            };
            let tile_room = if axis == Axis::H {
                self.room_p(x + 0.5, z + sign * 0.25)
            } else {
                self.room_p(x + sign * 0.25, z + 0.5)
            };
            let outside = tile_room == 0.0;
            let behind = if axis == Axis::H {
                self.room_p(x + 0.5, z - sign * 0.25)
            } else {
                self.room_p(x - sign * 0.25, z + 0.5)
            };
            let p = |a: f64, y: f64, d: f64| -> V3 {
                if axis == Axis::H {
                    [a, y, plane + n[2] * d]
                } else {
                    [plane + n[0] * d, y, a]
                }
            };
            let room = if behind != 0.0 {
                behind
            } else if outside {
                0.0
            } else {
                GLASS_OUT
            };
            self.glass_by_room
                .entry(room as i64, Geo::new)
                .cutting(Cut::Hide, mask, LOOK::All)
                .poly(
                    &[
                        p(a0, sill, -recess),
                        p(a1, sill, -recess),
                        p(a1, head, -recess),
                        p(a0, head, -recess),
                    ],
                    n,
                    None,
                    None,
                    None,
                );
            let trim = &mut self.trim;
            trim.cutting(Cut::Hide, mask, LOOK::All).color(TRIM, 1.0);
            let f = 0.07;
            let out = 0.035;
            let l = lay_on(axis, plane, n);
            board(
                trim,
                &l,
                a0 - f,
                a0,
                sill,
                head,
                out,
                "a0 a1",
                "y0 y1",
                None,
                Some([a0 - f, a0]),
            );
            board(
                trim,
                &l,
                a1,
                a1 + f,
                sill,
                head,
                out,
                "a0 a1",
                "y0 y1",
                None,
                Some([a1, a1 + f]),
            );
            board(
                trim,
                &l,
                a0 - f,
                a1 + f,
                head,
                head + f,
                out,
                "a0 a1 y1",
                "",
                None,
                Some([a0 - f, a1 + f]),
            );
            eased_board(
                trim,
                &l,
                a0 - f - 0.04,
                a1 + f + 0.04,
                sill - 0.05,
                sill,
                if outside { 0.07 } else { 0.05 },
            );
            if outside && win.shuttered(&self.scheme) {
                trim.color(&self.scheme.accent, 1.0);
                if shutters[0] {
                    board(
                        trim,
                        &l,
                        a0 - f - 0.36,
                        a0 - f - 0.02,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                if shutters[1] {
                    board(
                        trim,
                        &l,
                        a1 + f + 0.02,
                        a1 + f + 0.36,
                        sill - 0.02,
                        head + 0.04,
                        0.03,
                        "a0 a1 y1",
                        "",
                        None,
                        None,
                    );
                }
                trim.color(TRIM, 1.0);
            }
        }
    }

    /// Corner boards where an outside corner turns (exactly one h and one v edge meet, the outer quadrant outdoors).
    fn corner_boards(
        &mut self,
        x: f64,
        z: f64,
        hl: Option<EdgeKind>,
        hr: Option<EdgeKind>,
        vd: Option<EdgeKind>,
        vu: Option<EdgeKind>,
        mask_h: u32,
        mask_v: u32,
    ) {
        let h = if hl.is_some() {
            -1.0
        } else if hr.is_some() {
            1.0
        } else {
            0.0
        };
        let v = if vd.is_some() {
            -1.0
        } else if vu.is_some() {
            1.0
        } else {
            0.0
        };
        if h == 0.0 || v == 0.0 || (hl.is_some() && hr.is_some()) || (vd.is_some() && vu.is_some())
        {
            return;
        }
        let plinth = self.plinth;
        if plinth >= WALL_HEIGHT - 0.2 {
            return;
        }
        if self.room_p(
            if h < 0.0 { x + 0.25 } else { x - 0.25 },
            if v < 0.0 { z + 0.25 } else { z - 0.25 },
        ) != 0.0
        {
            return;
        }
        let (sx, sz) = (-h, -v);
        let w = 0.13;
        let d = 0.024;
        let xa = x + sx * T;
        let za = z + sz * T;
        let trim = &mut self.trim;
        trim.cutting(Cut::Clamp, mask_h, mask_v);
        trim.color(TRIM, 1.0);
        cut_board(
            trim,
            &lay_on(Axis::V, xa, [sx, 0.0, 0.0]),
            za.min(za - sz * w),
            za.max(za - sz * w),
            plinth,
            WALL_HEIGHT - 0.2,
            d,
            if sz > 0.0 { "a0" } else { "a1" },
            if sz > 0.0 { "a1" } else { "a0" },
            None,
        );
        let over = [xa.min(xa - sx * w), xa.max(xa - sx * w)];
        cut_board(
            trim,
            &lay_on(Axis::H, za, [0.0, 0.0, sz]),
            (xa + sx * d).min(xa - sx * w),
            (xa + sx * d).max(xa - sx * w),
            plinth,
            WALL_HEIGHT - 0.2,
            d,
            "a0 a1",
            "",
            Some(over),
        );
    }
}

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

/// A door leaf, in a style: `panel`, `oak`, `halfGlass` or `glass`, `width` wide, laid by `put`.
fn leaf(
    looks: &HouseLooks,
    style: Option<f64>,
    front: bool,
    scheme: &Scheme,
    mask: u32,
    head: f64,
    trim: &mut Geo,
    wood: &mut Geo,
    glass: &mut Geo,
    put: &Put,
    width: f64,
) {
    let def = looks.doors.get(style.unwrap_or(0.0) as usize);
    let leaf_kind = def.map_or(DoorLeaf::Panel, |d| d.leaf);
    let colour = def.and_then(|d| d.color.clone());
    for g in [&mut *trim, &mut *wood, &mut *glass] {
        g.cutting(Cut::Hide, mask, LOOK::All);
    }
    let paint = colour.clone().unwrap_or_else(|| {
        if front {
            scheme.accent.clone()
        } else {
            "#EDEAE2".into()
        }
    });
    let top = head - 0.03;
    let at = put.at;
    let faces: [&dyn Fn(f64, f64, f64) -> V3; 2] =
        [&|l, y, d| at(LEAF_T / 2.0 - d, y, l), &|l, y, d| {
            at(LEAF_T / 2.0 + d, y, l)
        }];
    if leaf_kind == DoorLeaf::Oak || leaf_kind == DoorLeaf::Panel {
        let (g, col) = if leaf_kind == DoorLeaf::Oak {
            (&mut *wood, colour.unwrap_or_else(|| OAK.into()))
        } else {
            (&mut *trim, paint)
        };
        g.color(&col, 1.0);
        for face in faces {
            board(
                g,
                face,
                0.0,
                width,
                0.01,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
        }
        g.color(&shade(&col, 1.08), 1.0);
        let mid = width / 2.0;
        for (y0, y1) in [(0.15, 0.95), (1.15, 1.95)] {
            for (l0, l1) in [(0.1, mid - 0.04), (mid + 0.04, width - 0.1)] {
                for face in faces {
                    board(
                        g,
                        &|l, y, d| face(l, y, LEAF_T / 2.0 + d),
                        l0,
                        l1,
                        y0,
                        y1,
                        0.01,
                        "",
                        "",
                        None,
                        None,
                    );
                }
            }
        }
    } else {
        let glass_from = if leaf_kind == DoorLeaf::HalfGlass {
            1.05
        } else {
            0.22
        };
        let stile = if leaf_kind == DoorLeaf::HalfGlass {
            0.1
        } else {
            0.08
        };
        trim.color(&paint, 1.0);
        for face in faces {
            board(
                trim,
                face,
                0.0,
                width,
                0.01,
                glass_from,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                0.0,
                stile,
                glass_from,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                width - stile,
                width,
                glass_from,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                stile,
                width - stile,
                top - 0.1,
                top,
                LEAF_T / 2.0,
                "y1",
                "a0 a1",
                None,
                None,
            );
            if leaf_kind == DoorLeaf::Glass {
                board(
                    trim,
                    face,
                    stile,
                    width - stile,
                    1.08,
                    1.12,
                    LEAF_T / 2.0,
                    "y1",
                    "a0 a1",
                    None,
                    None,
                );
            }
        }
        (put.pane)(glass, glass_from, top - 0.1, stile, width - stile);
    }
    // A brass handle on both faces, every arris eased.
    trim.color("#B39A62", 1.0);
    let was = trim.ease;
    trim.easing(EASE);
    (put.bx)(
        trim,
        -0.027,
        LEAF_T + 0.027,
        1.0,
        1.05,
        width - 0.12,
        width - 0.07,
        true,
    );
    trim.easing(was);
    trim.color(TRIM, 1.0);
}

/// A leaf hung on a jamb of its edge (`hang`).
#[derive(Clone, Copy)]
struct Hung {
    far: bool,
    into: f64,
    hinge: f64,
    lo: f64,
    hi: f64,
    close: f64,
    pivot: P2,
    ahead: f64,
    room: f64,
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

impl Build<'_> {
    /// A floor's tone at a point: darker at the foot of the walls, palest before a doorway, in patches (kept per point).
    fn floor_tone(&self, cache: &mut HashMap<i64, V3>, px: f64, pz: f64) -> V3 {
        let r = client_base::js::round;
        let key = (r(pz * 2.0) * (self.w * 2.0 + 3.0) + r(px * 2.0)) as i64;
        if let Some(t) = cache.get(&key) {
            return *t;
        }
        let l = &*HOUSE_LOOK;
        let (mut wall, mut door) = (9f64, 9f64);
        let (tx, tz) = (px.floor(), pz.floor());
        let mut ez = tz - 2.0;
        while ez <= tz + 3.0 {
            let mut ex = tx - 2.0;
            while ex <= tx + 3.0 {
                let (hk, vk, dg) = (
                    self.edges.get(Axis::H, ex, ez),
                    self.edges.get(Axis::V, ex, ez),
                    self.diagonal(ex, ez),
                );
                match hk {
                    Some(EdgeKind::Door) => {
                        door = door.min(segment_distance(px, pz, ex + 0.2, ez, ex + 0.8, ez))
                    }
                    Some(_) => wall = wall.min(segment_distance(px, pz, ex, ez, ex + 1.0, ez)),
                    None => {}
                }
                match vk {
                    Some(EdgeKind::Door) => {
                        door = door.min(segment_distance(px, pz, ex, ez + 0.2, ex, ez + 0.8))
                    }
                    Some(_) => wall = wall.min(segment_distance(px, pz, ex, ez, ex, ez + 1.0)),
                    None => {}
                }
                if let Some(dg) = dg {
                    let [a, b] = diagonal_ends(dg.axis, dg.x, dg.z);
                    let far = segment_distance(px, pz, a[0], a[1], b[0], b[1]);
                    if dg.kind == OpeningKind::Door {
                        door = door.min(far);
                    } else {
                        wall = wall.min(far);
                    }
                }
                ex += 1.0;
            }
            ez += 1.0;
        }
        let worn = (1.0 - smoothstep(0.2, l.floor_wear_reach, door)) * l.floor_wear;
        let foot = (1.0 - smoothstep(0.0, l.floor_reach, wall)) * (1.0 - worn);
        let vary = (value_noise(px / 2.6, pz / 2.6, 577.0, 0.0) - 0.5) * 2.0 * l.floor_vary;
        let mid = l.floor_mid + (1.0 - l.floor_mid) * worn;
        let tone = tone_tint(
            mid * (1.0 - l.floor_wall * foot) * (1.0 + vary * (1.0 - worn)),
            l.floor_warm,
        );
        cache.insert(key, tone);
        tone
    }

    /// The post at grid node (x, z), where walls meet or end: it fills the corner and shows the wall ends.
    fn post(&mut self, x: f64, z: f64) {
        let hl = self.edges.get(Axis::H, x - 1.0, z);
        let hr = self.edges.get(Axis::H, x, z);
        let vd = self.edges.get(Axis::V, x, z - 1.0);
        let vu = self.edges.get(Axis::V, x, z);
        if hl.is_none() && hr.is_none() && vd.is_none() && vu.is_none() {
            return;
        }
        if self.own.is_some()
            && !self.drawn(Axis::H, x - 1.0, z)
            && !self.drawn(Axis::H, x, z)
            && !self.drawn(Axis::V, x, z - 1.0)
            && !self.drawn(Axis::V, x, z)
        {
            return;
        }
        if self.diagonal_at_node(x, z) || self.in_run(x, z) {
            return;
        }
        let (mut mask_h, mut mask_v) = (LOOK::All, LOOK::All);
        if hl.is_some() {
            mask_h &= self.edge_mask(Axis::H, x - 1.0, z);
        }
        if hr.is_some() {
            mask_h &= self.edge_mask(Axis::H, x, z);
        }
        if vd.is_some() {
            mask_v &= self.edge_mask(Axis::V, x, z - 1.0);
        }
        if vu.is_some() {
            mask_v &= self.edge_mask(Axis::V, x, z);
        }
        self.wall_geos(|g| {
            g.cutting(Cut::Clamp, mask_h, mask_v);
        });
        let top = self
            .height_of(Axis::H, x - 1.0, z)
            .max(self.height_of(Axis::H, x, z))
            .max(self.height_of(Axis::V, x, z - 1.0))
            .max(self.height_of(Axis::V, x, z));
        self.wall_geos(|g| {
            g.sink_under(Some(top), CHAMFER);
        });
        let joined = format!(
            "{} {} {} {}",
            if hr.is_some() { "px" } else { "" },
            if hl.is_some() { "nx" } else { "" },
            if vu.is_some() { "pz" } else { "" },
            if vd.is_some() { "nz" } else { "" }
        );
        let q = |b: &Self, dx: f64, dz: f64| b.room_p(x + dx * 0.25, z + dz * 0.25);
        // Its sides round from -z, and the quadrants either side of each.
        let sides: [(&str, Option<EdgeKind>, [f64; 2]); 4] = [
            ("nz", vd, [q(self, -1.0, -1.0), q(self, 1.0, -1.0)]),
            ("px", hr, [q(self, 1.0, -1.0), q(self, 1.0, 1.0)]),
            ("pz", vu, [q(self, 1.0, 1.0), q(self, -1.0, 1.0)]),
            ("nx", hl, [q(self, -1.0, 1.0), q(self, -1.0, -1.0)]),
        ];
        let open = |k: usize| sides[k & 3].1.is_none() && sides[k & 3].2.iter().all(|r| *r != 0.0);
        let eased: [bool; 4] = std::array::from_fn(|k| open(k + 3) && open(k));
        let corner_at = [
            [x - T, z - T],
            [x + T, z - T],
            [x + T, z + T],
            [x - T, z + T],
        ];
        if eased.iter().any(|e| *e) {
            let mut outline: Vec<[f64; 2]> = Vec::new();
            let mut free: Vec<bool> = Vec::new();
            for k in 0..4 {
                let [cx, cz] = corner_at[k];
                if eased[k] {
                    let [px, pz] = corner_at[(k + 3) & 3];
                    let [nx, nz] = corner_at[(k + 1) & 3];
                    outline.push([cx + sign(px - cx) * CHAMFER, cz + sign(pz - cz) * CHAMFER]);
                    outline.push([cx + sign(nx - cx) * CHAMFER, cz + sign(nz - cz) * CHAMFER]);
                    free.push(true);
                    free.push(sides[k].1.is_none());
                } else {
                    outline.push([cx, cz]);
                    free.push(sides[k].1.is_none());
                }
            }
            self.capped(top, |t| eased_outline_top(t, &outline, [x, z], top, &free));
        } else {
            self.capped(top, |t| {
                eased_top(t, x - T, z - T, x + T, z + T, top, &joined, None)
            });
        }
        let cut_of = |dir: &str| -> [f64; 2] {
            let k = sides.iter().position(|s| s.0 == dir).expect("a side");
            let (first, second) = (
                if eased[k] { CHAMFER } else { 0.0 },
                if eased[(k + 1) & 3] { CHAMFER } else { 0.0 },
            );
            if dir == "pz" || dir == "nx" {
                [second, first]
            } else {
                [first, second]
            }
        };
        for (dir, e, n, ra, rb) in [
            (
                "px",
                hr,
                [1.0, 0.0, 0.0],
                q(self, 1.0, -1.0),
                q(self, 1.0, 1.0),
            ),
            (
                "nx",
                hl,
                [-1.0, 0.0, 0.0],
                q(self, -1.0, -1.0),
                q(self, -1.0, 1.0),
            ),
            (
                "pz",
                vu,
                [0.0, 0.0, 1.0],
                q(self, -1.0, 1.0),
                q(self, 1.0, 1.0),
            ),
            (
                "nz",
                vd,
                [0.0, 0.0, -1.0],
                q(self, -1.0, -1.0),
                q(self, 1.0, -1.0),
            ),
        ] {
            let axis = if dir.ends_with('x') { Axis::V } else { Axis::H };
            let plane = match dir {
                "px" => x + T,
                "nx" => x - T,
                "pz" => z + T,
                _ => z - T,
            };
            let a0 = if axis == Axis::V { z - T } else { x - T };
            let a1 = if axis == Axis::V { z + T } else { x + T };
            if e == Some(EdgeKind::Door) {
                let top = match dir {
                    "px" => self.door_head(Axis::H, x, z),
                    "nx" => self.door_head(Axis::H, x - 1.0, z),
                    "pz" => self.door_head(Axis::V, x, z),
                    _ => self.door_head(Axis::V, x, z - 1.0),
                };
                let pts = if axis == Axis::V {
                    [
                        [plane, 0.0, a0],
                        [plane, 0.0, a1],
                        [plane, top, a1],
                        [plane, top, a0],
                    ]
                } else {
                    [
                        [a0, 0.0, plane],
                        [a1, 0.0, plane],
                        [a1, top, plane],
                        [a0, top, plane],
                    ]
                };
                self.trim.poly(&pts, n, None, None, None);
                continue;
            }
            let faces: [(Axis, f64, f64, usize); 3] = match dir {
                "px" => [
                    (Axis::V, x, z - 1.0, 1),
                    (Axis::V, x, z, 1),
                    (Axis::H, x - 1.0, z, 0),
                ],
                "nx" => [
                    (Axis::V, x, z - 1.0, 0),
                    (Axis::V, x, z, 0),
                    (Axis::H, x, z, 0),
                ],
                "pz" => [
                    (Axis::H, x - 1.0, z, 1),
                    (Axis::H, x, z, 1),
                    (Axis::V, x, z - 1.0, 0),
                ],
                _ => [
                    (Axis::H, x - 1.0, z, 0),
                    (Axis::H, x, z, 0),
                    (Axis::V, x, z, 0),
                ],
            };
            let from = faces
                .iter()
                .find(|(a, ex, ez, _)| self.edges.get(*a, *ex, *ez).is_some())
                .copied();
            let cover = from
                .and_then(|(a, ex, ez, s)| self.face_at(a, ex, ez, s))
                .unwrap_or(0.0);
            let e0 = if e.is_some() { INSIDE } else { 0.0 };
            let (before, after) = if axis == Axis::H { (hl, hr) } else { (vd, vu) };
            let butt = format!(
                "{} {}",
                if before.is_some() { "a0" } else { "" },
                if after.is_some() { "a1" } else { "" }
            );
            let key =
                from.map(|(a, ex, ez, s)| format!("{}:{}:{}:{s}", axis_name(a), n2s(ex), n2s(ez)));
            let r = if ra == 0.0 || rb == 0.0 { 0.0 } else { ra };
            let (eased_top_by, cut) = if e.is_some() {
                (0.0, [0.0, 0.0])
            } else {
                (CHAMFER, cut_of(dir))
            };
            self.face(
                axis,
                plane,
                a0 + e0,
                a1 - e0,
                0.0,
                top - e0,
                n,
                r,
                cover,
                key,
                &butt,
                eased_top_by,
                cut,
            );
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
        self.corner_boards(x, z, hl, hr, vd, vu, mask_h, mask_v);
    }

    fn frame_of(d: &DiagonalWall) -> WallFrame {
        let [a, b] = diagonal_ends(d.axis, d.x, d.z);
        WallFrame::new(a[0], a[1], b[0], b[1])
    }
    fn diag_mask(d: &DiagonalWall) -> u32 {
        let f = Self::frame_of(d);
        let bits = |nx: f64, nz: f64| {
            (if nx > 0.0 {
                LOOK::PosX
            } else if nx < 0.0 {
                LOOK::NegX
            } else {
                0
            }) | (if nz > 0.0 {
                LOOK::PosZ
            } else if nz < 0.0 {
                LOOK::NegZ
            } else {
                0
            })
        };
        (if d.rooms[1] != 0.0 {
            bits(f.nx, f.nz)
        } else {
            0
        }) | (if d.rooms[0] != 0.0 {
            bits(-f.nx, -f.nz)
        } else {
            0
        })
    }

    /// `face` for walls of any direction: on the plane `d_off` across frame `f`, facing side `sign`, into room `r`.
    fn face_g(
        &mut self,
        f: &WallFrame,
        a0: f64,
        a1: f64,
        y0: f64,
        y1: f64,
        d_off: f64,
        sign: f64,
        r: f64,
        cover: f64,
        key: Option<String>,
        eased: f64,
    ) {
        let h = WALL_HEIGHT;
        let own = self.cover_geo(cover);
        let yt = y1 - eased;
        let ends = if a1 - a0 < 0.03 { "y1" } else { "y1 a0 a1" };
        let mark = |b: &mut Self, y0: f64, y1: f64| {
            if let Some(key) = &key
                && y1 > y0
            {
                f.face(
                    b.surface(key.clone()),
                    a0,
                    a1,
                    y0,
                    y1,
                    d_off + sign * PROUD,
                    sign,
                    None,
                );
            }
        };
        let ground = |ao: &mut Geo, y: f64, o0: f64, o1: f64, alphas: &[f64]| {
            ao.poly(
                &[
                    f.at(a0, y, d_off + sign * o0),
                    f.at(a1, y, d_off + sign * o0),
                    f.at(a1, y, d_off + sign * o1),
                    f.at(a0, y, d_off + sign * o1),
                ],
                [0.0, 1.0, 0.0],
                None,
                Some(alphas),
                None,
            );
        };
        let lay = |a: f64, y: f64, o: f64| f.at(a, y, d_off + sign * o);
        if r == 0.0 {
            let plinth = self.plinth;
            if y0 < plinth {
                f.face(
                    &mut self.stone,
                    a0,
                    a1,
                    y0,
                    plinth.min(y1),
                    d_off,
                    sign,
                    None,
                );
                if plinth < y1 {
                    board(
                        &mut self.stone,
                        &lay,
                        a0,
                        a1,
                        y0,
                        plinth,
                        0.03,
                        ends,
                        "y0",
                        None,
                        None,
                    );
                }
            }
            let yb = y0.max(plinth);
            if yt > yb {
                f.face(
                    self.bucket(own.unwrap_or(Bucket::Ext)),
                    a0,
                    a1,
                    yb,
                    yt,
                    d_off,
                    sign,
                    None,
                );
            }
            mark(self, yb, yt);
            if y1 >= h - 0.01 {
                let k = self.trim.kind;
                self.trim.kind = Cut::Hide;
                board(
                    &mut self.trim,
                    &|a, y, o| f.at(a, y, d_off + sign * (o - eased)),
                    a0,
                    a1,
                    h - 0.2,
                    h,
                    0.025 + eased,
                    ends,
                    "y0",
                    None,
                    None,
                );
                self.trim.kind = k;
            }
            if y0 < 0.01 {
                ground(&mut self.ao, 0.012, 0.0, 0.45, &[0.32, 0.32, 0.0, 0.0]);
            }
            return;
        }
        mark(self, y0, yt);
        let n = f.normal(sign);
        let pf = |a: f64, y: f64| f.at(a, y, d_off);
        let tone = |a: f64, y: f64| {
            let p = f.at(a, 0.0, d_off);
            wall_tone(y, 9.0, p[0], p[2])
        };
        let uv = |p: V3| [f.u(p), p[1]];
        match own {
            Some(bk) => toned_face(
                self.bucket(bk),
                &pf,
                a0,
                a1,
                y0,
                yt,
                n,
                &tone,
                false,
                Some(&uv),
                [0.0, 0.0],
            ),
            None => {
                let tint = self.room_wall(r);
                let bath = self.kinds.get(&(r as i64)) == Some(&RoomKind::Bath);
                let sp = if bath { 1.25f64.max(y0).min(yt) } else { y0 };
                if sp > y0 {
                    toned_face(
                        self.wainscot.color("#F4F4F2", 1.0),
                        &pf,
                        a0,
                        a1,
                        y0,
                        sp,
                        n,
                        &tone,
                        false,
                        Some(&uv),
                        [0.0, 0.0],
                    );
                }
                if yt > sp {
                    toned_face(
                        self.int.color(tint, 1.0),
                        &pf,
                        a0,
                        a1,
                        sp,
                        yt,
                        n,
                        &tone,
                        false,
                        Some(&uv),
                        [0.0, 0.0],
                    );
                }
            }
        }
        if y0 < 0.01 {
            board(
                &mut self.trim,
                &lay,
                a0,
                a1,
                0.0,
                0.1,
                0.014,
                ends,
                "y0",
                None,
                None,
            );
            ground(&mut self.ao, 0.013, 0.014, 0.34, &[0.3, 0.3, 0.0, 0.0]);
        }
    }

    /// Both faces, the cap and the cutaway data of part `a0..a1` of a diagonal wall.
    fn diag_segment(
        &mut self,
        f: &WallFrame,
        d: &DiagonalWall,
        y0: f64,
        y1: f64,
        kind: u32,
        a0: f64,
        a1: f64,
        cap: bool,
    ) {
        let mask = Self::diag_mask(d);
        self.wall_geos(|g| {
            g.cutting(kind, mask, LOOK::All);
        });
        let eased = if cap { CHAMFER } else { 0.0 };
        if cap {
            self.wall_geos(|g| {
                g.sink_under(Some(y1), CHAMFER);
            });
        }
        let faces = d.faces.unwrap_or([0.0, 0.0]);
        let (a, x, z) = (diag_name(d.axis), n2s(d.x), n2s(d.z));
        self.face_g(
            f,
            a0,
            a1,
            y0,
            y1,
            -T,
            -1.0,
            d.rooms[0],
            faces[0],
            Some(format!("{a}:{x}:{z}:0")),
            eased,
        );
        self.face_g(
            f,
            a0,
            a1,
            y0,
            y1,
            T,
            1.0,
            d.rooms[1],
            faces[1],
            Some(format!("{a}:{x}:{z}:1")),
            eased,
        );
        if cap {
            let lay = |a: f64, y: f64, o: f64| f.at(a, y, o);
            self.capped(y1, |t| eased_top(t, a0, -T, a1, T, y1, "nx px", Some(&lay)));
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }

    /// Whether a diagonal run continues as a plain wall past one end (room for a shutter).
    fn plain_diag_end(&self, d: &DiagonalWall, end: usize) -> bool {
        let ends = diagonal_ends(d.axis, d.x, d.z);
        let [cx, cz] = ends[end];
        let step = if end == 1 { 1.0 } else { -1.0 };
        let next = self.diagonal(
            d.x + step,
            d.z + if d.axis == DiagonalAxis::Dp {
                step
            } else {
                -step
            },
        );
        let axis_walls = self
            .edges
            .get(Axis::H, cx - 1.0, cz)
            .or(self.edges.get(Axis::H, cx, cz))
            .or(self.edges.get(Axis::V, cx, cz - 1.0))
            .or(self.edges.get(Axis::V, cx, cz));
        next.is_some_and(|n| n.axis == d.axis && n.kind == OpeningKind::Wall)
            && axis_walls.is_none()
            && self.diagonals_at(cx, cz).len() == 2
    }

    /// The mitred post where diagonals meet other walls (or end) at (x, z): each side dressed as the face it continues.
    fn mitred_post(&mut self, x: f64, z: f64) {
        let h = WALL_HEIGHT;
        let diags: Vec<(&DiagonalWall, P2)> = self
            .diagonals_at(x, z)
            .into_iter()
            .filter(|(d, _)| self.in_view(d.x, d.z))
            .collect();
        if diags.is_empty() {
            return;
        }
        let ours = diags
            .iter()
            .any(|(d, _)| self.diag_at.contains_key(&((d.z * self.w + d.x) as i64)))
            || self.drawn(Axis::H, x - 1.0, z)
            || self.drawn(Axis::H, x, z)
            || self.drawn(Axis::V, x, z - 1.0)
            || self.drawn(Axis::V, x, z);
        if self.standing_at.is_some() && !ours {
            return;
        }
        struct W {
            dir: P2,
            kind: EdgeKind,
            mask: u32,
            group: u8,
            height: f64,
        }
        let mut walls: Vec<W> = diags
            .iter()
            .map(|(d, dir)| W {
                dir: *dir,
                kind: match d.kind {
                    OpeningKind::Window => EdgeKind::Window,
                    _ => EdgeKind::Wall,
                },
                mask: Self::diag_mask(d),
                group: if d.axis == DiagonalAxis::Dp { 0 } else { 1 },
                height: if d.kind == OpeningKind::Wall && d.form.is_some_and(|f| f != 0.0) {
                    HALF_WALL_HEIGHT
                } else {
                    h
                },
            })
            .collect();
        for (dir, axis, ex, ez) in [
            ([-1.0, 0.0], Axis::H, x - 1.0, z),
            ([1.0, 0.0], Axis::H, x, z),
            ([0.0, -1.0], Axis::V, x, z - 1.0),
            ([0.0, 1.0], Axis::V, x, z),
        ] {
            if let Some(kind) = self.edges.get(axis, ex, ez) {
                walls.push(W {
                    dir,
                    kind,
                    mask: self.edge_mask(axis, ex, ez),
                    group: if axis == Axis::H { 0 } else { 1 },
                    height: self.height_of(axis, ex, ez),
                });
            }
        }
        walls.sort_by(|a, b| {
            by(
                pmath::atan2(a.dir[1], a.dir[0]),
                pmath::atan2(b.dir[1], b.dir[0]),
            )
        });
        let (mut mask_a, mut mask_b) = (LOOK::All, LOOK::All);
        for w in &walls {
            if w.group == 0 {
                mask_a &= w.mask;
            } else {
                mask_b &= w.mask;
            }
        }
        self.wall_geos(|g| {
            g.cutting(Cut::Clamp, mask_a, mask_b);
        });
        let dirs: Vec<P2> = walls.iter().map(|w| w.dir).collect();
        let mut outline: Vec<P2> = Vec::new();
        for p in post_outline([x, z], &dirs, T) {
            if outline
                .last()
                .is_none_or(|l| pmath::hypot(p[0] - l[0], p[1] - l[1]) > 1e-5)
            {
                outline.push(p);
            }
        }
        while outline.len() > 1
            && pmath::hypot(
                outline[0][0] - outline[outline.len() - 1][0],
                outline[0][1] - outline[outline.len() - 1][1],
            ) < 1e-5
        {
            outline.pop();
        }
        let top = walls
            .iter()
            .map(|w| w.height)
            .fold(f64::NEG_INFINITY, f64::max);
        let side_end = |outline: &[P2], k: usize| -> Option<usize> {
            let (p0, p1) = (outline[k], outline[(k + 1) % outline.len()]);
            let (mx, mz) = ((p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0);
            walls
                .iter()
                .position(|w| pmath::hypot(mx - x - w.dir[0] * T, mz - z - w.dir[1] * T) < 1e-4)
        };
        let mut free: Vec<bool> = (0..outline.len())
            .map(|k| side_end(&outline, k).is_none())
            .collect();
        {
            let m = outline.len();
            let twice: f64 = (0..m)
                .map(|k| {
                    outline[k][0] * outline[(k + 1) % m][1]
                        - outline[(k + 1) % m][0] * outline[k][1]
                })
                .sum();
            let mut cut: Vec<P2> = Vec::new();
            let mut cut_free: Vec<bool> = Vec::new();
            for k in 0..m {
                let (prev, at, next) = (outline[(k + m - 1) % m], outline[k], outline[(k + 1) % m]);
                let (lu, lv) = (
                    pmath::hypot(at[0] - prev[0], at[1] - prev[1]),
                    pmath::hypot(next[0] - at[0], next[1] - at[1]),
                );
                let u = [(at[0] - prev[0]) / lu, (at[1] - prev[1]) / lu];
                let v = [(next[0] - at[0]) / lv, (next[1] - at[1]) / lv];
                let convex = (u[0] * v[1] - u[1] * v[0]) * twice > 0.0;
                if free[(k + m - 1) % m]
                    && free[k]
                    && convex
                    && u[0] * v[0] + u[1] * v[1] <= 0.5
                    && lu > 3.0 * CHAMFER
                    && lv > 3.0 * CHAMFER
                {
                    cut.push([at[0] - u[0] * CHAMFER, at[1] - u[1] * CHAMFER]);
                    cut.push([at[0] + v[0] * CHAMFER, at[1] + v[1] * CHAMFER]);
                    cut_free.push(true);
                    cut_free.push(free[k]);
                } else {
                    cut.push(at);
                    cut_free.push(free[k]);
                }
            }
            outline = cut;
            free = cut_free;
        }
        self.wall_geos(|g| {
            g.sink_under(Some(top), CHAMFER);
        });
        self.capped(top, |t| eased_outline_top(t, &outline, [x, z], top, &free));
        for k in 0..outline.len() {
            let p0 = outline[k];
            let p1 = outline[(k + 1) % outline.len()];
            let flip = p1[0] < p0[0] - 1e-9 || ((p1[0] - p0[0]).abs() <= 1e-9 && p1[1] < p0[1]);
            let f = if flip {
                WallFrame::new(p1[0], p1[1], p0[0], p0[1])
            } else {
                WallFrame::new(p0[0], p0[1], p1[0], p1[1])
            };
            let ox = p1[1] - p0[1];
            let oz = -(p1[0] - p0[0]);
            let sign = if f.nx * ox + f.nz * oz > 0.0 {
                1.0
            } else {
                -1.0
            };
            let mx = (p0[0] + p1[0]) / 2.0;
            let mz = (p0[1] + p1[1]) / 2.0;
            let end = walls
                .iter()
                .find(|w| pmath::hypot(mx - x - w.dir[0] * T, mz - z - w.dir[1] * T) < 1e-4);
            if end.is_some_and(|e| e.kind == EdgeKind::Door) {
                f.face(
                    &mut self.trim,
                    0.0,
                    f.length,
                    0.0,
                    DOOR_HEIGHT,
                    0.0,
                    sign,
                    None,
                );
                continue;
            }
            let olh = pmath::hypot(ox, oz);
            let ol = if olh == 0.0 { 1.0 } else { olh };
            let r = match end {
                Some(e) => {
                    let [ux, uz] = e.dir;
                    let ra = self.room_p(
                        x + ux * (T + 0.15) - uz * 0.2,
                        z + uz * (T + 0.15) + ux * 0.2,
                    );
                    let rb = self.room_p(
                        x + ux * (T + 0.15) + uz * 0.2,
                        z + uz * (T + 0.15) - ux * 0.2,
                    );
                    if ra == 0.0 || rb == 0.0 { 0.0 } else { ra }
                }
                None => self.room_p(mx + (ox / ol) * 0.2, mz + (oz / ol) * 0.2),
            };
            self.face_g(
                &f,
                0.0,
                f.length,
                0.0,
                top,
                0.0,
                sign,
                r,
                0.0,
                None,
                if free[k] { CHAMFER } else { 0.0 },
            );
        }
        self.wall_geos(|g| {
            g.sink_under(None, 0.0);
        });
    }

    /// A doorway: casings on both faces, and a leaf hinged on a jamb (swinging, or sliding into the wall).
    fn doorway(
        &mut self,
        axis: Axis,
        x: f64,
        z: f64,
        mask: u32,
        flip: bool,
        style: Option<f64>,
        head: f64,
        run: Run,
        swings: bool,
    ) {
        let (first, last) = (run.index == 0.0, run.index == run.len - 1.0);
        let base = if axis == Axis::H { x } else { z };
        // A full-height wall on the door's end node, on the side `side` of its wall.
        let meets = |b: &Self, end: f64, side: f64| -> bool {
            let (cx, cz) = if axis == Axis::H {
                (x + end, if side < 0.0 { z - 1.0 } else { z })
            } else {
                (if side < 0.0 { x - 1.0 } else { x }, z + end)
            };
            let cross = if axis == Axis::H { Axis::V } else { Axis::H };
            let kind = b.edges.get(cross, cx, cz);
            (kind == Some(EdgeKind::Wall) || kind == Some(EdgeKind::Window))
                && b.height_of(cross, cx, cz) > HALF_WALL_HEIGHT
        };
        let normals: [V3; 2] = if axis == Axis::H {
            [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0]]
        } else {
            [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]]
        };
        for n in normals {
            let plane = if axis == Axis::H {
                z + n[2] * T
            } else {
                x + n[0] * T
            };
            let a0 = base + T;
            let a1 = base + 1.0 - T;
            let side = if (if axis == Axis::H { n[2] } else { n[0] }) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let (m0, m1) = (meets(self, 0.0, side), meets(self, 1.0, side));
            let l = lay_on(axis, plane, n);
            let t = &mut self.trim;
            t.cutting(Cut::Clamp, mask, LOOK::All);
            if first {
                cut_board(
                    t,
                    &l,
                    a0 - if m0 { 0.0 } else { 0.1 },
                    a0 + 0.01,
                    0.0,
                    head + 0.1,
                    0.022,
                    "a0 a1",
                    "",
                    None,
                );
            }
            if last {
                cut_board(
                    t,
                    &l,
                    a1 - 0.01,
                    a1 + if m1 { 0.0 } else { 0.1 },
                    0.0,
                    head + 0.1,
                    0.022,
                    "a0 a1",
                    "",
                    None,
                );
            }
            t.cutting(Cut::Hide, mask, LOOK::All);
            let (b0, b1) = (
                if first { a0 - 0.1 } else { base },
                if last { a1 + 0.1 } else { base + 1.0 },
            );
            board(
                t,
                &l,
                b0,
                b1,
                head,
                head + 0.12,
                0.024,
                &format!(
                    "y1{}{}",
                    if first { " a0" } else { "" },
                    if last { " a1" } else { "" }
                ),
                "",
                None,
                Some([b0, b1]),
            );
        }
        let outdoor_a = (if axis == Axis::H {
            self.room_p(x + 0.5, z - 0.25)
        } else {
            self.room_p(x - 0.25, z + 0.5)
        }) == 0.0;
        let outdoor_b = (if axis == Axis::H {
            self.room_p(x + 0.5, z + 0.25)
        } else {
            self.room_p(x + 0.25, z + 0.5)
        }) == 0.0;
        let front = outdoor_a != outdoor_b;
        let usual = if outdoor_a { 1.0 } else { -1.0 };
        let width = if run.len > 1.0 { 1.0 - T - 0.025 } else { FILL };
        let clear = 1.0 - T - (T + 0.01) - 0.01;
        let ahead = |into: f64| {
            if axis == Axis::H {
                self.edges.get(Axis::H, x, z + into).is_some()
            } else {
                self.edges.get(Axis::V, x + into, z).is_some()
            }
        };
        let hang = |far: bool, into: f64| -> Hung {
            let at = |l: f64| (if axis == Axis::H { z } else { x }) + into * (T + 0.01 + l);
            let hinge = if far {
                base + 1.0 - (if last { T } else { 0.0 }) - 0.02 - LEAF_T
            } else {
                base + (if run.len > 1.0 && last { 0.0 } else { T }) + 0.02
            };
            let jamb = if far { hinge + LEAF_T } else { hinge };
            let (lo, hi) = if far {
                (jamb - width, jamb)
            } else {
                (jamb, jamb + width)
            };
            let across = if far { -1.0 } else { 1.0 };
            let close = ((if axis == Axis::H { 1.0 } else { -1.0 }) * across * into * PI) / 2.0;
            let (from, to): (P2, P2) = if axis == Axis::H {
                ([hinge + LEAF_T / 2.0, at(0.0)], [jamb, z])
            } else {
                ([at(0.0), hinge + LEAF_T / 2.0], [x, jamb])
            };
            let pivot = turn_about(from, to, close);
            let line = |l: f64| -> P2 {
                if axis == Axis::H {
                    [hinge + LEAF_T / 2.0, at(l)]
                } else {
                    [at(l), hinge + LEAF_T / 2.0]
                }
            };
            let ahead = if run.len > 1.0 && ahead(into) {
                pmath::asin(1f64.min(clear / width)) / (PI / 2.0)
            } else {
                1.0
            };
            let (tx, tz) = tile_in_front(axis, x, z, into);
            let room = match self.obstacles_at(tx, tz) {
                Some(obs) => slant_clear(
                    [line(SLANT_SKIP), line(width)],
                    line(width - 0.095),
                    pivot,
                    close,
                    &obs,
                ),
                None => 1.0,
            };
            Hung {
                far,
                into,
                hinge,
                lo,
                hi,
                close,
                pivot,
                ahead,
                room,
            }
        };
        let usual_far = run.len > 1.0 && last;
        let best = |into: f64| -> Hung {
            let hung = hang(usual_far, into);
            if hung.room == 1.0 || (run.len > 1.0 && hung.room >= MIN_SWING) {
                return hung;
            }
            let other = hang(!usual_far, into);
            if other.room > hung.room { other } else { hung }
        };
        let reach = |h: &Hung| h.ahead.min(h.room);
        let sides = [
            best(if flip { -usual } else { usual }),
            best(if flip { usual } else { -usual }),
        ];
        let (a, b) = (reach(&sides[0]), reach(&sides[1]));
        let hung = if b > a { sides[1] } else { sides[0] };
        let opens = a.max(b);
        let Hung {
            far,
            into,
            hinge,
            lo,
            hi,
            close,
            pivot,
            ..
        } = hung;
        let at = move |l: f64| (if axis == Axis::H { z } else { x }) + into * (T + 0.01 + l);
        let mut slide: Option<[f64; 2]> = None;
        let mut leaf_mask = mask;
        if opens < SLIDE_BELOW {
            let ends: Vec<f64> = if run.len > 1.0 {
                vec![if first { -1.0 } else { 1.0 }]
            } else if far {
                vec![1.0, -1.0]
            } else {
                vec![-1.0, 1.0]
            };
            for end in ends {
                let Some(wall) = self.pocket(axis, x, z, run, end) else {
                    continue;
                };
                let by = if end < 0.0 {
                    run.start + T - hi + POCKET_SHOW
                } else {
                    run.start + run.len - T - lo - POCKET_SHOW
                };
                slide = Some(if axis == Axis::H {
                    [by, 0.0]
                } else {
                    [0.0, by]
                });
                leaf_mask = mask | wall;
                break;
            }
        }
        if slide.is_none() && opens < MIN_SWING {
            return;
        }
        let room_on = |side: f64| {
            if axis == Axis::H {
                self.room_p(x + 0.5, z + side * 0.25)
            } else {
                self.room_p(x + side * 0.25, z + 0.5)
            }
        };
        let inside = {
            let r = room_on(into);
            if r != 0.0 { r } else { room_on(-into) }
        };
        let own = swings.then(|| {
            self.swinging.push(Swinging {
                spec: SwingSpec {
                    hinge: pivot,
                    centre: if axis == Axis::H {
                        [x + 0.5, z]
                    } else {
                        [x, z + 0.5]
                    },
                    axis: if axis == Axis::H {
                        DoorAxis::H
                    } else {
                        DoorAxis::V
                    },
                    close,
                    opens,
                    front,
                    room: inside,
                    slide,
                },
                trim: {
                    let mut g = Geo::new();
                    g.color(TRIM, 1.0);
                    g
                },
                wood: Geo::new(),
                glass: Geo::new(),
            });
            self.swinging.len() - 1
        });
        let turn = if own.is_some() { 0.0 } else { close };
        let [ox, oz] = turn_y(
            if axis == Axis::H {
                [hinge, z]
            } else {
                [x, hinge]
            },
            pivot,
            turn,
        );
        let [ux, uz] = turn_y(
            if axis == Axis::H {
                [1.0, 0.0]
            } else {
                [0.0, 1.0]
            },
            [0.0, 0.0],
            turn,
        );
        let f = WallFrame::new(ox, oz, ox + ux, oz + uz);
        let out = move |l: f64| (if axis == Axis::H { into } else { -into }) * (T + 0.01 + l);
        let bx =
            |g: &mut Geo, s0: f64, s1: f64, y0: f64, y1: f64, l0: f64, l1: f64, every: bool| {
                if turn != 0.0 {
                    return f.r#box(
                        g,
                        s0,
                        s1,
                        y0,
                        y1,
                        out(l0).min(out(l1)),
                        out(l0).max(out(l1)),
                        "",
                        every,
                    );
                }
                let (p0, p1) = (at(l0).min(at(l1)), at(l0).max(at(l1)));
                if axis == Axis::H {
                    g.r#box(hinge + s0, y0, p0, hinge + s1, y1, p1, "", every);
                } else {
                    g.r#box(p0, y0, hinge + s0, p1, y1, hinge + s1, "", every);
                }
            };
        let pat = |s: f64, y: f64, l: f64| -> V3 {
            if turn != 0.0 {
                f.at(s, y, out(l))
            } else if axis == Axis::H {
                [hinge + s, y, at(l)]
            } else {
                [at(l), y, hinge + s]
            }
        };
        let pane = |g: &mut Geo, y0: f64, y1: f64, l0: f64, l1: f64| {
            let a = LEAF_T / 2.0;
            let pts = [
                f.at(a, y0, out(l0)),
                f.at(a, y0, out(l1)),
                f.at(a, y1, out(l1)),
                f.at(a, y1, out(l0)),
            ];
            g.poly(&pts, [f.ux, 0.0, f.uz], None, None, None);
            let back = [pts[3], pts[2], pts[1], pts[0]];
            g.poly(&back, [-f.ux, 0.0, -f.uz], None, None, None);
        };
        let put = Put {
            bx: &bx,
            at: &pat,
            pane: &pane,
        };
        let looks = &self.planner.looks;
        let (trim, wood, glass) = match own {
            Some(i) => {
                let s = &mut self.swinging[i];
                (&mut s.trim, &mut s.wood, &mut s.glass)
            }
            None => (
                &mut self.trim,
                &mut self.covered[WOOD],
                self.glass_by_room.entry(inside as i64, Geo::new),
            ),
        };
        leaf(
            looks,
            style,
            front,
            &self.scheme,
            leaf_mask,
            head,
            trim,
            wood,
            glass,
            &put,
            width,
        );
    }
}
