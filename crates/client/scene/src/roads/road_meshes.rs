//! A town's roads as they are drawn (engine-neutral).
//!
//! The road surface, and along both sides of a street or lane a sidewalk with its kerb and a gutter's shade, following the
//! road round its bends (a country road has none). Where roads meet (`junctions`) a pad of asphalt joins them with a kerb
//! return round each corner, the sidewalks turning the corners on it, white stop lines and crosswalks on its arms;
//! elsewhere a sidewalk stops at the edge of a road across it. A dead end gets a turning circle with the sidewalk round it.
//! `Kerb` walks a road's side by distance along it, for what stands on the sidewalk (`street`).
//!
//! Older towns have straight streets along x (`WorldMeta.streets`): drawn as roads the same way (`town_roads`).
//!
//! Nothing is cached (a town's roads, its tiles, its stops): each call works its answer
//! out again and the caller keeps what it wants kept.

use super::land_surface::{Levels, levels_of};
use super::markings::{PAINT, junction_stretches, paint_finish, road_markings};
use super::motorway::{DeckLevels, deck_levels, low_decks, without};
use super::paving::{STREET_LOOK, asphalt_vary, carriageway, repair, tint1};
use crate::geometry::{Geo, MeshData, MeshOptions, V3};
use client_base::noise::value_noise;
use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, WorldMeta};
use client_base::protocol_world::WorldStructure;
use client_base::road_kinds::{is_separated, kind_info};
use client_worldgen::junctions::{
    ArmPlan, CornerPlan, JunctionCuts, JunctionPlan, KERB_RETURN, carriageway as kerb_to_kerb,
    has_sidewalks, junctions_of, offset_meet, turned_back, turned_on,
};
use client_worldgen::roads_basics::SIDEWALK;
use client_worldgen::roads_index::{RoadIndex, bridge_spans};
use client_worldgen::roads_shapes::{raster_roads, road_ends, trim_joins};
use std::borrow::Cow;

type Pt = [f64; 2];
type Pt2 = [f64; 2];

/// The kerb's width, and the levels of the sidewalk, the kerb and the road: the kerb 75 mm over the road, a real
/// kerb's least.
pub const KERB: f64 = 0.14;
pub const WALK_Y: f64 = 0.072;
pub const KERB_Y: f64 = 0.087;
pub const ROAD_Y: f64 = 0.012;
/// How high the road markings lie over the road (m).
pub const MARK_Y: f64 = ROAD_Y + 0.004;
/// On a land the town follows (`RoadLevels`): how far below the road's surface a sidewalk's outer edge reaches (m).
pub const WALK_LIP: f64 = 0.08;
/// How far apart (m) at most the road's heights are taken along it (the surface's own step).
const LEVEL_STEP: f64 = 2.0;

/// The heights a town's roads climb to on a land it follows: a road's surface `s` m along it, a junction's one height.
/// None (the caller's `Option`): every road at 0, as ever.
pub trait RoadLevels {
    fn road(&self, road: &RoadPlan, s: f64) -> f64;
    fn junction(&self, x: f64, z: f64) -> f64;
}

/// Road markings (m): a stop line's width, a crosswalk's stripes and the gaps between them, and how far in from the kerbs they keep.
const STOP_LINE: f64 = 0.3;
const STRIPE: f64 = 0.5;
const STRIPE_GAP: f64 = 0.5;
const MARK_IN: f64 = 0.15;
/// The course of kerb stones along the back of a sidewalk, by the lots (m wide).
const BACK_COURSE: f64 = 0.12;
/// How far a dead end's turning circle reaches past the lane's kerbs (m).
const TURNING: f64 = 2.4;

/// A box on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The town's road mesh (`town_road_mesh`): its surface, and its markings and sidewalks where it has any.
pub struct RoadMeshData {
    pub surface: MeshData,
    pub marks: Option<MeshData>,
    /// The sidewalks and kerbs (vertex colours, `material.sidewalk`): the menus' street draws them over its whole town.
    pub walk: Option<MeshData>,
}

/// The heights a world's roads are drawn at: the built surface's on a land the town follows, else a road raised over
/// another climbing to its deck on its own (`deck_levels`).
pub enum WorldLevels<'a> {
    Built(Levels<'a>),
    Deck(DeckLevels<'a>),
}

impl RoadLevels for WorldLevels<'_> {
    fn road(&self, road: &RoadPlan, s: f64) -> f64 {
        match self {
            WorldLevels::Built(l) => l.road(road, s),
            WorldLevels::Deck(l) => l.road(road, s),
        }
    }
    fn junction(&self, x: f64, z: f64) -> f64 {
        match self {
            WorldLevels::Built(l) => l.junction(x, z),
            WorldLevels::Deck(l) => l.junction(x, z),
        }
    }
}

/// `levels_of(world, roads)` or else `deck_levels(roads)`.
pub fn world_levels<'a>(
    world: &'a WorldStructure,
    roads: &'a [RoadPlan],
) -> Option<WorldLevels<'a>> {
    match levels_of(world, roads) {
        Some(l) => Some(WorldLevels::Built(l)),
        None => deck_levels(roads).map(WorldLevels::Deck),
    }
}

/// The surface heights of `world`'s roads, for something drawn along one of them (step 2's outline round the road picked):
/// for the line of a road the world has (the same points), its road's surface (m) `s` m along it, on its decks too.
pub struct RoadHeights<'a> {
    roads: &'a [RoadPlan],
    levels: WorldLevels<'a>,
}

impl RoadHeights<'_> {
    /// The road with these points (within a centimetre), and its surface at `s`; None for any other line.
    pub fn of(&self, points: &[Pt]) -> Option<impl Fn(f64) -> f64 + '_> {
        let same = |r: &RoadPlan| {
            r.points.len() == points.len()
                && r.points
                    .iter()
                    .zip(points)
                    .all(|(a, b)| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01)
        };
        let road = self.roads.iter().find(|r| same(r))?;
        Some(move |s: f64| self.levels.road(road, s) + ROAD_Y)
    }
}

/// `road_heights_of`: None where the world's roads are all at 0.
pub fn road_heights_of(world: &WorldStructure) -> Option<RoadHeights<'_>> {
    let roads = world.meta.as_ref()?.roads.as_deref().unwrap_or(&[]);
    if roads.is_empty() {
        return None;
    }
    world_levels(world, roads).map(|levels| RoadHeights { roads, levels })
}

/// The whole town's road surface and markings as the menus' overview draws them: the junctions' pads with the road, worn
/// between the kerbs as the game's street is (`paving.rs`).
pub fn town_road_mesh(world: &WorldStructure) -> RoadMeshData {
    let roads = town_roads(world);
    // (On a land the town follows, climbing with it; elsewhere a road raised over another climbing to its deck on its own.)
    let levels = world_levels(world, &roads);
    let built = matches!(levels, Some(WorldLevels::Built(_)));
    // (A motorway's carriageway and a ramp worn from edge to edge, as the street wears them.)
    let worn = |ri: usize| {
        if is_separated(roads[ri].kind) {
            kerb_to_kerb(&roads[ri]) / 2.0
        } else {
            roads[ri].width / 2.0 - SIDEWALK
        }
    };
    let junctions = junctions_of(world, &roads);
    let into = RoadMeshes {
        marks: Some(Geo::new()),
        ..RoadMeshes::new()
    };
    let lv = levels.as_ref().map(|l| l as &dyn RoadLevels);
    let RoadMeshes { surface, marks, .. } = road_meshes(
        &roads,
        None,
        0.0,
        into,
        Parts::Surface,
        &junctions,
        Some(&worn),
        lv,
    );
    let mut marks = marks;
    // The overpasses and the motorways' barriers, plainly, in the markings' plain finish.
    if let Some(m) = marks.as_mut() {
        low_decks(m, &roads, lv, !built, &bridge_spans);
    }
    // (The sidewalks too: the menus draw the town's street whole, its pavements a
    // light band each side of the asphalt from up there.)
    let RoadMeshes { walk, .. } = road_meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Sidewalks,
        &junctions,
        None,
        lv,
    );
    let opt = MeshOptions {
        colors: true,
        cut: false,
    };
    RoadMeshData {
        surface: surface.mesh_data(opt),
        marks: marks.filter(|m| !m.empty()).map(|m| m.mesh_data(opt)),
        walk: (!walk.empty()).then(|| walk.mesh_data(opt)),
    }
}

/// A bridge's or a causeway's deck (`RoadPlan.bridge`): the stretch of `road` from its span's first arc length to its last,
/// as points along its middle. None: no bridge, or one shorter than a centimetre.
pub fn bridge_deck(road: &RoadPlan) -> Option<Vec<Pt>> {
    road.bridge?;
    let mut only = road.clone();
    only.bridges = None;
    let span = *bridge_spans(&only).first()?;
    Some(client_worldgen::roads_index::stretch_of(
        road, span[0], span[1],
    ))
}

/// The town's roads: its own, or an older town's straight streets as roads.
pub fn town_roads(world: &WorldStructure) -> Cow<'_, [RoadPlan]> {
    town_roads_of(world.meta.as_ref())
}

/// `town_roads` of a world's `meta` alone (the sound's ground reads no more of the world).
pub fn town_roads_of(meta: Option<&WorldMeta>) -> Cow<'_, [RoadPlan]> {
    let Some(meta) = meta else {
        return Cow::Owned(Vec::new());
    };
    if let Some(r) = &meta.roads {
        return Cow::Borrowed(r);
    }
    Cow::Owned(
        meta.streets
            .iter()
            .flatten()
            .filter(|s| s.w >= s.d)
            .map(|s| RoadPlan {
                points: vec![[s.x, s.z + s.d / 2.0], [s.x + s.w, s.z + s.d / 2.0]],
                width: s.d,
                ends: [RoadEnd::Out, RoadEnd::Out],
                name: None,
                lots: None,
                island: None,
                kind: None,
                area: None,
                bridge: None,
                bridges: None,
                oneway: None,
                raised: None,
                crosses: None,
            })
            .collect(),
    )
}

/// A way out of town: where a road leaves it, and the way out (a unit direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TownExit {
    pub x: f64,
    pub z: f64,
    pub dx: f64,
    pub dz: f64,
}

/// Where the town's roads lead out of it, each with its way out: their `out` ends (an older town: both ends of its middle
/// street, where its country roads begin).
pub fn town_exits(world: &WorldStructure) -> Vec<TownExit> {
    let Some(meta) = world.meta.as_ref() else {
        return Vec::new();
    };
    let Some(roads) = &meta.roads else {
        let mut streets = town_roads(world).into_owned();
        streets.sort_by(|a, b| {
            a.points[0][1]
                .partial_cmp(&b.points[0][1])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if streets.is_empty() {
            return Vec::new();
        }
        let main = &streets[((streets.len() - 1) as f64 / 2.0).floor() as usize];
        let z = main.points[0][1];
        return vec![
            TownExit {
                x: 0.0,
                z,
                dx: -1.0,
                dz: 0.0,
            },
            TownExit {
                x: world.width,
                z,
                dx: 1.0,
                dz: 0.0,
            },
        ];
    };
    road_ends(roads)
        .into_iter()
        .map(|e| TownExit {
            x: e.x,
            z: e.z,
            dx: e.dx,
            dz: e.dz,
        })
        .collect()
}

/// Tiles of a `w` x `d` town a road's surface or sidewalk covers (1), else 0.
pub fn road_tiles(roads: &[RoadPlan], w: usize, d: usize) -> Vec<u8> {
    let mut out = raster_roads(roads.iter(), w, d, &|r| r.width / 2.0, 0.0, None, None);
    for r in roads {
        // A dead end's turning circle.
        for [cx, cz, rr] in dead_ends(r) {
            let z0 = f64::max(0.0, (cz - rr - SIDEWALK).floor()) as usize;
            let z1 = f64::min(d as f64 - 1.0, (cz + rr + SIDEWALK).ceil());
            let x0 = f64::max(0.0, (cx - rr - SIDEWALK).floor()) as usize;
            let x1 = f64::min(w as f64 - 1.0, (cx + rr + SIDEWALK).ceil());
            let mut z = z0;
            while (z as f64) <= z1 {
                let mut x = x0;
                while (x as f64) <= x1 {
                    if pmath::hypot(x as f64 + 0.5 - cx, z as f64 + 0.5 - cz) < rr + SIDEWALK {
                        out[z * w + x] = 1;
                    }
                    x += 1;
                }
                z += 1;
            }
        }
    }
    out
}

/// A road's points, each with its left (the direction along it, x, z turned a quarter: (z, -x)), mitred at bends.
#[derive(Clone, Copy, Debug)]
struct Frame {
    p: Pt,
    /// The left, scaled so offset lines keep their distance through a bend.
    n: Pt,
    /// Arc length.
    s: f64,
}

/// Where along `road` (arc lengths, m, from its start) its surface's heights are taken on a land its town follows: at its
/// points, and evenly between two further apart than `LEVEL_STEP`.
pub fn level_stops(road: &RoadPlan) -> Vec<f64> {
    let mut out = Vec::new();
    let pts = &road.points;
    let mut s = 0.0;
    for i in 0..pts.len() {
        if i > 0 {
            let len = pmath::hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
            let n = (len / LEVEL_STEP - 1e-6).ceil();
            let mut k = 1.0;
            while k < n {
                out.push(s + (len * k) / n);
                k += 1.0;
            }
            s += len;
        }
        out.push(s);
    }
    out
}

/// `road`'s frames (`frames_of`), and on a land its town follows (`levels`) one at least every `LEVEL_STEP` m between them
/// (the same line, more points: its heights are taken at each), with the road's height at each.
fn leveled_frames(
    road: &RoadPlan,
    levels: Option<&dyn RoadLevels>,
) -> (Vec<Frame>, Option<Vec<f64>>) {
    let plain = frames_of(road);
    let Some(levels) = levels.filter(|_| plain.len() >= 2) else {
        return (plain, None);
    };
    let mut frames = vec![plain[0]];
    for i in 0..plain.len() - 1 {
        let (a, b) = (plain[i], plain[i + 1]);
        let len = b.s - a.s;
        let n = (len / LEVEL_STEP - 1e-6).ceil();
        if n > 1.0 {
            let l = pmath::hypot(b.p[0] - a.p[0], b.p[1] - a.p[1]);
            let l = if l == 0.0 { 1.0 } else { l };
            let t = [(b.p[0] - a.p[0]) / l, (b.p[1] - a.p[1]) / l];
            let mut k = 1.0;
            while k < n {
                let f = k / n;
                frames.push(Frame {
                    p: [
                        a.p[0] + (b.p[0] - a.p[0]) * f,
                        a.p[1] + (b.p[1] - a.p[1]) * f,
                    ],
                    n: [t[1], -t[0]],
                    s: a.s + len * f,
                });
                k += 1.0;
            }
        }
        frames.push(b);
    }
    let ys = frames.iter().map(|f| levels.road(road, f.s)).collect();
    (frames, Some(ys))
}

fn frames_of(road: &RoadPlan) -> Vec<Frame> {
    let pts = &road.points;
    let closed = road.ends[0] == RoadEnd::Loop && pts.len() > 2;
    let seg = |i: usize| -> Pt {
        let (a, b) = (pts[i], pts[i + 1]);
        let l = pmath::hypot(b[0] - a[0], b[1] - a[1]);
        let l = if l == 0.0 { 1.0 } else { l };
        [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
    };
    let mut s = 0.0;
    let last = pts.len() - 1;
    (0..pts.len())
        .map(|i| {
            let p = pts[i];
            if i > 0 {
                s += pmath::hypot(p[0] - pts[i - 1][0], p[1] - pts[i - 1][1]);
            }
            let before = if i > 0 {
                seg(i - 1)
            } else if closed {
                seg(last - 1)
            } else {
                seg(0)
            };
            let after = if i < last {
                seg(i)
            } else if closed {
                seg(0)
            } else {
                seg(last - 1)
            };
            let (tx, tz) = (before[0] + after[0], before[1] + after[1]);
            let l = pmath::hypot(tx, tz);
            let l = if l == 0.0 { 1.0 } else { l };
            let t = [tx / l, tz / l];
            // The mitre: 1 / cos(half the turn), kept sane at sharp turns.
            let k = f64::min(2.0, 1.0 / f64::max(0.5, t[0] * after[0] + t[1] * after[1]));
            Frame {
                p,
                n: [t[1] * k, -t[0] * k],
                s,
            }
        })
        .collect()
}

/// One side of a road, by distance along it (`s`) and in from the sidewalk's outer edge (`d`): where things on the
/// sidewalk stand, and which way they face the road.
pub struct Kerb<'a> {
    pub length: f64,
    pub road: &'a RoadPlan,
    pub index: usize,
    /// +1: the road's left (looking along it), -1: its right.
    pub side: i8,
    frames: Vec<Frame>,
    /// The road's turning circles (`dead_ends`).
    ends: Vec<[f64; 3]>,
    /// The roads (this one at `index`) whose surfaces stop a sidewalk, country roads among them.
    others: &'a RoadIndex<'a>,
    /// Where the junctions' corners stop it.
    cuts: &'a JunctionCuts,
}

impl<'a> Kerb<'a> {
    pub fn new(
        road: &'a RoadPlan,
        index: usize,
        side: i8,
        others: &'a RoadIndex<'a>,
        cuts: &'a JunctionCuts,
    ) -> Self {
        let frames = frames_of(road);
        let length = frames[frames.len() - 1].s;
        Kerb {
            length,
            road,
            index,
            side,
            frames,
            ends: dead_ends(road),
            others,
            cuts,
        }
    }

    fn frame_at(&self, s: f64) -> (Pt, Pt) {
        let f = &self.frames;
        // The last frame at or before `s` (arc lengths only grow).
        let (mut lo, mut hi) = (0usize, f.len() - 2);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if f[mid].s <= s {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let i = lo;
        let den = f[i + 1].s - f[i].s;
        let u = f64::max(
            0.0,
            f64::min(1.0, (s - f[i].s) / if den == 0.0 { 1.0 } else { den }),
        );
        let (a, b) = (f[i].p, f[i + 1].p);
        let (tx, tz) = (b[0] - a[0], b[1] - a[1]);
        let l = pmath::hypot(tx, tz);
        let l = if l == 0.0 { 1.0 } else { l };
        ([a[0] + tx * u, a[1] + tz * u], [tx / l, tz / l])
    }

    /// The point `d` m in from the sidewalk's outer edge (towards the road's middle; less than 0: out on the verge) at `s`.
    pub fn at(&self, s: f64, d: f64) -> Pt {
        let (p, t) = self.frame_at(s);
        let off = (self.road.width / 2.0 - d) * f64::from(self.side);
        [p[0] + t[1] * off, p[1] - t[0] * off]
    }

    /// Yaw of a thing at `s` facing the road (its +z towards the road's middle).
    pub fn yaw(&self, s: f64) -> f64 {
        let (_, t) = self.frame_at(s);
        // Towards the middle: the right of the way along on the left side, its left on the right.
        let sd = f64::from(self.side);
        pmath::atan2(-t[1] * sd, t[0] * sd)
    }

    /// Arc length along the road nearest (x, z).
    pub fn along(&self, x: f64, z: f64) -> f64 {
        self.others.along(self.index, x, z)
    }

    /// Whether the sidewalk runs at `s` (not cut by a road it meets, not in a turning circle).
    pub fn open(&self, s: f64) -> bool {
        let [x, z] = self.at(s, (SIDEWALK - KERB) / 2.0);
        !sidewalk_cut(self.others, self.index, &self.ends, self.cuts, x, z)
    }

    /// Whether a point is in the turning circle at a dead end of this road.
    pub fn in_turning(&self, x: f64, z: f64) -> bool {
        in_turning(&self.ends, x, z, 0.0)
    }
}

/// Whether a point is in one of a road's turning circles (`dead_ends`), sidewalk and all (and `grow` m round).
fn in_turning(ends: &[[f64; 3]], x: f64, z: f64, grow: f64) -> bool {
    ends.iter()
        .any(|[cx, cz, r]| pmath::hypot(x - cx, z - cz) < r + SIDEWALK + grow)
}

/// Whether road `ri`'s sidewalk is cut at a point across its middle: another road runs there (a country road too), a
/// junction's corner turns there (`cuts`), or it is in one of the road's turning circles (`ends`).
fn sidewalk_cut(
    index: &RoadIndex,
    ri: usize,
    ends: &[[f64; 3]],
    cuts: &JunctionCuts,
    x: f64,
    z: f64,
) -> bool {
    index.on_road(x, z, 0.2, Some(ri)) || cuts.cut(x, z) || in_turning(ends, x, z, 0.0)
}

/// Of a town's roads, those that stop a sidewalk where they meet or cross a street or lane: the streets and lanes (those
/// with sidewalks: the first, in their order), then its country roads, each begun at the kerb of the road it joins: one
/// ending on a street's middle line stops only the sidewalk on its own side. Trails stop none.
pub fn walk_stops(roads: &[RoadPlan]) -> Vec<RoadPlan> {
    let cars: Vec<RoadPlan> = roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let trimmed = trim_joins(&cars);
    let mut out: Vec<RoadPlan> = cars
        .iter()
        .filter(|r| has_sidewalks(Some(r)))
        .cloned()
        .collect();
    out.extend(
        trimmed
            .iter()
            .enumerate()
            .filter(|(i, _)| cars[*i].kind == Some(RoadKind::Country))
            .map(|(_, r)| r.clone()),
    );
    out
}

/// A road's turning circles: their middles and radii (to the kerb).
fn dead_ends(road: &RoadPlan) -> Vec<[f64; 3]> {
    let r = road.width / 2.0 - SIDEWALK + TURNING;
    let mut out = Vec::new();
    if road.ends[1] == RoadEnd::Dead {
        let p = road.points[road.points.len() - 1];
        out.push([p[0], p[1], r]);
    }
    if road.ends[0] == RoadEnd::Dead {
        out.push([road.points[0][0], road.points[0][1], r]);
    }
    out
}

/// What is drawn of the roads: their surface, and the sidewalks and kerbs (vertex colours) with the gutters' shade; the
/// markings (vertex colours: `PAINT`), if asked for; an avenue's median's grass (`median`), if asked for.
pub struct RoadMeshes {
    pub surface: Geo,
    pub walk: Geo,
    pub shadows: Geo,
    pub marks: Option<Geo>,
    pub median: Option<Geo>,
}

impl RoadMeshes {
    /// Empty meshes: no markings and no median (give them to ask for them).
    pub fn new() -> RoadMeshes {
        let mut shadows = Geo::new();
        shadows.color("#000000", 1.0);
        RoadMeshes {
            surface: Geo::new(),
            walk: Geo::new(),
            shadows,
            marks: None,
            median: None,
        }
    }
}

impl Default for RoadMeshes {
    fn default() -> Self {
        RoadMeshes::new()
    }
}

/// What `road_meshes` draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parts {
    Both,
    Surface,
    Sidewalks,
}

/// How far from another road a road's wear begins to even out (m).
const JUNCTION_FADE: f64 = 4.5;

/// The roads' surfaces, sidewalks, kerbs and gutters, only near `clip` (grown by `margin`) when given: the road surface
/// under the sidewalks too, the sidewalks on top (added to `into`'s meshes; `parts`: only the surface, or only the
/// sidewalks, kerbs and gutters). The `junctions`: their pads with the surface, their corners' sidewalks with the sidewalks,
/// their markings with the surface into `into.marks` if given. Only streets and lanes have sidewalks: a country road among
/// `roads` only stops theirs.
///
/// `worn`: the half width of road `ri`'s carriageway (m) if its asphalt is toned by vertex (worn, and patched between
/// kerbs: `paving.rs`); 0 or none: one plain quad a stretch. With it, the junctions' pads are toned too. `levels`: on a
/// land the town follows, the heights its roads and junctions climb to; the sidewalks' outer edges reach `WALK_LIP` below them.
#[allow(clippy::too_many_lines)]
pub fn road_meshes(
    roads: &[RoadPlan],
    clip: Option<Box>,
    margin: f64,
    into: RoadMeshes,
    parts: Parts,
    junctions: &[JunctionPlan],
    worn: Option<&dyn Fn(usize) -> f64>,
    levels: Option<&dyn RoadLevels>,
) -> RoadMeshes {
    let (with_surface, with_sidewalks) = (parts != Parts::Sidewalks, parts != Parts::Surface);
    let RoadMeshes {
        mut surface,
        mut walk,
        mut shadows,
        marks,
        median: median_into,
    } = into;
    let mut marks = marks;
    let mut median_geo = median_into;
    let index = RoadIndex::new(roads);
    let cuts = JunctionCuts::of(junctions);
    let near = |x: f64, z: f64, r: f64| {
        clip.is_none_or(|c| {
            x > c.x - margin - r
                && x < c.x + c.w + margin + r
                && z > c.z - margin - r
                && z < c.z + c.d + margin + r
        })
    };
    let up: V3 = [0.0, 1.0, 0.0];
    let lk = &*STREET_LOOK;
    for (ri, road) in roads.iter().enumerate() {
        let walks = with_sidewalks && has_sidewalks(Some(road));
        let (frames, ys) = leveled_frames(road, levels);
        let half = road.width / 2.0;
        let ends = dead_ends(road);
        // An avenue's median, kerbed, cut where its junctions are (`junction_stretches`).
        let median = if with_sidewalks {
            kind_info(road.kind).median
        } else {
            0.0
        };
        let median_cuts = if median != 0.0 {
            let raw = junction_stretches(road, junctions, None);
            let mut merged: Vec<[f64; 2]> = Vec::with_capacity(raw.len());
            for [a, b] in raw {
                if let Some(last) = merged.last_mut()
                    && a - last[1] < 6.0
                {
                    last[1] = last[1].max(b);
                } else {
                    merged.push([a, b]);
                }
            }
            merged
        } else {
            Vec::new()
        };
        // The road's height at frame `i`, `t` of the way on to the next (0 without levels).
        let y_of = |i: usize, t: f64| -> f64 {
            match &ys {
                Some(ys) => {
                    ys[i]
                        + if t > 0.0 {
                            (ys[i + 1] - ys[i]) * t
                        } else {
                            0.0
                        }
                }
                None => 0.0,
            }
        };
        // How far below the road the sidewalk's outer edge reaches.
        let lip = if ys.is_some() { -WALK_LIP } else { 0.0 };
        // A point `off` m left of the middle (right when below 0) at frame `i`, `y` up.
        let pf = |i: usize, off: f64, y: f64| -> V3 {
            [
                frames[i].p[0] + frames[i].n[0] * off,
                y + y_of(i, 0.0),
                frames[i].p[1] + frames[i].n[1] * off,
            ]
        };
        let pad_arms = pad_arms_of(ri, junctions);
        for i in 0..frames.len().saturating_sub(1) {
            let (mx, mz) = (
                (frames[i].p[0] + frames[i + 1].p[0]) / 2.0,
                (frames[i].p[1] + frames[i + 1].p[1]) / 2.0,
            );
            if !near(mx, mz, half) {
                continue;
            }
            let lane = if with_surface {
                worn.map_or(0.0, |f| f(ri))
            } else {
                0.0
            };
            if with_surface && lane == 0.0 {
                let raw = [
                    pf(i, half, 0.0),
                    pf(i + 1, half, 0.0),
                    pf(i + 1, -half, 0.0),
                    pf(i, -half, 0.0),
                ];
                let clear: [Option<f64>; 4] =
                    std::array::from_fn(|k| pad_clearance(&pad_arms, raw[k][0], raw[k][2]));
                if let Some(pts) = pad_dropped(&raw, &clear) {
                    surface.poly(&pts, up, None, None, None);
                }
            }
            if lane != 0.0 {
                // Worn asphalt: rows 4 m along, toned across where wheels run and where they don't.
                let (a, b) = (frames[i], frames[i + 1]);
                let at = |t: f64, off: f64, y: f64| -> V3 {
                    // (Across as the sidewalks are laid, `q` below: the wear keeps its distance from the kerbs round a bend.)
                    let (nx, nz) = (
                        a.n[0] + (b.n[0] - a.n[0]) * t,
                        a.n[1] + (b.n[1] - a.n[1]) * t,
                    );
                    let l = if off.abs() < half - 1e-6 {
                        pmath::hypot(nx, nz)
                    } else {
                        1.0
                    };
                    let l = if l == 0.0 { 1.0 } else { l };
                    [
                        a.p[0] + (b.p[0] - a.p[0]) * t + (nx / l) * off,
                        y + y_of(i, t),
                        a.p[1] + (b.p[1] - a.p[1]) * t + (nz / l) * off,
                    ]
                };
                let band = carriageway(lane);
                let mut offs: Vec<f64> = vec![-half];
                offs.extend(&band.at);
                offs.push(half);
                let offs: Vec<f64> = offs
                    .iter()
                    .enumerate()
                    .filter(|(k, o)| *k == 0 || **o - offs[k - 1] > 0.05)
                    .map(|(_, o)| *o)
                    .collect();
                // (A road without kerbs is a country road: longer rows, no repairs.)
                let kerbed = lane < half - 0.01;
                // Where another road or junction pad meets or crosses this one the wear across it fades into one even tone, the same on both roads.
                let pad_near = pad_clearance(&pad_arms, mx, mz);
                let meets =
                    index.on_road(mx, mz, (b.s - a.s) / 2.0 + half + JUNCTION_FADE, Some(ri))
                        || pad_near.is_some_and(|d| d <= (b.s - a.s) / 2.0 + JUNCTION_FADE);
                let rows = f64::max(
                    1.0,
                    client_base::js::round(
                        (b.s - a.s)
                            / if meets {
                                2.0
                            } else if kerbed {
                                4.0
                            } else {
                                8.0
                            },
                    ),
                ) as usize;
                let k0 = client_base::js::round(a.s / 4.0);
                let fade = |d: f64| -> f64 {
                    if d <= 0.0 {
                        1.0
                    } else if d <= JUNCTION_FADE / 3.0 {
                        0.7
                    } else if d <= (JUNCTION_FADE * 2.0) / 3.0 {
                        0.4
                    } else if d <= JUNCTION_FADE {
                        0.15
                    } else {
                        0.0
                    }
                };
                let tone_at = |t: f64, off: f64, d_pad: Option<f64>| -> V3 {
                    let [x, _, z] = at(t, off, 0.0);
                    let mut even = 0.0_f64;
                    if meets {
                        even = if index.on_road(x, z, 0.0, Some(ri)) {
                            1.0
                        } else if index.on_road(x, z, JUNCTION_FADE / 3.0, Some(ri)) {
                            0.7
                        } else if index.on_road(x, z, (JUNCTION_FADE * 2.0) / 3.0, Some(ri)) {
                            0.4
                        } else if index.on_road(x, z, JUNCTION_FADE, Some(ri)) {
                            0.15
                        } else {
                            0.0
                        };
                        if let Some(d_pad) = d_pad {
                            even = even.max(fade(d_pad));
                        }
                    }
                    let tone = band.tone(off);
                    tint1((tone + (lk.junction - tone) * even) * asphalt_vary(x, z))
                };
                for k in 0..rows {
                    let (t0, t1) = (k as f64 / rows as f64, (k + 1) as f64 / rows as f64);
                    for o in 0..offs.len() - 1 {
                        let c = [
                            [t0, offs[o + 1]],
                            [t1, offs[o + 1]],
                            [t1, offs[o]],
                            [t0, offs[o]],
                        ];
                        let raw: Vec<V3> = c.iter().map(|[t, off]| at(*t, *off, 0.0)).collect();
                        let clear: [Option<f64>; 4] =
                            std::array::from_fn(|m| pad_clearance(&pad_arms, raw[m][0], raw[m][2]));
                        let Some(pts) = pad_dropped(&raw, &clear) else {
                            continue;
                        };
                        let tones: Vec<V3> = c
                            .iter()
                            .zip(clear)
                            .map(|([t, off], d)| tone_at(*t, *off, d))
                            .collect();
                        surface.poly(&pts, up, None, None, Some(&tones));
                    }
                    // A repair: a patch of newer asphalt, a hair over the road. (Frames a step apart on a land the town
                    // follows: a row's repair on the first step of its 4 m only.)
                    let prev_s = if i > 0 { frames[i - 1].s } else { -4.0 };
                    let fix = if kerbed
                        && !meets
                        && (ys.is_none() || (a.s / 4.0).floor() != (prev_s / 4.0).floor())
                    {
                        repair(
                            ri as f64,
                            if ys.is_some() {
                                (a.s / 4.0).floor()
                            } else {
                                k0 + k as f64
                            },
                        )
                    } else {
                        None
                    };
                    if let Some(fix) = fix {
                        let (o0, o1) = (
                            (fix.across - fix.wide) * lane,
                            (fix.across + fix.wide) * lane,
                        );
                        let (u0, u1) = (
                            t0 + (t1 - t0) * fix.from,
                            t0 + (t1 - t0) * f64::min(1.0, fix.from + fix.long),
                        );
                        let shade = tint1(fix.tone);
                        let pts = [
                            at(u0, o1, ROAD_Y + 0.002),
                            at(u1, o1, ROAD_Y + 0.002),
                            at(u1, o0, ROAD_Y + 0.002),
                            at(u0, o0, ROAD_Y + 0.002),
                        ];
                        surface.poly(&pts, up, None, None, Some(&[shade, shade, shade, shade]));
                    }
                }
            }
            if walks {
                for side in [1.0_f64, -1.0] {
                    // Offsets from the middle: the sidewalk's outer edge, the kerb's top, the road's edge, the gutter.
                    let [edge, walk_in, kerb, gutter] = [
                        half,
                        half - (SIDEWALK - KERB),
                        half - SIDEWALK,
                        half - SIDEWALK - 0.4,
                    ]
                    .map(|o| o * side);
                    let inward: V3 = [-frames[i].n[0] * side, 0.0, -frames[i].n[1] * side];
                    // The point `off` m from the middle, `t` of the way from frame `i` to `i + 1` (`y` up).
                    let q = |t: f64, off: f64, y: f64| -> V3 {
                        let (a, b) = (frames[i], frames[i + 1]);
                        let (nx, nz) = (
                            a.n[0] + (b.n[0] - a.n[0]) * t,
                            a.n[1] + (b.n[1] - a.n[1]) * t,
                        );
                        let l = pmath::hypot(nx, nz);
                        let l = if l == 0.0 { 1.0 } else { l };
                        [
                            a.p[0] + (b.p[0] - a.p[0]) * t + (nx / l) * off,
                            y + y_of(i, t),
                            a.p[1] + (b.p[1] - a.p[1]) * t + (nz / l) * off,
                        ]
                    };
                    // A road it meets cuts the sidewalk square to its own kerb, not a ragged corner: its middle is across
                    // another road there, or in a turning circle.
                    let mid = (edge + walk_in) / 2.0;
                    let cut = |t: f64| -> bool {
                        let [x, _, z] = q(t, mid, 0.0);
                        sidewalk_cut(&index, ri, &ends, &cuts, x, z)
                    };
                    // The stretch of the segment the sidewalk runs (`t0`..`t1`), its ends worked out where it's cut:
                    // sampled every 0.5 m, then the boundary found between a clear and a cut sample.
                    let mut runs: Vec<[f64; 2]> = Vec::new();
                    let steps = f64::max(
                        1.0,
                        (pmath::hypot(
                            frames[i + 1].p[0] - frames[i].p[0],
                            frames[i + 1].p[1] - frames[i].p[1],
                        ) / 0.5)
                            .ceil(),
                    ) as usize;
                    // (Most of a sidewalk has no road near: one look round the segment's middle (`reach`, past its ends with
                    // room for the bend) tells it runs the whole way, sparing the samples.)
                    let ([ax, _, az], [cx, _, cz], [bx, _, bz]) =
                        (q(0.0, mid, 0.0), q(0.5, mid, 0.0), q(1.0, mid, 0.0));
                    let reach = f64::max(
                        pmath::hypot(ax - cx, az - cz),
                        pmath::hypot(bx - cx, bz - cz),
                    ) + 0.5;
                    let free = !index.on_road(cx, cz, 0.2 + reach, Some(ri))
                        && !cuts.near(cx, cz, reach)
                        && !in_turning(&ends, cx, cz, reach);
                    // The boundary between a `blocked` sample and a `clear` one, worked out by halving.
                    let bound = |blocked: f64, clear: f64| -> f64 {
                        let (mut b, mut c) = (blocked, clear);
                        for _ in 0..12 {
                            let m = (b + c) / 2.0;
                            if cut(m) {
                                b = m;
                            } else {
                                c = m;
                            }
                        }
                        b
                    };
                    let mut from: Option<f64> = if free || !cut(0.0) { Some(0.0) } else { None };
                    let upto = if free { 0 } else { steps };
                    for k in 1..=upto {
                        let (prev, t) = ((k - 1) as f64 / steps as f64, k as f64 / steps as f64);
                        if cut(t) {
                            if let Some(f) = from {
                                runs.push([f, bound(t, prev)]);
                            }
                            from = None;
                        } else if from.is_none() {
                            from = Some(bound(prev, t));
                        }
                    }
                    if let Some(f) = from {
                        runs.push([f, 1.0]);
                    }
                    if runs.is_empty() {
                        continue;
                    }
                    // The quad between two offsets over `t0`..`t1` (`alpha`: the shade's at the first, fading to none at the second).
                    let seg_len = frames[i + 1].s - frames[i].s;
                    for [t0, t1] in runs {
                        // The slabs, lighter and darker along the walk (a piece every 3 m or so).
                        let pieces =
                            f64::max(1.0, client_base::js::round(((t1 - t0) * seg_len) / 3.0))
                                as usize;
                        let slab = |t: f64, off: f64| -> V3 {
                            let [x, _, z] = q(t, off, 0.0);
                            tint1(
                                1.0 - lk.walk_vary
                                    + (value_noise(x / 2.9, z / 2.9, 911.0, 0.0) - 0.5)
                                        * 2.0
                                        * lk.walk_vary,
                            )
                        };
                        let back = edge - BACK_COURSE * side;
                        walk.color(&lk.walk, 1.0);
                        for k in 0..pieces {
                            let (u0, u1) = (
                                t0 + ((t1 - t0) * k as f64) / pieces as f64,
                                t0 + ((t1 - t0) * (k + 1) as f64) / pieces as f64,
                            );
                            walk.poly(
                                &[
                                    q(u0, back, WALK_Y),
                                    q(u1, back, WALK_Y),
                                    q(u1, walk_in, WALK_Y),
                                    q(u0, walk_in, WALK_Y),
                                ],
                                up,
                                None,
                                None,
                                Some(&[
                                    slab(u0, back),
                                    slab(u1, back),
                                    slab(u1, walk_in),
                                    slab(u0, walk_in),
                                ]),
                            );
                        }
                        walk.color(&lk.kerb, 1.0);
                        // The kerb, its step up from the walk and its drop to the road, the course at the walk's back and its edge.
                        kerb_profile(
                            &mut |u0, y0, u1, y1, n| {
                                walk.poly(
                                    &[
                                        q(t0, kerb + u0 * side, y0),
                                        q(t1, kerb + u0 * side, y0),
                                        q(t1, kerb + u1 * side, y1),
                                        q(t0, kerb + u1 * side, y1),
                                    ],
                                    n,
                                    None,
                                    None,
                                    None,
                                );
                            },
                            inward,
                            lip,
                            true,
                        );
                        // Gutter: the road darkens along the kerb.
                        shadows.poly(
                            &[
                                q(t0, kerb, ROAD_Y + 0.003),
                                q(t1, kerb, ROAD_Y + 0.003),
                                q(t1, gutter, ROAD_Y + 0.003),
                                q(t0, gutter, ROAD_Y + 0.003),
                            ],
                            up,
                            None,
                            Some(&[lk.gutter_shade, lk.gutter_shade, 0.0, 0.0]),
                            None,
                        );
                    }
                }
            }
            if median != 0.0 {
                median_piece(
                    &frames,
                    i,
                    median,
                    &median_cuts,
                    &y_of,
                    &mut walk,
                    &mut shadows,
                    median_geo.as_mut(),
                    lip,
                );
            }
        }
        // Turning circles (`Dead`) and rounded join caps (a sidewalked road joining a country road without a junction).
        let mut caps: Vec<(f64, f64, f64, Option<(Pt, Vec<(Pt, Pt, f64)>)>)> =
            ends.iter().map(|&[ex, ez, r]| (ex, ez, r, None)).collect();
        if walks && road.points.len() >= 2 && road.ends[0] != RoadEnd::Loop {
            let r = half - SIDEWALK;
            let last = frames.len() - 1;
            for e in [0usize, 1] {
                if road.ends[e] != RoadEnd::Join || r <= 0.0 {
                    continue;
                }
                let (ep, prev) = if e == 0 {
                    (frames[0].p, frames[1].p)
                } else {
                    (frames[last].p, frames[last - 1].p)
                };
                let (ex, ez) = (ep[0], ep[1]);
                if junctions
                    .iter()
                    .any(|j| pmath::hypot(j.x - ex, j.z - ez) < road.width)
                {
                    continue;
                }
                let dx = ex - prev[0];
                let dz = ez - prev[1];
                let dl = pmath::hypot(dx, dz);
                if dl <= 1e-6 {
                    continue;
                }
                let out_dir = [dx / dl, dz / dl];
                // In `walk_stops`, country roads are trimmed back to the kerb, so match their endpoint within `half + 6.0`
                // and bridge `[ep, end_pt]` across the cap to clear the sidewalk where the country road exits.
                let mut links: Vec<(Pt, Pt, f64)> = Vec::new();
                let mut same_or_wider = false;
                // (Every road with a finite `d` or an end within `half + 6.0` has a segment within `road.width + 6.0`.)
                for oi in index.roads_near(ex, ez, road.width + 6.0) {
                    let other = &roads[oi];
                    if oi == ri || other.points.len() < 2 || other.kind == Some(RoadKind::Trail) {
                        continue;
                    }
                    let d = index.distance(oi, ex, ez, Some(road.width + 6.0));
                    if other.kind != Some(RoadKind::Country) {
                        if d <= other.width / 2.0 + 0.5 && other.width >= road.width - 0.1 {
                            same_or_wider = true;
                        }
                        continue;
                    }
                    let op0 = other.points[0];
                    let op1 = other.points[other.points.len() - 1];
                    let d0 = pmath::hypot(op0[0] - ex, op0[1] - ez);
                    let d1 = pmath::hypot(op1[0] - ex, op1[1] - ez);
                    let (end_pt, near_d) = if d0 <= d1 { (op0, d0) } else { (op1, d1) };
                    if near_d <= half + 6.0 || d <= other.width / 2.0 + 0.5 {
                        links.push((ep, end_pt, other.width / 2.0));
                    }
                }
                if !links.is_empty() && !same_or_wider {
                    caps.push((ex, ez, r, Some((out_dir, links))));
                }
            }
        }
        for (ex, ez, r, link) in caps {
            let out_dir = link.as_ref().map(|(d, _)| *d);
            let links = link.as_ref().map_or(&[][..], |(_, l)| &l[..]);
            if !near(ex, ez, r + SIDEWALK) {
                continue;
            }
            let n = 28;
            // (Level, at the road's height at its end.)
            let ey = match &ys {
                Some(ys) => {
                    if pmath::hypot(ex - frames[0].p[0], ez - frames[0].p[1]) < 1e-6 {
                        ys[0]
                    } else {
                        ys[ys.len() - 1]
                    }
                }
                None => 0.0,
            };
            let at = |a: f64, rr: f64, y: f64| -> V3 {
                [ex + pmath::cos(a) * rr, y + ey, ez + pmath::sin(a) * rr]
            };
            let lane: Vec<Pt> = road
                .points
                .iter()
                .filter(|p| pmath::hypot(p[0] - ex, p[1] - ez) > r + SIDEWALK + 0.5)
                .copied()
                .collect();
            let mut only = road.clone();
            if lane.len() >= 2 {
                only.points = lane;
            }
            let lane_roads = [only];
            let lane_index = RoadIndex::new(&lane_roads);
            let in_lane = |x: f64, z: f64| lane_index.distance(0, x, z, None) < half;
            let on_link = |x: f64, z: f64| -> bool {
                if index.on_road(x, z, 0.0, Some(ri)) {
                    return true;
                }
                links.iter().any(|&(a, b, hw)| {
                    let (vx, vz) = (b[0] - a[0], b[1] - a[1]);
                    let len2 = vx * vx + vz * vz;
                    let t = if len2 > 1e-9 {
                        (((x - a[0]) * vx + (z - a[1]) * vz) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    pmath::hypot(x - (a[0] + vx * t), z - (a[1] + vz * t)) < hw
                })
            };
            for k in 0..n {
                let (a0, a1) = (
                    (k as f64 / n as f64) * std::f64::consts::PI * 2.0,
                    ((k + 1) as f64 / n as f64) * std::f64::consts::PI * 2.0,
                );
                let am = (a0 + a1) / 2.0;
                if let Some(dir) = out_dir
                    && pmath::cos(am) * dir[0] + pmath::sin(am) * dir[1] < 0.0
                {
                    continue;
                }
                let wx = ex + pmath::cos(am) * (r + SIDEWALK / 2.0);
                let wz = ez + pmath::sin(am) * (r + SIDEWALK / 2.0);
                let draw_walk =
                    walks && !in_lane(wx, wz) && !(out_dir.is_some() && on_link(wx, wz));
                // (Worn as the lane is: paler in the middle, where cars turn, dark round the kerb.)
                if with_surface {
                    let turn: Option<[V3; 3]> = if worn.is_some_and(|f| f(ri) != 0.0) {
                        Some([
                            tint1(0.85 * asphalt_vary(ex, ez)),
                            tint1(lk.gutter),
                            tint1(lk.gutter),
                        ])
                    } else {
                        None
                    };
                    let surf_r = if out_dir.is_some() && !draw_walk {
                        r
                    } else {
                        r + SIDEWALK
                    };
                    surface.poly(
                        &[
                            [ex, ROAD_Y + ey, ez],
                            at(a1, surf_r, ROAD_Y),
                            at(a0, surf_r, ROAD_Y),
                        ],
                        up,
                        None,
                        None,
                        turn.as_ref().map(|t| &t[..]),
                    );
                }
                if !draw_walk {
                    continue;
                }
                let (edge, walk_in, kerb) = (r + SIDEWALK, r + KERB, r);
                let radial: V3 = [pmath::cos(am), 0.0, pmath::sin(am)];
                walk.color(&lk.walk, 1.0);
                walk.poly(
                    &[
                        at(a0, walk_in, WALK_Y),
                        at(a0, edge - BACK_COURSE, WALK_Y),
                        at(a1, edge - BACK_COURSE, WALK_Y),
                        at(a1, walk_in, WALK_Y),
                    ],
                    up,
                    None,
                    None,
                    None,
                );
                walk.color(&lk.kerb, 1.0);
                kerb_profile(
                    &mut |u0, y0, u1, y1, n| {
                        walk.poly(
                            &[
                                at(a0, kerb + u0, y0),
                                at(a1, kerb + u0, y0),
                                at(a1, kerb + u1, y1),
                                at(a0, kerb + u1, y1),
                            ],
                            n,
                            None,
                            None,
                            None,
                        );
                    },
                    [-radial[0], 0.0, -radial[2]],
                    lip,
                    true,
                );
                shadows.poly(
                    &[
                        at(a0, kerb, ROAD_Y + 0.003),
                        at(a1, kerb, ROAD_Y + 0.003),
                        at(a1, kerb - 0.4, ROAD_Y + 0.003),
                        at(a0, kerb - 0.4, ROAD_Y + 0.003),
                    ],
                    up,
                    None,
                    Some(&[lk.gutter_shade, lk.gutter_shade, 0.0, 0.0]),
                    None,
                );
            }
        }
    }
    for j in junctions {
        if !near(j.x, j.z, 20.0) {
            continue;
        }
        // (On a land the town follows, all of it at the junction's one height.)
        let jy = levels.map_or(0.0, |l| l.junction(j.x, j.z));
        if with_surface {
            junction_pad(j, roads, &index, levels, &mut surface, worn.is_some(), jy);
        }
        if with_sidewalks {
            for c in &j.corners {
                if c.walk {
                    junction_corner(
                        j,
                        c,
                        &mut walk,
                        &mut shadows,
                        jy,
                        if levels.is_some() { -WALK_LIP } else { 0.0 },
                    );
                }
            }
        }
        if with_surface {
            if let Some(m) = marks.as_mut() {
                junction_marks(j, m, jy);
            }
        }
    }
    // The lines along the roads: lanes, edges, a one-way road's arrows (`markings.rs`).
    if with_surface {
        if let Some(m) = marks.as_mut() {
            let near_only = |x: f64, z: f64| near(x, z, 0.0);
            road_markings(
                roads,
                m,
                junctions,
                levels,
                if clip.is_some() {
                    Some(&near_only)
                } else {
                    None
                },
            );
        }
    }
    RoadMeshes {
        surface,
        walk,
        shadows,
        marks,
        median: median_geo,
    }
}

/// An avenue's median's grass: its colour (a vertex colour toning the land's grass material).
const MEDIAN_GRASS: &str = "#6A8640";

/// Segment `i` (frames `i` to `i + 1`) of an avenue's median `wide` m across, but where `cuts` (arc lengths) are: a kerb
/// along each side (`kerb_profile`'s kerb, its walk the median's grass), the grass between them (into `grass`; none: left
/// out), a kerb's face across each end the median stops at, the gutters' shade.
#[allow(clippy::too_many_arguments)]
fn median_piece(
    frames: &[Frame],
    i: usize,
    wide: f64,
    cuts: &[[f64; 2]],
    y_of: &dyn Fn(usize, f64) -> f64,
    walk: &mut Geo,
    shadows: &mut Geo,
    mut grass: Option<&mut Geo>,
    lip: f64,
) {
    let lk = &*STREET_LOOK;
    let (a, b) = (frames[i], frames[i + 1]);
    let len = b.s - a.s;
    if len < 1e-6 {
        return;
    }
    // The stretches of it the median runs (in t), cut where a junction is (each too short to draw left out below).
    let cut_t: Vec<[f64; 2]> = cuts
        .iter()
        .map(|[c0, c1]| [(c0 - a.s) / len, (c1 - a.s) / len])
        .collect();
    let runs = without(&[[0.0, 1.0]], &cut_t, 0.0);
    let q = |t: f64, off: f64, y: f64| -> V3 {
        let (nx, nz) = (
            a.n[0] + (b.n[0] - a.n[0]) * t,
            a.n[1] + (b.n[1] - a.n[1]) * t,
        );
        let l = pmath::hypot(nx, nz);
        let l = if l == 0.0 { 1.0 } else { l };
        [
            a.p[0] + (b.p[0] - a.p[0]) * t + (nx / l) * off,
            y + y_of(i, t),
            a.p[1] + (b.p[1] - a.p[1]) * t + (nz / l) * off,
        ]
    };
    let m = wide / 2.0;
    let up: V3 = [0.0, 1.0, 0.0];
    for [t0, t1] in runs {
        if (t1 - t0) * len < 0.05 {
            continue;
        }
        if let Some(g) = grass.as_deref_mut() {
            g.color(MEDIAN_GRASS, 1.0);
            g.poly(
                &[
                    q(t0, -m + KERB, WALK_Y),
                    q(t1, -m + KERB, WALK_Y),
                    q(t1, m - KERB, WALK_Y),
                    q(t0, m - KERB, WALK_Y),
                ],
                up,
                None,
                None,
                None,
            );
        }
        for side in [1.0_f64, -1.0] {
            let out: V3 = [a.n[0] * side, 0.0, a.n[1] * side];
            let l = pmath::hypot(out[0], out[2]);
            let l = if l == 0.0 { 1.0 } else { l };
            let to_road: V3 = [out[0] / l, 0.0, out[2] / l];
            walk.color(&lk.kerb, 1.0);
            // (From its edge in towards the middle: the kerb, then down to the grass; not the sidewalk's back.)
            kerb_profile(
                &mut |u0, y0, u1, y1, n| {
                    walk.poly(
                        &[
                            q(t0, (m - u0) * side, y0),
                            q(t1, (m - u0) * side, y0),
                            q(t1, (m - u1) * side, y1),
                            q(t0, (m - u1) * side, y1),
                        ],
                        n,
                        None,
                        None,
                        None,
                    );
                },
                to_road,
                lip,
                false,
            );
            shadows.poly(
                &[
                    q(t0, m * side, ROAD_Y + 0.003),
                    q(t1, m * side, ROAD_Y + 0.003),
                    q(t1, (m + 0.4) * side, ROAD_Y + 0.003),
                    q(t0, (m + 0.4) * side, ROAD_Y + 0.003),
                ],
                up,
                None,
                Some(&[lk.gutter_shade, lk.gutter_shade, 0.0, 0.0]),
                None,
            );
        }
        // Its nose where it stops for a junction: the kerb's face across.
        let along = [b.p[0] - a.p[0], b.p[1] - a.p[1]];
        let al = pmath::hypot(along[0], along[1]);
        let al = if al == 0.0 { 1.0 } else { al };
        for (t, k) in [(t0, -1.0_f64), (t1, 1.0)] {
            if t > 1e-6 && t < 1.0 - 1e-6 {
                walk.color(&lk.kerb, 1.0);
                walk.poly(
                    &[
                        q(t, -m, ROAD_Y),
                        q(t, m, ROAD_Y),
                        q(t, m, KERB_Y),
                        q(t, -m, KERB_Y),
                    ],
                    [(along[0] / al) * k, 0.0, (along[1] / al) * k],
                    None,
                    None,
                    None,
                );
                walk.poly(
                    &[
                        q(t, -m, KERB_Y),
                        q(t, m, KERB_Y),
                        q(t - (k * KERB) / len, m, KERB_Y),
                        q(t - (k * KERB) / len, -m, KERB_Y),
                    ],
                    up,
                    None,
                    None,
                    None,
                );
            }
        }
    }
}

const UP: V3 = [0.0, 1.0, 0.0];

/// The kerb's arrises eased (m): its top's both edges and the sidewalk's outer one, as the street's boxes are (`EASE`).
const KERB_EASE: f64 = 0.004;

/// A kerb and the back of its sidewalk, across: `u` m from the road's edge towards the walk, `y` up. Drawn by `strip` (a
/// strip along the kerb between two such points, facing `n`), `to_road` the way across to the road (level, a unit vector),
/// `lip` the outer edge's foot. The kerb's face to the road, its top and its step down to the walk, the course of stones at
/// the walk's back and the walk's outer edge (not with `back` false: a median's kerb), each arris that shows eased by
/// `KERB_EASE` (a strip at 45 degrees). The walk's own slabs are the caller's.
fn kerb_profile(strip: &mut dyn FnMut(f64, f64, f64, f64, V3), to_road: V3, lip: f64, back: bool) {
    let c = KERB_EASE;
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let to_walk: V3 = [-to_road[0], 0.0, -to_road[2]];
    let lifted = |v: V3| -> V3 { [v[0] * k, k, v[2] * k] };
    let back_at = SIDEWALK - BACK_COURSE;
    strip(0.0, ROAD_Y, 0.0, KERB_Y - c, to_road);
    strip(0.0, KERB_Y - c, c, KERB_Y, lifted(to_road));
    strip(c, KERB_Y, KERB - c, KERB_Y, UP);
    strip(KERB - c, KERB_Y, KERB, KERB_Y - c, lifted(to_walk));
    strip(KERB, KERB_Y - c, KERB, WALK_Y, to_walk);
    if !back {
        return;
    }
    strip(back_at, WALK_Y, SIDEWALK - c, WALK_Y, UP);
    strip(SIDEWALK - c, WALK_Y, SIDEWALK, WALK_Y - c, lifted(to_walk));
    strip(SIDEWALK, WALK_Y - c, SIDEWALK, lip, to_walk);
}

/// The points of an arc round `o` of radius `r` from the way `from` to the way `to` (unit vectors from `o`), the short way
/// round, both ends included, a point every `step` radians at most.
fn arc(o: Pt2, r: f64, from: Pt2, to: Pt2) -> Vec<Pt> {
    let step = std::f64::consts::PI / 16.0;
    let a0 = pmath::atan2(from[1], from[0]);
    let mut sweep = pmath::atan2(to[1], to[0]) - a0;
    while sweep > std::f64::consts::PI {
        sweep -= std::f64::consts::PI * 2.0;
    }
    while sweep < -std::f64::consts::PI {
        sweep += std::f64::consts::PI * 2.0;
    }
    let n = f64::max(2.0, (sweep.abs() / step).ceil()) as usize;
    (0..=n)
        .map(|k| {
            let a = a0 + (sweep * k as f64) / n as f64;
            [o[0] + pmath::cos(a) * r, o[1] + pmath::sin(a) * r]
        })
        .collect()
}

/// A point `along` m out along arm `a` of junction `j` and `across` m to the anticlockwise side of its road's middle (less than 0: clockwise).
fn arm_point(j: &JunctionPlan, a: usize, along: f64, across: f64) -> Pt {
    let arm = &j.arms[a];
    let n = turned_on(arm.dir);
    [
        j.x + arm.dir[0] * along + n[0] * (across + arm.off),
        j.z + arm.dir[1] * along + n[1] * (across + arm.off),
    ]
}

fn scale(v: Pt2, k: f64) -> Pt {
    [v[0] * k, v[1] * k]
}

/// Road `ri`'s junction pad arms, each with its junction's middle.
fn pad_arms_of(ri: usize, junctions: &[JunctionPlan]) -> Vec<(f64, f64, &ArmPlan)> {
    junctions
        .iter()
        .flat_map(|j| j.arms.iter().map(move |a| (j.x, j.z, a)))
        .filter(|(_, _, a)| a.road as usize == ri)
        .collect()
}

/// A road quad's corners (road surface, y still 0) lowered a hair where they are inside a pad arm (`clear`: their
/// `pad_clearance`s), so the junction's pad shows over them; None if all four are inside (the pad covers it).
fn pad_dropped(raw: &[V3], clear: &[Option<f64>; 4]) -> Option<Vec<V3>> {
    if clear.iter().all(|&c| c == Some(0.0)) {
        return None;
    }
    Some(
        raw.iter()
            .zip(clear)
            .map(|(p, &c)| {
                let y = if c == Some(0.0) {
                    ROAD_Y - 0.003
                } else {
                    ROAD_Y
                };
                [p[0], p[1] + y, p[2]]
            })
            .collect(),
    )
}

/// Distance outside the closest of a road's junction pad arms (`pad_arms_of`; 0.0 when inside the pad arm, None when far).
fn pad_clearance(arms: &[(f64, f64, &ArmPlan)], x: f64, z: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for &(jx, jz, a) in arms {
        let (dx, dz) = (x - jx, z - jz);
        let along = dx * a.dir[0] + dz * a.dir[1];
        if along < -1.0 || along > a.reach + JUNCTION_FADE + 8.0 {
            continue;
        }
        let perp = (dx * (-a.dir[1]) + dz * a.dir[0] - a.off).abs();
        if perp > a.half + SIDEWALK + 1.0 {
            continue;
        }
        let d = (along - a.reach).max(0.0);
        best = Some(best.map_or(d, |b| b.min(d)));
    }
    best
}

/// A junction's pad, in the road's surface: its arms' carriageways out to their crosswalks (or past their corners), the kerb
/// returns' arcs between them, fanned from its middle (each corner's arc seen whole from there).
fn junction_pad(
    j: &JunctionPlan,
    roads: &[RoadPlan],
    index: &RoadIndex,
    levels: Option<&dyn RoadLevels>,
    surface: &mut Geo,
    toned: bool,
    jy: f64,
) {
    let height_on = |k: usize, p: Pt| -> f64 {
        let Some(l) = levels else {
            return jy;
        };
        let Some(r) = roads.get(j.arms[k].road as usize) else {
            return jy;
        };
        if r.points.len() < 2 {
            return jy;
        }
        let s = index.along(j.arms[k].road as usize, p[0], p[1]);
        l.road(r, s)
    };
    let mut ring: Vec<[f64; 3]> = Vec::new();
    let n = j.arms.len();
    for k in 0..n {
        let a = &j.arms[k];
        let push_arm = |ring: &mut Vec<[f64; 3]>, p: Pt| {
            ring.push([p[0], ROAD_Y + height_on(k, p), p[1]]);
        };
        if let Some(before) = j.corners.iter().find(|c| c.b == k) {
            push_arm(&mut ring, arm_point(j, k, before.tb, -a.half));
        }
        push_arm(&mut ring, arm_point(j, k, a.reach, -a.half));
        push_arm(&mut ring, arm_point(j, k, a.reach, a.half));
        if let Some(after) = j.corners.iter().find(|c| c.a == k) {
            let b = &j.arms[after.b];
            let ya = height_on(k, arm_point(j, k, after.ta, a.half));
            let yb = height_on(after.b, arm_point(j, after.b, after.tb, -b.half));
            let o = [j.x + after.o[0], j.z + after.o[1]];
            // (From the kerb of this arm round to the next's, its ends left to the arms.)
            let pts = arc(
                o,
                KERB_RETURN,
                scale(turned_on(a.dir), -1.0),
                scale(turned_back(b.dir), -1.0),
            );
            let denom = (pts.len() - 1).max(1) as f64;
            for (m, p) in pts[..pts.len() - 1].iter().enumerate() {
                let t = m as f64 / denom;
                let y = ya + (yb - ya) * t;
                ring.push([p[0], ROAD_Y + y, p[1]]);
            }
        }
    }
    if ring.len() < 3 {
        return;
    }
    let mut pts: Vec<V3> = vec![[j.x, ROAD_Y + jy, j.z]];
    pts.extend(ring.iter().copied());
    pts.push(ring[0]);
    // (Toned, it has the one even tone the worn roads fade to where they meet: `STREET_LOOK.junction`.)
    let tones: Option<Vec<V3>> = toned.then(|| {
        pts.iter()
            .map(|p| tint1(STREET_LOOK.junction * asphalt_vary(p[0], p[2])))
            .collect()
    });
    surface.poly(&pts, UP, None, None, tones.as_deref());
}

/// How far on along an arm past its corner the corner's sidewalk reaches, under the arm's own (m).
const CORNER_ON: f64 = 0.6;

fn nv(v: Pt2) -> V3 {
    [v[0], 0.0, v[1]]
}

/// The sidewalk turning a junction's corner `c`: from where the arms' sidewalks stop (`JunctionCuts`) round the kerb
/// return's arc, out to their sidewalks' outer edges (square at the corner of the land behind); its kerb (top and faces)
/// along the arc, and the gutter's shade below it.
fn junction_corner(
    j: &JunctionPlan,
    c: &CornerPlan,
    walk: &mut Geo,
    shadows: &mut Geo,
    jy: f64,
    lip: f64,
) {
    let lk = &*STREET_LOOK;
    let (a, b) = (&j.arms[c.a], &j.arms[c.b]);
    let o = [j.x + c.o[0], j.z + c.o[1]];
    let r = KERB_RETURN;
    // The ways from the arc's middle to where it meets each arm's kerb.
    let (fa, fb) = (
        scale(turned_on(a.dir), -1.0),
        scale(turned_back(b.dir), -1.0),
    );
    let da = if a.walks { SIDEWALK } else { KERB + KERB_EASE };
    let db = if b.walks { SIDEWALK } else { KERB + KERB_EASE };
    let pa = arm_point(j, c.a, c.ta, a.half + da);
    let pb = arm_point(j, c.b, c.tb, -(b.half + db));
    let Some(q) = offset_meet(a.dir, a.off + a.half + da, b.dir, b.half - b.off + db) else {
        return;
    };
    let qq = [j.x + q[0], j.z + q[1]];
    let inner = arc(o, r - KERB, fb, fa);
    let at = |p: Pt2, y: f64| -> V3 { [p[0], y + jy, p[1]] };
    // The sidewalk: fanned from the land's corner (it sees the whole arc), drawn back `KERB_EASE` from its outer edges
    // (mitred at the land's corner) for their eased arrises.
    let (na, nb) = (turned_on(a.dir), turned_back(b.dir));
    let e = KERB_EASE;
    let miter = e / f64::max(0.2, 1.0 + na[0] * nb[0] + na[1] * nb[1]);
    let (pa2, pb2) = (
        [pa[0] - na[0] * e, pa[1] - na[1] * e],
        [pb[0] - nb[0] * e, pb[1] - nb[1] * e],
    );
    let qq2 = [
        qq[0] - (na[0] + nb[0]) * miter,
        qq[1] - (na[1] + nb[1]) * miter,
    ];
    walk.color(&lk.walk, 1.0);
    let mut fan: Vec<V3> = vec![at(qq2, WALK_Y), at(pb2, WALK_Y)];
    fan.extend(inner.iter().map(|p| at(*p, WALK_Y)));
    fan.push(at(pa2, WALK_Y));
    walk.poly(&fan, UP, None, None, None);
    // Its outer edges, eased.
    let k = std::f64::consts::FRAC_1_SQRT_2;
    walk.poly(
        &[
            at(pa2, WALK_Y),
            at(qq2, WALK_Y),
            at(qq, WALK_Y - e),
            at(pa, WALK_Y - e),
        ],
        [na[0] * k, k, na[1] * k],
        None,
        None,
        None,
    );
    walk.poly(
        &[
            at(qq2, WALK_Y),
            at(pb2, WALK_Y),
            at(pb, WALK_Y - e),
            at(qq, WALK_Y - e),
        ],
        [nb[0] * k, k, nb[1] * k],
        None,
        None,
        None,
    );
    walk.poly(
        &[
            at(pa, lip),
            at(qq, lip),
            at(qq, WALK_Y - e),
            at(pa, WALK_Y - e),
        ],
        nv(na),
        None,
        None,
        None,
    );
    walk.poly(
        &[
            at(qq, lip),
            at(pb, lip),
            at(pb, WALK_Y - e),
            at(qq, WALK_Y - e),
        ],
        nv(nb),
        None,
        None,
        None,
    );
    // The kerb round the arc: its top, the drop to the road, the step up from the walk (eased, `kerb_profile`, but for the
    // walk's back, which is the corner's own); the gutter.
    let outer = arc(o, r, fb, fa);
    let gutter = arc(o, r + 0.4, fb, fa);
    // (The arc at `u` m in from the road's edge, towards the corner's middle.)
    let mut arcs: Vec<(f64, Vec<Pt>)> = Vec::new();
    for kk in 0..outer.len() - 1 {
        let (o0, o1, g0, g1) = (outer[kk], outer[kk + 1], gutter[kk], gutter[kk + 1]);
        let m = [(o0[0] + o1[0]) / 2.0 - o[0], (o0[1] + o1[1]) / 2.0 - o[1]];
        let l = pmath::hypot(m[0], m[1]);
        let l = if l == 0.0 { 1.0 } else { l };
        let radial: V3 = [m[0] / l, 0.0, m[1] / l];
        walk.color(&lk.kerb, 1.0);
        kerb_profile(
            &mut |u0, y0, u1, y1, n| {
                if u0 > KERB {
                    return;
                }
                for u in [u0, u1] {
                    if !arcs.iter().any(|(k, _)| *k == u) {
                        arcs.push((u, arc(o, r - u, fb, fa)));
                    }
                }
                let get = |u: f64| &arcs.iter().find(|(k, _)| *k == u).expect("made above").1;
                let (p, qa) = (get(u0), get(u1));
                walk.poly(
                    &[
                        at(p[kk], y0),
                        at(p[kk + 1], y0),
                        at(qa[kk + 1], y1),
                        at(qa[kk], y1),
                    ],
                    n,
                    None,
                    None,
                    None,
                );
            },
            radial,
            lip,
            true,
        );
        shadows.poly(
            &[
                at(o0, ROAD_Y + 0.003),
                at(o1, ROAD_Y + 0.003),
                at(g1, ROAD_Y + 0.003),
                at(g0, ROAD_Y + 0.003),
            ],
            UP,
            None,
            Some(&[lk.gutter_shade, lk.gutter_shade, 0.0, 0.0]),
            None,
        );
    }
    // A short way on along each arm's sidewalk, under where it begins: no gap where its road bends off the arm's way out
    // (its sidewalk's end is square to its road there, the corner's to the arm).
    for (k, t, side) in [(c.a, c.ta, 1.0_f64), (c.b, c.tb, -1.0)] {
        // (A country road's arm has none of its own to meet.)
        if !j.arms[k].walks {
            continue;
        }
        let h = j.arms[k].half;
        let p = |along: f64, off: f64, y: f64| -> V3 {
            let [x, z] = arm_point(j, k, along, off * side);
            [x, y + jy, z]
        };
        let (t0, t1) = (t - 0.05, t + CORNER_ON);
        let n = turned_on(j.arms[k].dir);
        let inward: V3 = [-(n[0] * side), 0.0, -(n[1] * side)];
        // (With the course of kerb stones at its back, as the arm's sidewalk has.)
        walk.color(&lk.walk, 1.0);
        walk.poly(
            &[
                p(t0, h + KERB, WALK_Y),
                p(t1, h + KERB, WALK_Y),
                p(t1, h + SIDEWALK - BACK_COURSE, WALK_Y),
                p(t0, h + SIDEWALK - BACK_COURSE, WALK_Y),
            ],
            UP,
            None,
            None,
            None,
        );
        walk.color(&lk.kerb, 1.0);
        kerb_profile(
            &mut |u0, y0, u1, y1, nn| {
                walk.poly(
                    &[
                        p(t0, h + u0, y0),
                        p(t1, h + u0, y0),
                        p(t1, h + u1, y1),
                        p(t0, h + u1, y1),
                    ],
                    nn,
                    None,
                    None,
                    None,
                );
            },
            inward,
            lip,
            true,
        );
        shadows.poly(
            &[
                p(t0, h, ROAD_Y + 0.003),
                p(t1, h, ROAD_Y + 0.003),
                p(t1, h - 0.4, ROAD_Y + 0.003),
                p(t0, h - 0.4, ROAD_Y + 0.003),
            ],
            UP,
            None,
            Some(&[lk.gutter_shade, lk.gutter_shade, 0.0, 0.0]),
            None,
        );
    }
}

/// A junction's markings: on each arm with a crosswalk (`ArmPlan.crosswalk`, as the simulation has them), a zebra across
/// its carriageway (`walk_from`..`walk_to`) and a stop line across every lane coming in at `stop`: a two-way road's half
/// (traffic keeps to the right as the game shows it: the anticlockwise side of the way out; an avenue's to its median), a
/// one-way road's whole width coming in, none going out; on a lit junction's other arms (a country road's: no sidewalks to
/// cross between), only the stop line; on one giving way's, nothing.
fn junction_marks(j: &JunctionPlan, marks: &mut Geo, jy: f64) {
    marks.color(PAINT, paint_finish());
    let mut rect = |a: usize, s0: f64, s1: f64, c0: f64, c1: f64| {
        let pts: Vec<V3> = [
            arm_point(j, a, s0, c0),
            arm_point(j, a, s1, c0),
            arm_point(j, a, s1, c1),
            arm_point(j, a, s0, c1),
        ]
        .iter()
        .map(|[x, z]| [*x, MARK_Y + jy, *z])
        .collect();
        marks.poly(&pts, UP, None, None, None);
    };
    for (a, arm) in j.arms.iter().enumerate() {
        let half = arm.half - MARK_IN;
        if half <= 0.5 {
            continue;
        }
        // (Not past the end of a road that ends there.) Across every lane coming in: a two-way road's half (to its median,
        // if it has one), a one-way road's whole carriageway coming in, none on one going out.
        let lanes: Option<[f64; 2]> = match arm.flow {
            -1 => None,
            1 => Some([-half, half]),
            _ => Some([
                if arm.median > 0.0 {
                    arm.median / 2.0
                } else {
                    0.0
                },
                half,
            ]),
        };
        if let Some([c0, c1]) = lanes {
            if (arm.crosswalk || arm.lit) && arm.stop <= arm.room {
                rect(a, arm.stop - STOP_LINE, arm.stop, c0, c1);
            }
        }
        if !arm.crosswalk || arm.walk_to - arm.walk_from < 1.0 || arm.walk_to > arm.room {
            continue;
        }
        // The stripes across the carriageway, as many as fit, the middle of the road between two or on one.
        let n = f64::max(
            1.0,
            ((2.0 * half + STRIPE_GAP) / (STRIPE + STRIPE_GAP)).floor(),
        ) as usize;
        let span = n as f64 * STRIPE + (n as f64 - 1.0) * STRIPE_GAP;
        for k in 0..n {
            let c0 = -span / 2.0 + k as f64 * (STRIPE + STRIPE_GAP);
            rect(a, arm.walk_from + 0.2, arm.walk_to - 0.2, c0, c0 + STRIPE);
        }
    }
}
