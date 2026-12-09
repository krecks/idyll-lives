//! Shaping a world's land: a port of web/src/game/landEdit.ts (G-03).
//!
//! Strokes of the land brushes (`land_brush.rs`) over its height field, with undo and redo per stroke, the built land
//! held off, and what a stroke changed turned into what the world keeps (the sim's water tiles, the zones the renderer
//! and the map read) and its price. The editor owns its land (`LandEditor.land`) and keeps two copies besides: as it
//! was first surveyed (for `reset`) and as it was before the stroke under way (a stroke's undo is cut from it at the
//! stroke's end).
//!
//! The TS hands back the patch object a stroke made and finds its price's facts by it (a `WeakMap`); here `end`,
//! `stroke`, `undo` and `redo` hand back the patch's id, `patch(id)` is the patch as it is now, and `cost(id, ..)`
//! prices it.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use client_base::js;
use client_base::noise::smoothstep;
use client_base::pmath;
use client_base::protocol_town::{Rle, RoadPlan, WorldZone, ZoneKind};
use client_base::protocol_world::WorldStructure;

use crate::built_surface::{jmax, jmin};
use crate::land::{
    COVER, COVER_CELL, CoverPatch, LAND_CELL, Land, LandPatch, LandRect, NONE, SEA_CM, cover_span,
    flows_of,
};
use crate::land_brush::{
    Base, Brush, LandTool, MountainGhost, StrokeState, ToolKind, aim_of, cover_cells,
    cover_samples, is_point, mountain_ghost, mountain_of, place_mountain, point_grid, stamp,
    stroke_of, tool_kind, union_rect,
};
use crate::land_masks::{outlines, rle, unrle};
use crate::roads_basics::{inside, lengths, point_at};
use crate::roads_index::bridge_spans;
use crate::town_types::NeighbourhoodDraft;

/// Strokes kept to undo, and the most their old values may hold (bytes).
pub const UNDO_STROKES: usize = 32;
pub const UNDO_BYTES: usize = 16 * 1024 * 1024;

/// What shaping the land costs (content `build.land`): `earth` and `mountain` a cubic metre moved, the rest a square metre painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandPrices {
    pub earth: f64,
    pub mountain: f64,
    pub water: f64,
    pub woods: f64,
    pub meadow: f64,
    pub fields: f64,
    pub clear: f64,
}

// ---- Built land: what the brushes keep off --------------------------------------------------

/// The flat ground round what is built before the brushes may change the land at all (m), and over how far they come in fully.
pub const APRON: f64 = 6.0;
pub const APRON_FADE: f64 = 8.0;
/// Water keeps this far off a lot (m), and this much more than half its width off a road.
pub const LOT_SHORE: f64 = 3.0;
pub const ROAD_SHORE: f64 = 2.0;
/// What counts as built round a road: half its width and this verge (m).
const ROAD_VERGE: f64 = 2.0;

/// A world's built land: its size, its lots (x, z, w, d), its roads and trails.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuiltLand {
    pub width: f64,
    pub depth: f64,
    pub plots: Vec<[f64; 4]>,
    pub roads: Vec<RoadPlan>,
}

/// The built land of a world as the game or the menus' preview has it.
pub fn built_of(world: &WorldStructure) -> BuiltLand {
    BuiltLand {
        width: world.width,
        depth: world.depth,
        plots: world.plots.iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
        roads: world
            .meta
            .as_ref()
            .and_then(|m| m.roads.clone())
            .unwrap_or_default(),
    }
}

/// What the brushes may do where, from a world's built land, per sample (see the TS's `Protection`).
#[derive(Clone, Debug, PartialEq)]
pub struct Protection {
    pub cols: usize,
    pub rows: usize,
    /// Each sample's distance (m) from what is built (two chamfer passes).
    pub dist: Vec<f32>,
    /// 1 where water is refused.
    pub dry: Vec<u8>,
    /// 1 where water is refused but for the roads.
    pub dry_lots: Vec<u8>,
}

impl Protection {
    pub fn new(cols: usize, rows: usize, built: Option<&BuiltLand>) -> Self {
        let mut me = Protection {
            cols,
            rows,
            dist: vec![1e9; cols * rows],
            dry: vec![0; cols * rows],
            dry_lots: vec![0; cols * rows],
        };
        if let Some(b) = built {
            me.survey(b);
        }
        me
    }

    /// How far sample (i, j) may change (0..1).
    pub fn free(&self, i: f64, j: f64) -> f64 {
        let d = self.dist[(j * self.cols as f64 + i) as usize] as f64;
        if d >= APRON + APRON_FADE {
            1.0
        } else {
            smoothstep(APRON, APRON + APRON_FADE, d)
        }
    }

    /// Whether sample (i, j) may be under water.
    pub fn wettable(&self, i: f64, j: f64) -> bool {
        self.dry[(j * self.cols as f64 + i) as usize] == 0
    }

    /// Whether sample (i, j) may be under water if the roads there are bridged: off lots and buildings.
    pub fn bridgeable(&self, i: f64, j: f64) -> bool {
        self.dry_lots[(j * self.cols as f64 + i) as usize] == 0
    }

    fn survey(&mut self, built: &BuiltLand) {
        let (cols, rows) = (self.cols, self.rows);
        let c = LAND_CELL;
        let span = |lo: f64, hi: f64, n: usize| {
            (
                jmax(0.0, (lo / c).ceil()),
                jmin(n as f64 - 1.0, (hi / c).floor()),
            )
        };
        fn mark<T: Copy>(
            into: &mut [T],
            value: T,
            cols: usize,
            (i0, i1): (f64, f64),
            (j0, j1): (f64, f64),
        ) {
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    into[(j * cols as f64 + i) as usize] = value;
                    i += 1.0;
                }
                j += 1.0;
            }
        }
        for &[x, z, w, d] in &built.plots {
            mark(
                &mut self.dist,
                0.0,
                cols,
                span(x, x + w, cols),
                span(z, z + d, rows),
            );
            let (sx, sz) = (
                span(x - LOT_SHORE, x + w + LOT_SHORE, cols),
                span(z - LOT_SHORE, z + d + LOT_SHORE, rows),
            );
            mark(&mut self.dry, 1, cols, sx, sz);
            mark(&mut self.dry_lots, 1, cols, sx, sz);
        }
        for r in &built.roads {
            let reach = r.width / 2.0 + ROAD_VERGE.max(ROAD_SHORE);
            for n in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[n], r.points[n + 1]);
                let (dx, dz) = (bx - ax, bz - az);
                let l2 = dx * dx + dz * dz;
                let l2 = if l2 == 0.0 { 1.0 } else { l2 };
                let (i0, i1) = span(jmin(ax, bx) - reach, jmax(ax, bx) + reach, cols);
                let (j0, j1) = span(jmin(az, bz) - reach, jmax(az, bz) + reach, rows);
                let mut j = j0;
                while j <= j1 {
                    let mut i = i0;
                    while i <= i1 {
                        let (px, pz) = (i * c - ax, j * c - az);
                        let t = jmax(0.0, jmin(1.0, (px * dx + pz * dz) / l2));
                        let d = pmath::hypot(px - dx * t, pz - dz * t) - r.width / 2.0;
                        let k = (j * cols as f64 + i) as usize;
                        if d <= ROAD_VERGE {
                            self.dist[k] = 0.0;
                        }
                        if d <= ROAD_SHORE {
                            self.dry[k] = 1;
                        }
                        i += 1.0;
                    }
                    j += 1.0;
                }
            }
        }
        let dist = &mut self.dist;
        let diag = c * std::f64::consts::SQRT_2;
        let mut relax = |k: usize, n: usize, cost: f64| {
            if (dist[n] as f64) + cost < dist[k] as f64 {
                dist[k] = (dist[n] as f64 + cost) as f32;
            }
        };
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                if i > 0 {
                    relax(k, k - 1, c);
                }
                if j > 0 {
                    relax(k, k - cols, c);
                    if i > 0 {
                        relax(k, k - cols - 1, diag);
                    }
                    if i < cols - 1 {
                        relax(k, k - cols + 1, diag);
                    }
                }
            }
        }
        for j in (0..rows).rev() {
            for i in (0..cols).rev() {
                let k = j * cols + i;
                if i < cols - 1 {
                    relax(k, k + 1, c);
                }
                if j < rows - 1 {
                    relax(k, k + cols, c);
                    if i < cols - 1 {
                        relax(k, k + cols + 1, diag);
                    }
                    if i > 0 {
                        relax(k, k + cols - 1, diag);
                    }
                }
            }
        }
    }
}

// ---- What the land makes of the world: water tiles and zones --------------------------------

/// Samples past the world's edge a water outline is carried on.
const WATER_PAST: usize = 30;
/// How far (m) along its edges a corner of the water's outline is rounded at most.
const WATER_ROUND: f64 = 1.5;

/// Whether the land is wet at 1 m tile (`x`, `z`): its nearest sample is.
pub fn wet_tile(land: &Land, x: f64, z: f64) -> bool {
    let i = jmin(land.cols - 1.0, js::round((x + 0.5) / LAND_CELL));
    let j = jmin(land.rows - 1.0, js::round((z + 0.5) / LAND_CELL));
    let k = (j * land.cols + i) as usize;
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// The land's water as a `w` x `d` world's 1 m tiles (1 wet).
pub fn wet_tiles(land: &Land, w: usize, d: usize) -> Vec<u8> {
    let mut mask = vec![0_u8; w * d];
    for z in 0..d {
        for x in 0..w {
            if wet_tile(land, x as f64, z as f64) {
                mask[z * w + x] = 1;
            }
        }
    }
    mask
}

/// The land's water and cover as `meta.zones` (see the TS's `landZones`), in the generator's order: water, fields, meadow, woods.
pub fn land_zones(land: &Land, water: bool, cover: bool) -> Vec<WorldZone> {
    let (cols, rows) = (land.cols as i64, land.rows as i64);
    let mut out: Vec<WorldZone> = Vec::new();
    let wet = |i: i64, j: i64| {
        let k = (j.clamp(0, rows - 1) * cols + i.clamp(0, cols - 1)) as usize;
        land.wl[k] != NONE && land.wl[k] > land.h[k]
    };
    if water {
        let m = WATER_PAST as i64;
        let (gw, gd) = (cols + 2 * m, rows + 2 * m);
        let mut mask = vec![0_u8; (gw * gd) as usize];
        for j in 0..gd {
            for i in 0..gw {
                if wet(i - m, j - m) {
                    mask[(j * gw + i) as usize] = 1;
                }
            }
        }
        let shift = -(m as f64) * LAND_CELL - LAND_CELL / 2.0;
        for poly in outlines(&mask, gw as usize, gd as usize, 4.0, LAND_CELL, WATER_ROUND) {
            out.push(WorldZone {
                kind: ZoneKind::Water,
                poly: poly.iter().map(|[x, z]| [x + shift, z + shift]).collect(),
            });
        }
    }
    if cover {
        let (cw, cd) = (
            cover_span(land.cols) as usize,
            cover_span(land.rows) as usize,
        );
        let k = (COVER_CELL / LAND_CELL) as i64;
        for (kind, code, least) in [
            (ZoneKind::Fields, COVER.fields, 8.0),
            (ZoneKind::Meadow, COVER.meadow, 6.0),
            (ZoneKind::Woods, COVER.woods, 6.0),
        ] {
            let mut mask = vec![0_u8; cw * cd];
            let mut any = false;
            for r in 0..cd {
                for c in 0..cw {
                    if land.cover[r * cw + c] != code || wet(c as i64 * k + 1, r as i64 * k + 1) {
                        continue;
                    }
                    mask[r * cw + c] = 1;
                    any = true;
                }
            }
            if any {
                for poly in outlines(&mask, cw, cd, least, COVER_CELL, f64::INFINITY) {
                    out.push(WorldZone { kind, poly });
                }
            }
        }
    }
    out
}

/// The zone kinds in the generator's order.
pub(crate) const ZONE_ORDER: [ZoneKind; 6] = [
    ZoneKind::Water,
    ZoneKind::Hill,
    ZoneKind::Fields,
    ZoneKind::Meadow,
    ZoneKind::Woods,
    ZoneKind::Orchard,
];

/// Zones `derived` from the land put in place of `base`'s kinds they cover, in the generator's order.
fn merge_zones(
    base: &[WorldZone],
    derived: &[WorldZone],
    water: bool,
    cover: bool,
) -> Vec<WorldZone> {
    ZONE_ORDER
        .iter()
        .flat_map(|&kind| {
            let take = match kind {
                ZoneKind::Water => water,
                ZoneKind::Hill | ZoneKind::Orchard => false,
                _ => cover,
            };
            (if take { derived } else { base })
                .iter()
                .filter(move |z| z.kind == kind)
                .cloned()
        })
        .collect()
}

// ---- The editor ------------------------------------------------------------------------------

/// How far sample (i, j) may change (0 on built land, 1 clear of it).
pub type FreeFn = Box<dyn Fn(f64, f64) -> f64>;
/// Whether sample (i, j) may be under water.
pub type WetFn = Box<dyn Fn(f64, f64) -> bool>;
/// At the end of an earth stroke on built land, the land that changed (`rect`) settled under what is built (the
/// renderer's `settleLand`), given the land and its heights before the stroke: the samples it changed besides.
pub type SettleFn = Box<dyn FnMut(&mut Land, &LandRect, &[i16]) -> Option<LandRect>>;

/// What `LandEditor` needs to know of its world beyond the land (see the TS's `LandEditorOptions`).
#[derive(Default)]
pub struct LandEditorOptions {
    pub wettable: Option<WetFn>,
    /// The world's size (m) and roads (their bridge decks stay dry).
    pub world: Option<BuiltLand>,
    pub water: Option<Rle>,
    pub zones: Option<Vec<WorldZone>>,
    pub earth_on_built: bool,
    pub settle: Option<SettleFn>,
}

/// An earth stroke on built land as the brush left it, before the land was settled under what is built.
#[derive(Clone, Debug, PartialEq)]
struct Priced {
    rect: LandRect,
    h: Vec<i16>,
    was: Vec<i16>,
}

/// What a stroke (or a reset: `tool` None) on the stacks is, for its price.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    tool: Option<LandTool>,
    refund: bool,
    priced: Option<Priced>,
}

/// The strokes kept and the bytes their undo holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorStats {
    pub undo: usize,
    pub redo: usize,
    pub bytes: usize,
    pub edited: bool,
}

/// What has changed since the land was first surveyed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Changed {
    pub heights: bool,
    pub water: bool,
    pub cover: bool,
}

/// The 1 m tiles `water_tiles(rect)` covers: x0 <= x < x1, z0 <= z < z1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileRect {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// The world's water tiles and zones as the generator laid them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    pub water: Option<Rle>,
    pub zones: Option<Vec<WorldZone>>,
}

#[derive(Clone, Debug)]
struct Copy4 {
    h: Vec<i16>,
    wl: Vec<i16>,
    flow: Vec<u8>,
    cover: Vec<u8>,
}

/// A stroke's stamps are this far apart along its path at least (m), a quarter of its radius on larger brushes.
const SPACING_MIN: f64 = LAND_CELL / 2.0;
/// Held still, a brush stamps again after this long (s).
const HOLD_EVERY: f64 = 1.0 / 30.0;
/// The first stamp of a stroke counts as this long (s).
const FIRST_DT: f64 = 1.0 / 60.0;

fn cut<T: Copy>(from: &[T], cols: usize, r: &LandRect) -> Vec<T> {
    let mut out = Vec::with_capacity(((r.i1 - r.i0) * (r.j1 - r.j0)) as usize);
    for j in r.j0 as usize..r.j1 as usize {
        out.extend_from_slice(&from[j * cols + r.i0 as usize..j * cols + r.i1 as usize]);
    }
    out
}

fn copy_rect<T: Copy>(from: &[T], to: &mut [T], cols: usize, r: &LandRect) {
    for j in r.j0 as usize..r.j1 as usize {
        let (a, b) = (j * cols + r.i0 as usize, j * cols + r.i1 as usize);
        to[a..b].copy_from_slice(&from[a..b]);
    }
}

fn swap_rect<T: Copy>(
    patch: &mut [T],
    land: &mut [T],
    shadow: &mut [T],
    cols: usize,
    r: &LandRect,
) {
    let w = (r.i1 - r.i0) as usize;
    for j in r.j0 as usize..r.j1 as usize {
        for i in r.i0 as usize..r.i1 as usize {
            let (k, p) = (j * cols + i, (j - r.j0 as usize) * w + (i - r.i0 as usize));
            let v = land[k];
            land[k] = patch[p];
            shadow[k] = patch[p];
            patch[p] = v;
        }
    }
}

fn patch_bytes(p: &LandPatch) -> usize {
    p.h.as_ref().map_or(0, |h| h.len() * 2)
        + p.wl.as_ref().map_or(0, |h| h.len() * 2)
        + p.flow.as_ref().map_or(0, |h| h.len())
        + p.cover.as_ref().map_or(0, |c| c.data.len())
}

/// The smallest rectangle of a `cols` x `rows` grid where `a` and `b` differ; None if they don't.
fn differs<T: PartialEq>(a: &[T], b: &[T], cols: usize, rows: usize) -> Option<LandRect> {
    let (mut i0, mut j0, mut i1, mut j1) = (cols, rows, None, 0);
    for j in 0..rows {
        for i in 0..cols {
            let k = j * cols + i;
            if a[k] == b[k] {
                continue;
            }
            i0 = i0.min(i);
            i1 = Some(i1.map_or(i, |v: usize| v.max(i)));
            j0 = j0.min(j);
            j1 = j;
        }
    }
    i1.map(|i1| LandRect {
        i0: i0 as f64,
        j0: j0 as f64,
        i1: i1 as f64 + 1.0,
        j1: j1 as f64 + 1.0,
    })
}

/// The land brushes' editor (see the file's comment).
pub struct LandEditor {
    /// The land, changed in place (given its `flow`, all still, if it had none).
    pub land: Land,
    free: Rc<dyn Fn(f64, f64) -> f64>,
    undone: Vec<u64>,
    redone: Vec<u64>,
    /// Each patch on the stacks, and what it is.
    patches: HashMap<u64, (LandPatch, Kept)>,
    next: u64,
    original: Copy4,
    shadow: Copy4,
    edited_before: bool,
    wettable: Option<WetFn>,
    earth_on_built: bool,
    settle: Option<SettleFn>,
    world: BuiltLand,
    /// The world's water tiles and zones as the generator laid them, if the editor was given them.
    pub generated: Generated,
    decks: OnceCell<HashSet<usize>>,
    active: Option<StrokeState>,
    last: [f64; 2],
    pending: f64,
    /// Why the last stroke stopped or left something out (None: it didn't), for the palette's hint line.
    pub hint: Option<String>,
}

impl LandEditor {
    /// An editor of `land`; `free(i, j)` is how far sample (i, j) may change.
    pub fn new(mut land: Land, free: FreeFn, options: LandEditorOptions) -> Self {
        let flow = flows_of(&mut land).clone();
        let copy = || Copy4 {
            h: land.h.clone(),
            wl: land.wl.clone(),
            flow: flow.clone(),
            cover: land.cover.clone(),
        };
        let (original, shadow) = (copy(), copy());
        let world = options.world.unwrap_or_else(|| BuiltLand {
            width: land.cols * LAND_CELL,
            depth: land.rows * LAND_CELL,
            plots: Vec::new(),
            roads: Vec::new(),
        });
        LandEditor {
            edited_before: land.edited,
            land,
            free: Rc::from(free),
            undone: Vec::new(),
            redone: Vec::new(),
            patches: HashMap::new(),
            next: 0,
            original,
            shadow,
            wettable: options.wettable,
            earth_on_built: options.earth_on_built,
            settle: options.settle,
            world,
            generated: Generated {
                water: options.water,
                zones: options.zones,
            },
            decks: OnceCell::new(),
            active: None,
            last: [0.0, 0.0],
            pending: 0.0,
            hint: None,
        }
    }

    /// An editor for a world's land, holding the brushes off its built land (`Protection`), its bridge decks dry.
    /// `bridges`: water may cross a road (bridged there or the stroke refused: `land_bridges.rs`).
    pub fn for_world(
        land: Land,
        built: BuiltLand,
        generated: Generated,
        earth_on_built: bool,
        settle: Option<SettleFn>,
        bridges: bool,
    ) -> Self {
        let guard = Rc::new(Protection::new(
            land.cols as usize,
            land.rows as usize,
            Some(&built),
        ));
        let g = guard.clone();
        let free: FreeFn = Box::new(move |i, j| g.free(i, j));
        let wettable: WetFn = if bridges {
            Box::new(move |i, j| guard.bridgeable(i, j))
        } else {
            Box::new(move |i, j| guard.wettable(i, j))
        };
        LandEditor::new(
            land,
            free,
            LandEditorOptions {
                wettable: Some(wettable),
                world: Some(built),
                water: generated.water,
                zones: generated.zones,
                earth_on_built,
                settle,
            },
        )
    }

    /// Whether `tool` may change every sample (the earth and water tools on a land its town follows), else `free`.
    fn all_free(&self, tool: LandTool) -> bool {
        self.earth_on_built && matches!(tool_kind(tool), ToolKind::Earth | ToolKind::Water)
    }

    /// How far sample (i, j) is clear of what is built (0 on built land, whatever the tools may shape: `free`).
    pub fn free(&self, i: f64, j: f64) -> f64 {
        (self.free)(i, j)
    }

    /// How far sample (i, j) may change under `tool`.
    pub fn free_for(&self, tool: LandTool, i: f64, j: f64) -> f64 {
        if self.all_free(tool) {
            1.0
        } else {
            (self.free)(i, j)
        }
    }

    /// The world's roads the editor knows.
    pub fn roads(&self) -> &[RoadPlan] {
        &self.world.roads
    }

    /// The world's roads as they are now: their decks kept dry from now on.
    pub fn set_roads(&mut self, roads: Vec<RoadPlan>) {
        self.world.roads = roads;
        self.decks = OnceCell::new();
    }

    /// The stroke under way, or None.
    pub fn current(&self) -> Option<&StrokeState> {
        self.active.as_ref()
    }

    pub fn can_undo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redone.is_empty()
    }

    /// A patch on the stacks as it is now (it holds the old values of what its stroke changed, or, undone, the new).
    pub fn patch(&self, id: u64) -> Option<&LandPatch> {
        self.patches.get(&id).map(|p| &p.0)
    }

    /// Starts a stroke of `brush` at world point (`x`, `z`); returns the samples it changed.
    pub fn begin(&mut self, brush: Brush, x: f64, z: f64) -> Option<LandRect> {
        if self.active.is_some() {
            self.end();
        }
        let base = Base {
            h: self.shadow.h.clone(),
            wl: self.shadow.wl.clone(),
            flow: Some(self.shadow.flow.clone()),
        };
        self.active = Some(stroke_of(brush, Some(&self.land), Some(base)));
        self.hint = None;
        self.last = aim_of(&brush, x, z);
        self.pending = 0.0;
        self.stamp_at(x, z, FIRST_DT)
    }

    /// The stroke dragged on to (`x`, `z`), `dt` seconds later; returns the samples it changed.
    pub fn move_to(&mut self, x: f64, z: f64, dt: f64) -> Option<LandRect> {
        let brush = self.active.as_ref()?.brush;
        self.pending += jmax(0.0, dt);
        if is_point(brush.radius) {
            return self.points_to(brush, x, z);
        }
        let spacing = jmax(SPACING_MIN, brush.radius / 4.0);
        let [px, pz] = self.last;
        let d = pmath::hypot(x - px, z - pz);
        if d < spacing {
            if self.pending < HOLD_EVERY
                || (tool_kind(brush.tool) != ToolKind::Earth && brush.tool != LandTool::Level)
            {
                return None;
            }
            let rect = self.stamp_at(px, pz, self.pending);
            self.pending = 0.0;
            return rect;
        }
        let n = (d / spacing).floor();
        let each = self.pending / n;
        let mut out = None;
        let mut k = 1.0;
        while k <= n {
            let r = self.stamp_at(
                px + ((x - px) * k * spacing) / d,
                pz + ((z - pz) * k * spacing) / d,
                each,
            );
            out = union_rect(out, r);
            k += 1.0;
        }
        self.last = [
            px + ((x - px) * n * spacing) / d,
            pz + ((z - pz) * n * spacing) / d,
        ];
        self.pending = 0.0;
        out
    }

    /// A whole stroke of `brush` along `points`, `dt` seconds between them (the TS default 1/60): its patch's id.
    pub fn stroke(&mut self, brush: Brush, points: &[[f64; 2]], dt: f64) -> Option<u64> {
        let first = points.first()?;
        self.begin(brush, first[0], first[1]);
        for p in &points[1..] {
            self.move_to(p[0], p[1], dt);
        }
        self.end()
    }

    /// What the stroke under way has cost so far at `prices` (0 if none); a `peak` or `range` what its ghost would cost.
    pub fn running(&self, prices: &LandPrices) -> f64 {
        let Some(stroke) = &self.active else {
            return 0.0;
        };
        let tool = stroke.brush.tool;
        if matches!(tool, LandTool::Peak | LandTool::Range) {
            let Some(m) = mountain_of(stroke) else {
                return 0.0;
            };
            let [x0, z0, x1, z1] = m.bounds;
            let mut moved = 0.0;
            let mut j = jmax(0.0, (z0 / LAND_CELL).ceil());
            while j < jmin(self.land.rows, (z1 / LAND_CELL).floor() + 1.0) {
                let mut i = jmax(0.0, (x0 / LAND_CELL).ceil());
                while i < jmin(self.land.cols, (x1 / LAND_CELL).floor() + 1.0) {
                    let fr = (self.free)(i, j);
                    if fr > 0.0 {
                        moved += (m.lift)(i * LAND_CELL, j * LAND_CELL) * fr;
                    }
                    i += 1.0;
                }
                j += 1.0;
            }
            return js::round(moved * LAND_CELL * LAND_CELL * prices.mountain);
        }
        let Some(patch) = self.patch_of(stroke) else {
            return 0.0;
        };
        self.cost_of(
            &patch,
            &Kept {
                tool: Some(tool),
                refund: false,
                priced: None,
            },
            prices,
        )
    }

    /// The ghost of the mountain a `peak` or `range` stroke under way would raise on release, every `step` m (the TS default 4).
    pub fn ghost(&self, step: f64) -> Option<MountainGhost> {
        let s = self.active.as_ref()?;
        if matches!(s.brush.tool, LandTool::Peak | LandTool::Range) {
            mountain_ghost(s, Some(step))
        } else {
            None
        }
    }

    /// Ends the stroke: the id of what it changed held before it (pushed on the undo stack), or None if it changed nothing.
    pub fn end(&mut self) -> Option<u64> {
        let mut stroke = self.active.take()?;
        let tool = stroke.brush.tool;
        if matches!(tool, LandTool::Peak | LandTool::Range) {
            let free = self.free.clone();
            let wet = self.wettable.as_deref();
            place_mountain(
                &mut self.land,
                &mut stroke,
                &*free,
                wet.map(|w| w as &dyn Fn(f64, f64) -> bool),
            );
        }
        self.hint = stroke.hint.clone();
        let mut priced = None;
        let cols = self.land.cols as usize;
        if let (Some(settle), true, ToolKind::Earth, Some(touched)) = (
            self.settle.as_mut(),
            self.earth_on_built,
            tool_kind(tool),
            stroke.touched,
        ) {
            priced = Some(Priced {
                rect: touched,
                h: cut(&self.land.h, cols, &touched),
                was: cut(&self.shadow.h, cols, &touched),
            });
            if let Some(more) = settle(&mut self.land, &touched, &self.shadow.h) {
                stroke.touched = union_rect(stroke.touched, Some(more));
            }
        }
        let patch = self.patch_of(&stroke)?;
        if !self.differ(&patch) {
            return None;
        }
        self.sync(&patch.rect, patch.cover.as_ref().map(|c| c.rect));
        Some(self.push(patch, Some(tool), priced))
    }

    /// Takes back the last stroke; returns the id of the patch that redoes it, or None if there is none.
    pub fn undo(&mut self) -> Option<u64> {
        if self.active.is_some() {
            self.end();
        }
        let id = self.undone.pop()?;
        self.swap(id);
        self.patches.get_mut(&id).unwrap().1.refund = true;
        self.redone.push(id);
        self.mark_edited();
        Some(id)
    }

    /// Forgets the strokes taken back.
    pub fn drop_redo(&mut self) {
        for id in self.redone.drain(..) {
            self.patches.remove(&id);
        }
    }

    /// Whether `tool` would do nothing at world point (`x`, `z`) (the cursor's red).
    pub fn refuses(&self, tool: LandTool, x: f64, z: f64) -> bool {
        let i = jmin(self.land.cols - 1.0, jmax(0.0, js::round(x / LAND_CELL)));
        let j = jmin(self.land.rows - 1.0, jmax(0.0, js::round(z / LAND_CELL)));
        if self.free_for(tool, i, j) <= 0.0 {
            return true;
        }
        matches!(tool, LandTool::Lake | LandTool::River)
            && self.wettable.as_ref().is_some_and(|w| !w(i, j))
    }

    /// Puts back the last stroke taken back; returns the id of the patch that undoes it again, or None if there is none.
    pub fn redo(&mut self) -> Option<u64> {
        if self.active.is_some() {
            self.end();
        }
        let id = self.redone.pop()?;
        self.swap(id);
        self.patches.get_mut(&id).unwrap().1.refund = false;
        self.undone.push(id);
        self.mark_edited();
        Some(id)
    }

    /// The land as it was first surveyed, as one more stroke (undone as one); returns what changed, or None.
    pub fn reset(&mut self) -> Option<LandRect> {
        if self.active.is_some() {
            self.end();
        }
        let (cols, rows) = (self.land.cols as usize, self.land.rows as usize);
        let (cw, cd) = (
            cover_span(self.land.cols) as usize,
            cover_span(self.land.rows) as usize,
        );
        let cells = differs(&self.land.cover, &self.original.cover, cw, cd);
        let flow = flows_of(&mut self.land).clone();
        let samples = union_rect(
            union_rect(
                differs(&self.land.h, &self.original.h, cols, rows),
                differs(&self.land.wl, &self.original.wl, cols, rows),
            ),
            differs(&flow, &self.original.flow, cols, rows),
        );
        let rect = union_rect(samples, cells.map(|c| cover_samples(&self.land, &c)))?;
        let cover_rect = cover_cells(&self.land, &rect);
        let patch = LandPatch {
            rect,
            h: Some(cut(&self.land.h, cols, &rect)),
            wl: Some(cut(&self.land.wl, cols, &rect)),
            flow: Some(cut(&flow, cols, &rect)),
            cover: Some(CoverPatch {
                rect: cover_rect,
                data: cut(&self.land.cover, cw, &cover_rect),
            }),
        };
        copy_rect(&self.original.h, &mut self.land.h, cols, &rect);
        copy_rect(&self.original.wl, &mut self.land.wl, cols, &rect);
        copy_rect(&self.original.flow, flows_of(&mut self.land), cols, &rect);
        copy_rect(&self.original.cover, &mut self.land.cover, cw, &cover_rect);
        self.sync(&rect, Some(cover_rect));
        self.push(patch, None, None);
        Some(rect)
    }

    /// What has changed since the land was first surveyed: its heights, its water (where it is wet), its cover.
    pub fn changed(&self) -> Changed {
        let (land, o) = (&self.land, &self.original);
        let (mut heights, mut water) = (false, false);
        let wet = |wl: i16, h: i16| wl != NONE && wl > h;
        for k in 0..land.h.len() {
            if heights && water {
                break;
            }
            if land.h[k] != o.h[k] {
                heights = true;
            }
            if wet(land.wl[k], land.h[k]) != wet(o.wl[k], o.h[k]) {
                water = true;
            }
        }
        Changed {
            heights,
            water,
            cover: land.cover != o.cover,
        }
    }

    /// The strokes kept, and the bytes their undo holds.
    pub fn stats(&self) -> EditorStats {
        EditorStats {
            undo: self.undone.len(),
            redo: self.redone.len(),
            bytes: self.bytes(),
            edited: self.land.edited,
        }
    }

    /// The water within `rect` (samples) as the sim's 1 m tiles: 1 wet, 0 on a bridge's deck; row-major over `tile_rect(rect)`.
    pub fn water_tiles(&self, rect: &LandRect) -> Vec<u8> {
        let t = self.tile_rect(rect);
        let w = (t.x1 - t.x0).max(0.0) as usize;
        let h = (t.z1 - t.z0).max(0.0) as usize;
        let mut out = vec![0_u8; w * h];
        let decks = self.deck_set();
        let width = self.world.width as usize;
        for z in t.z0 as usize..t.z1.max(t.z0) as usize {
            for x in t.x0 as usize..t.x1.max(t.x0) as usize {
                if wet_tile(&self.land, x as f64, z as f64) && !decks.contains(&(z * width + x)) {
                    out[(z - t.z0 as usize) * w + (x - t.x0 as usize)] = 1;
                }
            }
        }
        out
    }

    /// The 1 m tiles `water_tiles(rect)` covers, cut to the world.
    pub fn tile_rect(&self, rect: &LandRect) -> TileRect {
        let (w, d) = (self.world.width, self.world.depth);
        TileRect {
            x0: jmax(0.0, rect.i0 * LAND_CELL),
            z0: jmax(0.0, rect.j0 * LAND_CELL),
            x1: jmin(w, rect.i1 * LAND_CELL),
            z1: jmin(d, rect.j1 * LAND_CELL),
        }
    }

    /// The world's whole water mask as the sim walks it: `base` (else the generator's; none: dry), each tile whose
    /// sample's water changed since the land was surveyed taken from the land, the bridge decks dry.
    pub fn water(&self, base: Option<&Rle>) -> Rle {
        let (w, d) = (self.world.width as usize, self.world.depth as usize);
        let base = base.or(self.generated.water.as_ref());
        let mut mask = match base {
            Some(b) => unrle(b, w * d),
            None => vec![0; w * d],
        };
        let (cols, rows) = (self.land.cols as usize, self.land.rows as usize);
        let (land, o) = (&self.land, &self.original);
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                let now = land.wl[k] != NONE && land.wl[k] > land.h[k];
                if now == (o.wl[k] != NONE && o.wl[k] > o.h[k]) {
                    continue;
                }
                for z in (j * 2).saturating_sub(1)..=(d - 1).min(j * 2) {
                    for x in (i * 2).saturating_sub(1)..=(w - 1).min(i * 2) {
                        mask[z * w + x] = u8::from(now);
                    }
                }
            }
        }
        for &t in self.deck_set() {
            mask[t] = 0;
        }
        rle(&mask)
    }

    /// The woods, meadows, fields and water of the land as `meta.zones`, laid over `base` (else the generator's).
    pub fn zones_of(&self, base: Option<&[WorldZone]>) -> Vec<WorldZone> {
        let Some(base) = base.or(self.generated.zones.as_deref()) else {
            return land_zones(&self.land, true, true);
        };
        let Changed { water, cover, .. } = self.changed();
        merge_zones(base, &land_zones(&self.land, water, cover), water, cover)
    }

    /// What patch `id` costs at `prices` (negative: a refund); 0 for a patch no longer kept.
    pub fn cost(&self, id: u64, prices: &LandPrices) -> f64 {
        match self.patches.get(&id) {
            Some((patch, kept)) => self.cost_of(patch, kept, prices),
            None => 0.0,
        }
    }

    fn cost_of(&self, patch: &LandPatch, kept: &Kept, prices: &LandPrices) -> f64 {
        let kind = kept.tool.map(tool_kind);
        let reset = kind.is_none();
        let back = kept.refund != reset;
        let cols = self.land.cols as usize;
        let rect = &patch.rect;
        let w = (rect.i1 - rect.i0) as usize;
        let mut total = 0.0;
        let rows = rect.j0 as usize..rect.j1 as usize;
        let across = rect.i0 as usize..rect.i1 as usize;
        if let Some(ph) = &patch.h
            && matches!(
                kind,
                Some(ToolKind::Earth) | Some(ToolKind::Mountain) | None
            )
        {
            let mut moved = 0.0;
            if let Some(p) = &kept.priced {
                for k in 0..p.h.len() {
                    moved += (p.h[k] as f64 - p.was[k] as f64).abs();
                }
            } else {
                for j in rows.clone() {
                    for i in across.clone() {
                        moved += (self.land.h[j * cols + i] as f64
                            - ph[(j - rect.j0 as usize) * w + (i - rect.i0 as usize)] as f64)
                            .abs();
                    }
                }
            }
            total += (moved / 100.0)
                * LAND_CELL
                * LAND_CELL
                * if kind == Some(ToolKind::Earth) {
                    prices.earth
                } else {
                    prices.mountain
                };
        }
        if let (Some(ph), Some(pw)) = (&patch.h, &patch.wl)
            && matches!(kind, Some(ToolKind::Water) | None)
        {
            let mut wetted = 0.0;
            for j in rows.clone() {
                for i in across.clone() {
                    let (k, p) = (
                        j * cols + i,
                        (j - rect.j0 as usize) * w + (i - rect.i0 as usize),
                    );
                    let now = self.land.wl[k] != NONE && self.land.wl[k] > self.land.h[k];
                    if now != (pw[p] != NONE && pw[p] > ph[p]) {
                        wetted += 1.0;
                    }
                }
            }
            total += wetted * LAND_CELL * LAND_CELL * prices.water;
        }
        if let Some(c) = &patch.cover {
            let cw = cover_span(self.land.cols) as usize;
            let cwide = (c.rect.i1 - c.rect.i0) as usize;
            let price = |code: u8| match code {
                1 => prices.woods,
                2 => prices.meadow,
                3 => prices.fields,
                _ => prices.clear,
            };
            for r in c.rect.j0 as usize..c.rect.j1 as usize {
                for q in c.rect.i0 as usize..c.rect.i1 as usize {
                    let (now, then) = (
                        self.land.cover[r * cw + q],
                        c.data[(r - c.rect.j0 as usize) * cwide + (q - c.rect.i0 as usize)],
                    );
                    if now != then {
                        total += COVER_CELL * COVER_CELL * price(if back { then } else { now });
                    }
                }
            }
        }
        let dollars = js::round(total);
        if back { -dollars } else { dollars }
    }

    // ---- The stacks ----------------------------------------------------------------------------

    fn patch_of(&self, stroke: &StrokeState) -> Option<LandPatch> {
        let rect = stroke.touched?;
        let cols = self.land.cols as usize;
        if tool_kind(stroke.brush.tool) == ToolKind::Cover {
            let cells = cover_cells(&self.land, &rect);
            return Some(LandPatch {
                rect,
                h: None,
                wl: None,
                flow: None,
                cover: Some(CoverPatch {
                    rect: cells,
                    data: cut(
                        &self.shadow.cover,
                        cover_span(self.land.cols) as usize,
                        &cells,
                    ),
                }),
            });
        }
        Some(LandPatch {
            rect,
            h: Some(cut(&self.shadow.h, cols, &rect)),
            wl: Some(cut(&self.shadow.wl, cols, &rect)),
            flow: Some(cut(&self.shadow.flow, cols, &rect)),
            cover: None,
        })
    }

    /// A point brush dragged on to (`x`, `z`): a stamp on each grid point from the last one to the one nearest it.
    fn points_to(&mut self, brush: Brush, x: f64, z: f64) -> Option<LandRect> {
        let g = point_grid(brush.tool);
        let index = |v: f64| js::round((v - g.offset) / g.unit);
        let (ia, ja) = (index(self.last[0]), index(self.last[1]));
        let (ib, jb) = (index(x), index(z));
        let (n, m) = ((ib - ia).abs(), (jb - ja).abs());
        if n == 0.0 && m == 0.0 {
            if self.pending < HOLD_EVERY
                || (tool_kind(brush.tool) != ToolKind::Earth && brush.tool != LandTool::Level)
            {
                return None;
            }
            let rect = self.stamp_at(self.last[0], self.last[1], self.pending);
            self.pending = 0.0;
            return rect;
        }
        let each = self.pending / (n + m);
        let mut out = None;
        let (mut a, mut b) = (0.0, 0.0);
        let sign = |v: f64| {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        };
        while a < n || b < m {
            if (a + 0.5) / n < (b + 0.5) / m {
                a += 1.0;
            } else {
                b += 1.0;
            }
            self.last = [
                g.offset + (ia + sign(ib - ia) * a) * g.unit,
                g.offset + (ja + sign(jb - ja) * b) * g.unit,
            ];
            let r = self.stamp_at(self.last[0], self.last[1], each);
            out = union_rect(out, r);
        }
        self.pending = 0.0;
        out
    }

    fn stamp_at(&mut self, x: f64, z: f64, dt: f64) -> Option<LandRect> {
        let stroke = self.active.as_mut()?;
        let brush = stroke.brush;
        let all = self.earth_on_built
            && matches!(tool_kind(brush.tool), ToolKind::Earth | ToolKind::Water);
        let free = self.free.clone();
        let every = |_: f64, _: f64| 1.0;
        let f: &dyn Fn(f64, f64) -> f64 = if all { &every } else { &*free };
        let wet = self
            .wettable
            .as_deref()
            .map(|w| w as &dyn Fn(f64, f64) -> bool);
        stamp(
            &mut self.land,
            &brush,
            &crate::land_brush::Stamp { x, z, dt },
            stroke,
            f,
            wet,
        )
    }

    fn differ(&self, patch: &LandPatch) -> bool {
        let cols = self.land.cols as usize;
        fn same<T: PartialEq>(old: &[T], now: &[T], width: usize, r: &LandRect) -> bool {
            let w = (r.i1 - r.i0) as usize;
            for j in r.j0 as usize..r.j1 as usize {
                for i in r.i0 as usize..r.i1 as usize {
                    if old[(j - r.j0 as usize) * w + (i - r.i0 as usize)] != now[j * width + i] {
                        return false;
                    }
                }
            }
            true
        }
        if patch
            .h
            .as_ref()
            .is_some_and(|h| !same(h, &self.land.h, cols, &patch.rect))
        {
            return true;
        }
        if patch
            .wl
            .as_ref()
            .is_some_and(|h| !same(h, &self.land.wl, cols, &patch.rect))
        {
            return true;
        }
        let flow = self.land.flow.as_deref().unwrap_or(&[]);
        if patch
            .flow
            .as_ref()
            .is_some_and(|h| !same(h, flow, cols, &patch.rect))
        {
            return true;
        }
        patch.cover.as_ref().is_some_and(|c| {
            !same(
                &c.data,
                &self.land.cover,
                cover_span(self.land.cols) as usize,
                &c.rect,
            )
        })
    }

    /// The copy of the land before a stroke brought up to it over `rect` (samples) and `cells` (cover).
    fn sync(&mut self, rect: &LandRect, cells: Option<LandRect>) {
        let cols = self.land.cols as usize;
        copy_rect(&self.land.h, &mut self.shadow.h, cols, rect);
        copy_rect(&self.land.wl, &mut self.shadow.wl, cols, rect);
        copy_rect(flows_of(&mut self.land), &mut self.shadow.flow, cols, rect);
        let cells = cells.unwrap_or_else(|| cover_cells(&self.land, rect));
        copy_rect(
            &self.land.cover,
            &mut self.shadow.cover,
            cover_span(self.land.cols) as usize,
            &cells,
        );
    }

    fn swap(&mut self, id: u64) {
        let cols = self.land.cols as usize;
        let cw = cover_span(self.land.cols) as usize;
        flows_of(&mut self.land);
        let (patch, _) = self.patches.get_mut(&id).unwrap();
        let rect = patch.rect;
        if let Some(h) = patch.h.as_mut() {
            swap_rect(h, &mut self.land.h, &mut self.shadow.h, cols, &rect);
        }
        if let Some(wl) = patch.wl.as_mut() {
            swap_rect(wl, &mut self.land.wl, &mut self.shadow.wl, cols, &rect);
        }
        if let Some(flow) = patch.flow.as_mut() {
            swap_rect(
                flow,
                self.land.flow.as_mut().unwrap(),
                &mut self.shadow.flow,
                cols,
                &rect,
            );
        }
        if let Some(c) = patch.cover.as_mut() {
            swap_rect(
                &mut c.data,
                &mut self.land.cover,
                &mut self.shadow.cover,
                cw,
                &c.rect,
            );
        }
    }

    fn push(&mut self, patch: LandPatch, tool: Option<LandTool>, priced: Option<Priced>) -> u64 {
        let id = self.next;
        self.next += 1;
        self.patches.insert(
            id,
            (
                patch,
                Kept {
                    tool,
                    refund: false,
                    priced,
                },
            ),
        );
        self.undone.push(id);
        self.drop_redo();
        while self.undone.len() > 1
            && (self.undone.len() > UNDO_STROKES || self.bytes() > UNDO_BYTES)
        {
            let gone = self.undone.remove(0);
            self.patches.remove(&gone);
        }
        self.mark_edited();
        id
    }

    fn bytes(&self) -> usize {
        self.undone
            .iter()
            .chain(&self.redone)
            .map(|id| patch_bytes(&self.patches[id].0))
            .sum()
    }

    /// `land.edited`: shaped before the editor had it, or differing now from how it was surveyed.
    fn mark_edited(&mut self) {
        let o = &self.original;
        let land = &self.land;
        let flow = land.flow.as_deref().unwrap_or(&o.flow);
        self.land.edited = self.edited_before
            || land.h != o.h
            || land.wl != o.wl
            || flow != o.flow.as_slice()
            || land.cover != o.cover;
    }

    fn deck_set(&self) -> &HashSet<usize> {
        self.decks.get_or_init(|| {
            let mut set = HashSet::new();
            let (w, d) = (self.world.width, self.world.depth);
            for r in &self.world.roads {
                for span in bridge_spans(r) {
                    deck_tiles(r, span, w, d, |t| {
                        set.insert(t);
                    });
                }
            }
            set
        })
    }
}

/// How far past the water a bridge's deck reaches (m: `macro.ts` `DECK_PAST`).
const DECK_PAST: f64 = 2.0;

/// The 1 m tiles under road `road`'s deck over `span` (`macro.ts` `deckTiles`, here until G-07 ports macro).
pub fn deck_tiles(road: &RoadPlan, span: [f64; 2], w: f64, d: f64, mut each: impl FnMut(usize)) {
    let ls = lengths(&road.points);
    let (a, b) = (
        point_at(&road.points, span[0], &ls).p,
        point_at(&road.points, span[1], &ls).p,
    );
    let big_r = road.width / 2.0 + DECK_PAST;
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    let len2 = if len2 == 0.0 { 1.0 } else { len2 };
    let mut z = jmax(0.0, (jmin(a[1], b[1]) - big_r).floor());
    while z < jmin(d, (jmax(a[1], b[1]) + big_r).ceil()) {
        let mut x = jmax(0.0, (jmin(a[0], b[0]) - big_r).floor());
        while x < jmin(w, (jmax(a[0], b[0]) + big_r).ceil()) {
            let t = jmax(
                0.0,
                jmin(1.0, ((x + 0.5 - a[0]) * dx + (z + 0.5 - a[1]) * dz) / len2),
            );
            if pmath::hypot(x + 0.5 - a[0] - dx * t, z + 0.5 - a[1] - dz * t) <= big_r {
                each((z * w + x) as usize);
            }
            x += 1.0;
        }
        z += 1.0;
    }
}

// ---- The draft ------------------------------------------------------------------------------

/// `draft` on `editor`'s land, for the town file and step 2 (see the TS's `applyLand`).
pub fn apply_land(draft: &NeighbourhoodDraft, editor: &LandEditor) -> NeighbourhoodDraft {
    let Some(open) = &draft.open else {
        return draft.clone();
    };
    let mut rest = open.clone();
    rest.land = None;
    if !editor.land.edited {
        if open.land.as_ref().is_some_and(|l| l.seeded == "follow") {
            return draft.clone();
        }
        return NeighbourhoodDraft {
            open: Some(rest),
            ..draft.clone()
        };
    }
    let changed = editor.changed();
    if changed.water {
        rest.water = editor.water(Some(editor.generated.water.as_ref().unwrap_or(&open.water)));
    }
    if changed.water || changed.cover {
        rest.zones = editor.zones_of(Some(
            editor.generated.zones.as_deref().unwrap_or(&open.zones),
        ));
    }
    rest.land = Some(editor.land.clone());
    NeighbourhoodDraft {
        open: Some(rest),
        ..draft.clone()
    }
}

/// A rough survey of a generated world's land without the renderer (see the TS's `surveyDraft`).
pub fn survey_draft(draft: &NeighbourhoodDraft) -> Land {
    let (w, d) = (draft.width, draft.depth);
    let cols = (w / LAND_CELL).ceil();
    let rows = (d / LAND_CELL).ceil();
    let (cw, cd) = (cover_span(cols), cover_span(rows));
    let n = (cols * rows) as usize;
    let mut land = Land {
        cols,
        rows,
        h: vec![0; n],
        wl: vec![NONE; n],
        cover: vec![0; (cw * cd) as usize],
        flow: None,
        seeded: "drawn".into(),
        edited: false,
    };
    let open = draft.open.as_ref();
    let relief = open.and_then(|o| o.relief.as_ref());
    let water = open.map(|o| unrle(&o.water, (w * d) as usize));
    for j in 0..rows as usize {
        for i in 0..cols as usize {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let k = j * cols as usize + i;
            if let Some(r) = relief {
                let gx = jmin(r.cols - 1.0, jmax(0.0, x / r.cell - 0.5));
                let gz = jmin(r.rows - 1.0, jmax(0.0, z / r.cell - 0.5));
                let (x0, z0) = (gx.floor(), gz.floor());
                let (x1, z1) = (jmin(r.cols - 1.0, x0 + 1.0), jmin(r.rows - 1.0, z0 + 1.0));
                let (u, v) = (gx - x0, gz - z0);
                let at = |c: f64, q: f64| r.h[(q * r.cols + c) as usize];
                land.h[k] = js::round(
                    ((at(x0, z0) * (1.0 - u) + at(x1, z0) * u) * (1.0 - v)
                        + (at(x0, z1) * (1.0 - u) + at(x1, z1) * u) * v)
                        * 10.0,
                ) as i16;
            }
            if let Some(m) = &water
                && m[(jmin(d - 1.0, z) * w + jmin(w - 1.0, x)) as usize] != 0
            {
                land.wl[k] = SEA_CM;
                land.h[k] = SEA_CM - 100;
            }
        }
    }
    let zones = open.map(|o| o.zones.as_slice()).unwrap_or(&[]);
    for (kind, code) in [
        (ZoneKind::Fields, COVER.fields),
        (ZoneKind::Meadow, COVER.meadow),
        (ZoneKind::Woods, COVER.woods),
    ] {
        for zone in zones.iter().filter(|z| z.kind == kind) {
            let poly = &zone.poly;
            let (xs, zs): (Vec<f64>, Vec<f64>) = poly.iter().map(|p| (p[0], p[1])).unzip();
            let lo = |v: &[f64]| v.iter().fold(f64::INFINITY, |a, &b| jmin(a, b));
            let hi = |v: &[f64]| v.iter().fold(f64::NEG_INFINITY, |a, &b| jmax(a, b));
            let (c0, c1) = (
                jmax(0.0, (lo(&xs) / COVER_CELL).floor()),
                jmin(cw, (hi(&xs) / COVER_CELL).ceil()),
            );
            let (r0, r1) = (
                jmax(0.0, (lo(&zs) / COVER_CELL).floor()),
                jmin(cd, (hi(&zs) / COVER_CELL).ceil()),
            );
            let mut r = r0;
            while r < r1 {
                let mut c = c0;
                while c < c1 {
                    if inside(poly, (c + 0.5) * COVER_CELL, (r + 0.5) * COVER_CELL) {
                        land.cover[(r * cw + c) as usize] = code;
                    }
                    c += 1.0;
                }
                r += 1.0;
            }
        }
    }
    land
}

#[cfg(test)]
mod tests {
    //! landBrush.test.ts, the cases that need the editor (the 3 on the brushes alone are in `land_brush.rs`), the same
    //! cases and values. Left out: the town check of "a straight cross of rivers" (`townProblems`: G-08's).
    use super::*;
    use crate::land::{blank_land, flow_of, height_at, wet_at};
    use crate::land_brush::{POINT, settle_water};
    use client_base::noise::fbm;
    use client_base::protocol_town::RoadEnd;

    const PRICES: LandPrices = LandPrices {
        earth: 3.0,
        mountain: 0.02,
        water: 2.0,
        woods: 6.0,
        meadow: 1.0,
        fields: 2.0,
        clear: 1.5,
    };
    const FREE: fn(f64, f64) -> f64 = |_, _| 1.0;

    fn land_of(size: f64, fill: impl Fn(f64, f64) -> f64) -> Land {
        let mut land = blank_land(size, size, "drawn");
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                land.h[j * cols + i] =
                    js::round(fill(i as f64 * LAND_CELL, j as f64 * LAND_CELL) * 100.0) as i16;
            }
        }
        land
    }
    fn flat(size: f64) -> Land {
        land_of(size, |_, _| 0.0)
    }
    fn editor(land: Land) -> LandEditor {
        LandEditor::new(land, Box::new(FREE), LandEditorOptions::default())
    }
    #[derive(Clone, PartialEq, Debug)]
    struct Bytes(Vec<i16>, Vec<i16>, Vec<u8>);
    fn bytes(land: &Land) -> Bytes {
        Bytes(land.h.clone(), land.wl.clone(), land.cover.clone())
    }
    fn at(land: &Land, x: f64, z: f64) -> usize {
        (js::round(z / LAND_CELL) * land.cols + js::round(x / LAND_CELL)) as usize
    }
    fn brush(tool: LandTool, radius: f64, strength: f64) -> Brush {
        Brush {
            tool,
            radius,
            strength,
            height: None,
        }
    }
    fn stroke(e: &mut LandEditor, b: Brush, points: &[[f64; 2]]) -> Option<u64> {
        e.begin(b, points[0][0], points[0][1]);
        for p in &points[1..] {
            e.move_to(p[0], p[1], 1.0 / 60.0);
        }
        e.end()
    }
    fn line(a: [f64; 2], b: [f64; 2], n: usize) -> Vec<[f64; 2]> {
        (0..=n)
            .map(|k| {
                [
                    a[0] + ((b[0] - a[0]) * k as f64) / n as f64,
                    a[1] + ((b[1] - a[1]) * k as f64) / n as f64,
                ]
            })
            .collect()
    }
    fn hold(p: [f64; 2], seconds: f64) -> Vec<[f64; 2]> {
        vec![p; js::round(seconds * 60.0) as usize]
    }
    fn wet_k(land: &Land, k: usize) -> bool {
        let c = land.cols as usize;
        wet_at(land, (k % c) as f64, (k / c) as f64)
    }
    fn way(land: &Land, x: f64, z: f64) -> [f64; 2] {
        flow_of(land.flow.as_ref().unwrap()[at(land, x, z)]).unwrap()
    }

    // ---- shape tools ----

    #[test]
    fn raise_lifts_the_middle_most_and_leaves_the_land_past_the_radius_lower_takes_it_down() {
        let mut e = editor(flat(256.0));
        stroke(
            &mut e,
            brush(LandTool::Raise, 20.0, 0.5),
            &hold([128.0, 128.0], 1.0),
        );
        let l = &e.land;
        let middle = l.h[at(l, 128.0, 128.0)];
        assert!(middle > 300);
        assert!(l.h[at(l, 138.0, 128.0)] > 0);
        assert!(l.h[at(l, 138.0, 128.0)] < middle);
        assert_eq!(l.h[at(l, 150.0, 128.0)], 0);
        stroke(
            &mut e,
            brush(LandTool::Lower, 20.0, 0.5),
            &hold([128.0, 128.0], 2.0),
        );
        assert!(e.land.h[at(&e.land, 128.0, 128.0)] < -200);
    }

    #[test]
    fn smooth_evens_rough_land_flatten_brings_it_to_the_height_at_the_press_level_takes_a_peak_down()
     {
        let spread = |land: &Land| {
            let (mut sum, mut sq, mut n) = (0.0, 0.0, 0.0);
            let mut z = 110.0;
            while z <= 146.0 {
                let mut x = 110.0;
                while x <= 146.0 {
                    let v = land.h[at(land, x, z)] as f64;
                    (sum, sq, n) = (sum + v, sq + v * v, n + 1.0);
                    x += 2.0;
                }
                z += 2.0;
            }
            (sq / n - (sum / n) * (sum / n)).sqrt()
        };
        let mut rough = editor(land_of(256.0, |x, z| {
            fbm(x / 6.0, z / 6.0, 3.0, 3, 0.0) * 8.0
        }));
        let before = spread(&rough.land);
        stroke(
            &mut rough,
            brush(LandTool::Smooth, 30.0, 1.0),
            &hold([128.0, 128.0], 1.0),
        );
        assert!(spread(&rough.land) < before * 0.5);

        let mut slope = editor(land_of(256.0, |x, _| x / 20.0));
        let mut pts = vec![[128.0, 128.0]];
        pts.extend(line([128.0, 128.0], [140.0, 128.0], 20));
        pts.extend(hold([140.0, 128.0], 1.0));
        stroke(&mut slope, brush(LandTool::Flatten, 24.0, 1.0), &pts);
        for x in [124.0, 128.0, 134.0, 140.0] {
            assert!((slope.land.h[at(&slope.land, x, 128.0)] as i32 - 640).abs() <= 2);
        }

        let mut peak = editor(land_of(256.0, |x, z| {
            0.0_f64.max(20.0 - ((x - 128.0).powi(2) + (z - 128.0).powi(2)).sqrt() / 2.0)
        }));
        stroke(
            &mut peak,
            brush(LandTool::Level, 40.0, 1.0),
            &hold([128.0, 128.0], 2.0),
        );
        assert!(peak.land.h[at(&peak.land, 128.0, 128.0)] < 1400);
    }

    // ---- water tools ----

    #[test]
    fn a_lake_sits_level_at_the_ground_at_the_press_less_10_cm_its_bed_dug_a_bank_round_it() {
        let land = land_of(256.0, |x, _| 10.0 + x / 25.0);
        let press = js::round(height_at(&land, 128.0, 128.0) * 100.0) as i16;
        let mut e = editor(land);
        stroke(
            &mut e,
            brush(LandTool::Lake, 16.0, 0.5),
            &line([128.0, 128.0], [150.0, 128.0], 10),
        );
        let l = &e.land;
        let mut levels = HashSet::new();
        let mut wet = 0;
        for k in 0..l.h.len() {
            if l.wl[k] == NONE {
                continue;
            }
            levels.insert(l.wl[k]);
            assert!(l.wl[k] > l.h[k]);
            wet += 1;
        }
        assert_eq!(levels, HashSet::from([press - 10]));
        assert!(wet > 150);
        assert_eq!(l.wl[at(l, 128.0, 128.0)] - l.h[at(l, 128.0, 128.0)], 225);
        assert!(l.h[at(l, 128.0 - 18.0, 128.0)] > press - 10);
    }

    fn with_sea(mut land: Land) -> Land {
        for k in 0..land.h.len() {
            if land.h[k] < SEA_CM {
                land.wl[k] = SEA_CM;
            }
        }
        land
    }

    #[test]
    fn a_lake_begun_on_the_sea_pushes_the_sea_inland() {
        let mut e = editor(with_sea(land_of(
            256.0,
            |x, _| if x < 60.0 { -2.0 } else { 0.5 },
        )));
        stroke(
            &mut e,
            brush(LandTool::Lake, 12.0, 0.5),
            &line([56.0, 128.0], [100.0, 128.0], 20),
        );
        assert!(wet_at(&e.land, 45.0, 64.0));
        assert_eq!(e.land.wl[at(&e.land, 90.0, 128.0)], SEA_CM);
    }

    #[test]
    fn a_river_dragged_downhill_steps_down_with_the_land_and_takes_the_seas_level_where_it_meets_it()
     {
        let mut e = editor(with_sea(land_of(512.0, |x, _| {
            if x < 40.0 {
                -3.0
            } else {
                0.5 + (x - 40.0) / 30.0 + fbm(x / 20.0, 3.0, 5.0, 2, 0.0) * 2.0
            }
        })));
        let path = line([400.0, 256.0], [20.0, 260.0], 120);
        stroke(&mut e, brush(LandTool::River, 6.0, 0.4), &path);
        let mut last = i16::MAX;
        for &[x, z] in &path {
            let k = at(&e.land, x, z);
            assert!(wet_k(&e.land, k));
            assert!(e.land.wl[k] <= last);
            last = e.land.wl[k];
        }
        assert_eq!(last, SEA_CM);
        assert!(e.hint.is_none());
    }

    #[test]
    fn a_river_dragged_uphill_is_made_all_the_way() {
        let up = land_of(512.0, |x, _| x / 10.0);
        let was = up.h.clone();
        let mut e = editor(up);
        stroke(
            &mut e,
            brush(LandTool::River, 6.0, 0.4),
            &line([100.0, 256.0], [300.0, 256.0], 80),
        );
        assert!(e.hint.is_none());
        let l = &e.land;
        let mut last = l.wl[at(l, 100.0, 256.0)];
        let mut x = 100.0;
        while x <= 300.0 {
            let k = at(l, x, 256.0);
            assert_ne!(l.wl[k], NONE, "{x}");
            assert!(l.wl[k] >= last);
            assert!(l.wl[k] - last <= 130);
            assert!(l.wl[k] <= was[k] - 40);
            last = l.wl[k];
            assert!(
                flow_of(l.flow.as_ref().unwrap()[k]).unwrap()[0] < -0.9,
                "{x}"
            );
            x += 2.0;
        }
        assert!(last > 2700);
    }

    #[test]
    fn a_river_cuts_a_gorge_through_a_narrow_ridge_over_a_high_one_it_climbs_and_runs_down_both_sides()
     {
        let level = |x: f64, land: &Land| land.wl[at(land, x, 256.0)];
        let mut low = editor(land_of(512.0, |x, _| {
            5.0 + 4.0 * 0.0_f64.max(1.0 - (x - 200.0).abs() / 12.0)
        }));
        stroke(
            &mut low,
            brush(LandTool::River, 6.0, 0.4),
            &line([60.0, 256.0], [340.0, 256.0], 100),
        );
        let mut x = 60.0;
        while x <= 340.0 {
            assert_eq!(level(x, &low.land), 460, "{x}");
            x += 2.0;
        }
        assert!(low.land.h[at(&low.land, 200.0, 256.0)] < 460);
        let mut high = editor(land_of(512.0, |x, _| {
            5.0 + 20.0 * 0.0_f64.max(1.0 - (x - 200.0).abs() / 30.0)
        }));
        stroke(
            &mut high,
            brush(LandTool::River, 6.0, 0.4),
            &line([60.0, 256.0], [340.0, 256.0], 100),
        );
        let mut x = 60.0;
        while x <= 340.0 {
            assert_ne!(level(x, &high.land), NONE, "{x}");
            x += 2.0;
        }
        assert!(level(200.0, &high.land) > 1500);
        let w = |x: f64| way(&high.land, x, 256.0)[0];
        for x in [180.0, 190.0] {
            assert!(w(x) < -0.9);
        }
        for x in [210.0, 220.0] {
            assert!(w(x) > 0.9);
        }
        assert!(w(100.0) < -0.9);
        assert!(w(300.0) > 0.9);
    }

    #[test]
    fn a_river_cross_on_hilly_land_both_rivers_made_from_edge_to_edge() {
        let hills = land_of(512.0, |x, z| {
            20.0 + fbm(x / 90.0, z / 90.0, 11.0, 3, 0.0) * 40.0
        });
        let was = hills.h.clone();
        let mut e = editor(hills);
        stroke(
            &mut e,
            brush(LandTool::River, 12.0, 0.5),
            &line([4.0, 256.0], [508.0, 256.0], 250),
        );
        stroke(
            &mut e,
            brush(LandTool::River, 12.0, 0.5),
            &line([256.0, 4.0], [256.0, 508.0], 250),
        );
        assert!(e.hint.is_none());
        let l = &e.land;
        let mut s = 4.0;
        while s <= 508.0 {
            for [x, z] in [[s, 256.0], [256.0, s]] {
                assert!(wet_at(l, x / LAND_CELL, z / LAND_CELL), "{x}, {z}");
            }
            s += 2.0;
        }
        let (mut downhill, mut uphill) = (0, 0);
        let mut s = 20.0;
        while s <= 490.0 {
            for (x, z, ax) in [(s, 256.0, 0), (256.0, s, 1)] {
                let k = at(l, x, z);
                let k2 = at(
                    l,
                    x + if ax == 1 { 0.0 } else { 6.0 },
                    z + if ax == 1 { 6.0 } else { 0.0 },
                );
                assert!(was[k] as i32 - l.wl[k] as i32 <= 600 + 300, "{x}, {z}");
                if (x - 256.0).abs() < 30.0 && (z - 256.0).abs() < 30.0 {
                    continue;
                }
                let fall = l.wl[k] as i32 - l.wl[k2] as i32;
                if fall.abs() < 20 {
                    continue;
                }
                let v = flow_of(l.flow.as_ref().unwrap()[k]).unwrap()[ax];
                if if fall > 0 { v > 0.5 } else { v < -0.5 } {
                    downhill += 1;
                } else {
                    uphill += 1;
                }
            }
            s += 2.0;
        }
        assert!(downhill > 50);
        assert!((uphill as f64) < downhill as f64 * 0.1);
    }

    #[test]
    fn dry_takes_the_water_away_and_fills_its_bed() {
        let mut e = editor(land_of(256.0, |_, _| 5.0));
        stroke(&mut e, brush(LandTool::Lake, 16.0, 0.5), &[[128.0, 128.0]]);
        assert!(wet_at(&e.land, 64.0, 64.0));
        stroke(&mut e, brush(LandTool::Dry, 24.0, 1.0), &[[128.0, 128.0]]);
        assert!(e.land.wl.iter().all(|&w| w == NONE));
        assert!(e.land.h[at(&e.land, 128.0, 128.0)] >= 490);
    }

    #[test]
    fn a_river_runs_along_the_drag_round_a_bend_too_a_lake_dry_and_raised_ground_take_its_way_away()
    {
        let mut e = editor(land_of(256.0, |_, _| 3.0));
        let mut path = line([30.0, 64.0], [200.0, 64.0], 60);
        path.extend(line([200.0, 64.0], [200.0, 200.0], 50).into_iter().skip(1));
        stroke(&mut e, brush(LandTool::River, 6.0, 0.4), &path);
        {
            let l = &e.land;
            let flow = l.flow.as_ref().unwrap();
            for (k, &f) in flow.iter().enumerate() {
                if wet_k(l, k) {
                    assert_ne!(f, 0);
                }
            }
            for x in [40.0, 80.0, 120.0, 160.0] {
                for dz in [-4.0, 0.0, 4.0] {
                    assert!(way(l, x, 64.0 + dz)[0] > 0.95);
                }
            }
            for z in [110.0, 150.0, 190.0] {
                for dx in [-4.0, 0.0, 4.0] {
                    assert!(way(l, 200.0 + dx, z)[1] > 0.95);
                }
            }
            let bend = way(l, 196.0, 68.0);
            assert!(bend[0] > 0.1);
            assert!(bend[1] > 0.1);
            for k in 0..l.h.len() {
                if l.wl[k] == NONE {
                    assert_eq!(flow[k], 0);
                }
            }
        }
        stroke(&mut e, brush(LandTool::Lake, 10.0, 0.4), &[[80.0, 64.0]]);
        assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 80.0, 64.0)], 0);
        assert!(way(&e.land, 140.0, 64.0)[0] > 0.95);
        stroke(&mut e, brush(LandTool::Dry, 8.0, 1.0), &[[140.0, 64.0]]);
        assert_eq!(e.land.wl[at(&e.land, 140.0, 64.0)], NONE);
        assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 140.0, 64.0)], 0);
        stroke(
            &mut e,
            brush(LandTool::Raise, 8.0, 1.0),
            &hold([200.0, 150.0], 1.0),
        );
        assert_eq!(e.land.wl[at(&e.land, 200.0, 150.0)], NONE);
        assert_eq!(e.land.flow.as_ref().unwrap()[at(&e.land, 200.0, 150.0)], 0);
    }

    #[test]
    fn a_river_drawn_into_another_runs_on_into_it_and_the_other_keeps_its_way() {
        let mut e = editor(land_of(256.0, |_, _| 3.0));
        stroke(
            &mut e,
            brush(LandTool::River, 6.0, 0.4),
            &line([20.0, 128.0], [236.0, 128.0], 80),
        );
        stroke(
            &mut e,
            brush(LandTool::River, 4.0, 0.4),
            &line([128.0, 20.0], [128.0, 118.0], 50),
        );
        for z in [40.0, 80.0, 110.0, 118.0] {
            assert!(way(&e.land, 128.0, z)[1] > 0.9);
        }
        for x in [100.0, 124.0, 128.0, 132.0, 160.0] {
            assert!(way(&e.land, x, 128.0)[0] > 0.95);
        }
    }

    #[test]
    fn a_river_drawn_back_over_another_from_dry_land_turns_it_round_one_begun_in_its_water_leaves_its_way()
     {
        let mut e = editor(land_of(256.0, |_, _| 3.0));
        stroke(
            &mut e,
            brush(LandTool::River, 6.0, 0.4),
            &line([30.0, 128.0], [226.0, 128.0], 80),
        );
        for x in [60.0, 128.0, 200.0] {
            assert!(way(&e.land, x, 128.0)[0] > 0.95);
        }
        stroke(
            &mut e,
            brush(LandTool::River, 6.0, 0.4),
            &line([128.0, 128.0], [40.0, 128.0], 40),
        );
        for x in [60.0, 100.0] {
            for dz in [-4.0, 0.0, 4.0] {
                assert!(way(&e.land, x, 128.0 + dz)[0] > 0.95);
            }
        }
        stroke(
            &mut e,
            brush(LandTool::River, 6.0, 0.4),
            &line([240.0, 128.0], [40.0, 128.0], 90),
        );
        for x in [60.0, 100.0, 160.0, 200.0] {
            for dz in [-4.0, 0.0, 4.0] {
                assert!(way(&e.land, x, 128.0 + dz)[0] < -0.95);
            }
        }
    }

    #[test]
    fn the_water_settles_raised_sea_dries_out_ground_lowered_by_the_sea_fills_from_it() {
        let mut e = editor(with_sea(land_of(
            128.0,
            |x, _| if x < 40.0 { -2.0 } else { 0.2 },
        )));
        stroke(
            &mut e,
            brush(LandTool::Raise, 10.0, 1.0),
            &hold([20.0, 64.0], 1.0),
        );
        assert!(!wet_at(&e.land, 10.0, 32.0));
        assert_eq!(e.land.wl[at(&e.land, 20.0, 64.0)], NONE);
        stroke(
            &mut e,
            brush(LandTool::Lower, 10.0, 1.0),
            &hold([46.0, 100.0], 1.0),
        );
        assert_eq!(e.land.wl[at(&e.land, 46.0, 100.0)], SEA_CM);
        stroke(
            &mut e,
            brush(LandTool::Lower, 10.0, 1.0),
            &hold([100.0, 100.0], 1.0),
        );
        assert_eq!(e.land.wl[at(&e.land, 100.0, 100.0)], NONE);
        let all = LandRect {
            i0: 0.0,
            j0: 0.0,
            i1: e.land.cols,
            j1: e.land.rows,
        };
        assert_eq!(settle_water(&mut e.land, &all, None), all);
    }

    // ---- cover and mountains ----

    #[test]
    fn the_cover_tools_paint_4_m_cells_where_the_falloff_is_over_a_half() {
        let mut e = editor(flat(256.0));
        stroke(&mut e, brush(LandTool::Woods, 20.0, 1.0), &[[128.0, 128.0]]);
        let cw = cover_span(e.land.cols) as usize;
        let cell = |l: &Land, x: f64, z: f64| {
            l.cover[(z / 4.0).floor() as usize * cw + (x / 4.0).floor() as usize]
        };
        assert_eq!(cell(&e.land, 128.0, 128.0), COVER.woods);
        assert_eq!(cell(&e.land, 138.0, 128.0), COVER.woods);
        assert_eq!(cell(&e.land, 146.0, 128.0), COVER.open);
        stroke(&mut e, brush(LandTool::Fields, 8.0, 1.0), &[[128.0, 128.0]]);
        assert_eq!(cell(&e.land, 128.0, 128.0), COVER.fields);
        stroke(&mut e, brush(LandTool::Clear, 40.0, 1.0), &[[128.0, 128.0]]);
        assert!(e.land.cover.iter().all(|&c| c == COVER.open));
    }

    #[test]
    fn a_peak_and_a_range_go_up_on_release_with_a_ghost_while_dragging() {
        let mut e = editor(flat(512.0));
        e.begin(
            Brush {
                tool: LandTool::Peak,
                radius: 60.0,
                strength: 1.0,
                height: Some(50.0),
            },
            200.0,
            200.0,
        );
        e.move_to(256.0, 256.0, 0.1);
        let ghost = e.ghost(4.0).unwrap();
        assert!(ghost.lift.iter().cloned().fold(f32::NEG_INFINITY, f32::max) > 25.0);
        assert!(e.land.h.iter().all(|&h| h == 0));
        assert!(e.end().is_some());
        let l = &e.land;
        assert!(l.h[at(l, 256.0, 256.0)] >= 2990);
        assert!(l.h[at(l, 256.0, 256.0)] <= 5000);
        assert_eq!(l.h[at(l, 256.0 + 62.0, 256.0)], 0);

        let mut e2 = editor(flat(512.0));
        stroke(
            &mut e2,
            Brush {
                tool: LandTool::Range,
                radius: 40.0,
                strength: 1.0,
                height: Some(30.0),
            },
            &line([100.0, 256.0], [400.0, 256.0], 30),
        );
        for x in [120.0, 200.0, 300.0, 380.0] {
            assert!(e2.land.h[at(&e2.land, x, 256.0)] > 1500);
        }
        assert_eq!(e2.land.h[at(&e2.land, 250.0, 256.0 + 45.0)], 0);
        assert!(
            e2.stroke(
                brush(LandTool::Raise, 10.0, 1.0),
                &[[50.0, 50.0], [60.0, 50.0], [70.0, 50.0]],
                1.0 / 60.0
            )
            .is_some()
        );
        assert!(
            e2.stroke(brush(LandTool::Raise, 10.0, 1.0), &[], 1.0 / 60.0)
                .is_none()
        );
    }

    // ---- undo ----

    #[test]
    fn undo_and_redo_give_back_a_rivers_way_byte_for_byte_over_a_hill_it_climbs_too_reset_stills_it()
     {
        let land = land_of(256.0, |x, z| {
            4.0 + fbm(x / 30.0, z / 30.0, 9.0, 3, 0.0) * 3.0
                + 0.0_f64.max(14.0 - ((x - 125.0).powi(2) + (z - 120.0).powi(2)).sqrt() / 4.0)
        });
        let mut e = editor(land);
        let before = (
            e.land.h.clone(),
            e.land.wl.clone(),
            e.land.flow.clone().unwrap(),
        );
        stroke(
            &mut e,
            brush(LandTool::River, 8.0, 0.5),
            &line([20.0, 40.0], [230.0, 200.0], 90),
        );
        let after = e.land.flow.clone().unwrap();
        assert!(after.iter().any(|&v| v != 0));
        assert!(
            after
                .iter()
                .any(|&v| v != 0 && flow_of(v).unwrap()[0] < -0.5)
        );
        stroke(
            &mut e,
            brush(LandTool::River, 5.0, 0.5),
            &line([20.0, 220.0], [120.0, 120.0], 50),
        );
        let twice = e.land.flow.clone().unwrap();
        e.undo();
        assert_eq!(e.land.flow.as_ref().unwrap(), &after);
        e.undo();
        assert_eq!(e.land.flow.as_ref().unwrap(), &before.2);
        assert_eq!(e.land.h, before.0);
        assert_eq!(e.land.wl, before.1);
        e.redo();
        e.redo();
        assert_eq!(e.land.flow.as_ref().unwrap(), &twice);
        e.reset();
        assert!(e.land.flow.as_ref().unwrap().iter().all(|&v| v == 0));
        e.undo();
        assert_eq!(e.land.flow.as_ref().unwrap(), &twice);
    }

    #[test]
    fn undo_gives_back_every_byte_redo_puts_the_stroke_back_reset_goes_back_to_the_survey() {
        let mut land = land_of(512.0, |x, z| fbm(x / 80.0, z / 80.0, 9.0, 3, 0.0) * 20.0);
        for k in 0..land.h.len() {
            if land.h[k] < 600 {
                land.wl[k] = 600;
            }
        }
        let mut e = editor(land);
        let mut states = vec![bytes(&e.land)];
        let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
            (
                brush(LandTool::Raise, 30.0, 0.7),
                line([100.0, 100.0], [300.0, 200.0], 40),
            ),
            (
                brush(LandTool::Lake, 20.0, 0.5),
                line([300.0, 300.0], [340.0, 320.0], 40),
            ),
            (
                brush(LandTool::River, 5.0, 0.5),
                line([450.0, 50.0], [200.0, 400.0], 60),
            ),
            (
                brush(LandTool::Woods, 40.0, 1.0),
                line([50.0, 400.0], [200.0, 450.0], 40),
            ),
            (
                brush(LandTool::Smooth, 25.0, 1.0),
                line([100.0, 100.0], [400.0, 400.0], 40),
            ),
            (
                Brush {
                    tool: LandTool::Peak,
                    radius: 60.0,
                    strength: 1.0,
                    height: Some(40.0),
                },
                vec![[250.0, 250.0]],
            ),
            (
                brush(LandTool::Dry, 30.0, 1.0),
                line([300.0, 300.0], [320.0, 320.0], 40),
            ),
        ];
        for (b, points) in &strokes {
            stroke(&mut e, *b, points);
            states.push(bytes(&e.land));
        }
        assert!(e.land.edited);
        for n in (0..strokes.len()).rev() {
            assert!(e.undo().is_some());
            assert_eq!(bytes(&e.land), states[n]);
        }
        assert!(e.undo().is_none());
        assert!(!e.land.edited);
        for state in states.iter().skip(1) {
            e.redo();
            assert_eq!(&bytes(&e.land), state);
        }
        assert!(e.reset().is_some());
        assert_eq!(bytes(&e.land), states[0]);
        assert!(!e.land.edited);
        e.undo();
        assert_eq!(bytes(&e.land), states[strokes.len()]);
        e.undo();
        stroke(&mut e, brush(LandTool::Raise, 10.0, 1.0), &[[10.0, 10.0]]);
        assert!(!e.can_redo());
    }

    #[test]
    fn it_keeps_the_last_32_strokes_and_no_more_than_16_mb_of_them() {
        let mut e = editor(flat(1024.0));
        for n in 0..40 {
            stroke(
                &mut e,
                brush(LandTool::Raise, 10.0, 1.0),
                &[[20.0 + n as f64 * 20.0, 500.0]],
            );
        }
        assert_eq!(e.stats().undo, 32);
        for _ in 0..20 {
            stroke(
                &mut e,
                Brush {
                    tool: LandTool::Peak,
                    radius: 2000.0,
                    strength: 1.0,
                    height: Some(10.0),
                },
                &[[512.0, 512.0]],
            );
        }
        assert!(e.stats().bytes <= 16 * 1024 * 1024);
        assert!(e.stats().undo < 20);
    }

    // ---- the built land ----

    fn built() -> BuiltLand {
        let road = RoadPlan {
            points: line([0.0, 200.0], [256.0, 200.0], 32),
            width: 7.0,
            ends: [RoadEnd::Out, RoadEnd::Out],
            kind: Some(client_base::protocol_town::RoadKind::Country),
            bridge: Some([40.0, 80.0]),
            ..crate::built_surface::tests::line(
                [0.0, 0.0],
                [1.0, 0.0],
                1.0,
                client_base::protocol_town::RoadKind::Street,
                [RoadEnd::Out, RoadEnd::Out],
                None,
            )
        };
        BuiltLand {
            width: 256.0,
            depth: 256.0,
            plots: vec![[100.0, 100.0, 20.0, 30.0]],
            roads: vec![road],
        }
    }

    #[test]
    fn the_brushes_leave_the_lots_and_roads_and_fade_in_clear_of_them() {
        let mut e = LandEditor::for_world(
            flat(256.0),
            built(),
            Generated::default(),
            false,
            None,
            false,
        );
        stroke(
            &mut e,
            brush(LandTool::Raise, 40.0, 1.0),
            &hold([110.0, 115.0], 1.0),
        );
        let mut z = 100.0;
        while z <= 130.0 {
            let mut x = 100.0;
            while x <= 120.0 {
                assert_eq!(e.land.h[at(&e.land, x, z)], 0);
                x += 2.0;
            }
            z += 2.0;
        }
        assert!(e.land.h[at(&e.land, 110.0, 145.0)] > 0);
        stroke(
            &mut e,
            brush(LandTool::Raise, 30.0, 1.0),
            &hold([150.0, 200.0], 1.0),
        );
        assert_eq!(e.land.h[at(&e.land, 150.0, 200.0)], 0);
        assert!(e.land.h[at(&e.land, 150.0, 186.0)] > 0);
        let guard = Protection::new(e.land.cols as usize, e.land.rows as usize, Some(&built()));
        assert_eq!(guard.free(62.0, 57.0), 0.0);
        assert_eq!(
            guard.free(js::round(136.0 / 2.0), js::round(115.0 / 2.0)),
            1.0
        );
    }

    #[test]
    fn on_a_land_its_town_follows_the_earth_tools_shape_built_land_too_settled_at_the_end_into_the_same_patch()
     {
        let settled = Rc::new(std::cell::RefCell::new(Vec::<LandRect>::new()));
        let log = settled.clone();
        let settle: SettleFn = Box::new(move |land, rect, _| {
            log.borrow_mut().push(*rect);
            let k = at(land, 200.0, 20.0);
            land.h[k] -= 50;
            Some(LandRect {
                i0: 100.0,
                j0: 10.0,
                i1: 101.0,
                j1: 11.0,
            })
        });
        let mut e = LandEditor::for_world(
            flat(256.0),
            built(),
            Generated::default(),
            true,
            Some(settle),
            false,
        );
        let patch = stroke(
            &mut e,
            brush(LandTool::Raise, 40.0, 1.0),
            &hold([110.0, 115.0], 1.0),
        )
        .unwrap();
        assert!(e.land.h[at(&e.land, 110.0, 115.0)] > 0);
        assert_eq!(settled.borrow().len(), 1);
        assert!(e.patch(patch).unwrap().rect.i1 >= 101.0);
        assert!(e.patch(patch).unwrap().rect.j0 <= 10.0);
        let paid = e.cost(patch, &PRICES);
        let k = at(&e.land, 200.0, 20.0);
        e.land.h[k] -= 1000;
        assert_eq!(e.cost(patch, &PRICES), paid);
        e.land.h[k] += 1000;
        e.undo();
        assert_eq!(e.cost(patch, &PRICES), -paid);
        assert_eq!(e.land.h[k], 0);
        assert_eq!(e.land.h[at(&e.land, 110.0, 115.0)], 0);
        assert!(!e.refuses(LandTool::Raise, 110.0, 115.0));
        assert!(e.refuses(LandTool::Woods, 110.0, 115.0));
        stroke(
            &mut e,
            brush(LandTool::Woods, 10.0, 1.0),
            &hold([110.0, 115.0], 1.0),
        );
        assert_eq!(settled.borrow().len(), 1);
    }

    #[test]
    fn water_keeps_3_m_off_a_lot_and_clear_of_a_road_and_says_why() {
        let land = land_of(256.0, |_, _| 1.0);
        let guard = Rc::new(Protection::new(
            land.cols as usize,
            land.rows as usize,
            Some(&built()),
        ));
        let g = guard.clone();
        let mut e = LandEditor::new(
            land,
            Box::new(FREE),
            LandEditorOptions {
                wettable: Some(Box::new(move |i, j| g.wettable(i, j))),
                world: Some(built()),
                ..Default::default()
            },
        );
        stroke(
            &mut e,
            brush(LandTool::Lake, 20.0, 0.5),
            &line([110.0, 150.0], [110.0, 190.0], 10),
        );
        assert!(e.hint.as_deref().unwrap().contains("Water keeps"));
        let cols = e.land.cols as usize;
        for k in 0..e.land.h.len() {
            if wet_k(&e.land, k) {
                assert!(guard.wettable((k % cols) as f64, (k / cols) as f64));
            }
        }
        assert!(wet_at(&e.land, 55.0, 85.0));
        assert!(!guard.wettable(55.0, 66.0));
        assert!(!guard.wettable(55.0, 98.0));
        assert!(guard.wettable(55.0, 96.0));
    }

    #[test]
    fn the_sims_water_the_generators_with_the_lands_changes_the_bridges_deck_dry() {
        let mut land = land_of(256.0, |_, _| 1.0);
        let mut base = vec![0_u8; 256 * 256];
        for z in 0..256 {
            for x in 50..70 {
                base[z * 256 + x] = 1;
            }
        }
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 25..=35 {
                (land.h[j * cols + i], land.wl[j * cols + i]) = (-100, SEA_CM);
            }
        }
        let mut e = LandEditor::new(
            land,
            Box::new(FREE),
            LandEditorOptions {
                world: Some(built()),
                water: Some(rle(&base)),
                ..Default::default()
            },
        );
        stroke(&mut e, brush(LandTool::Lake, 10.0, 0.5), &[[180.0, 60.0]]);
        let mask = unrle(&e.water(None), 256 * 256);
        assert_eq!(mask[60 * 256 + 180], 1);
        assert_eq!(mask[60 * 256 + 60], 1);
        assert_eq!(mask[100 * 256 + 51], 1);
        assert_eq!(mask[200 * 256 + 60], 0);
        let r = LandRect {
            i0: 20.0,
            j0: 90.0,
            i1: 40.0,
            j1: 110.0,
        };
        let tiles = e.water_tiles(&r);
        assert_eq!(tiles.len(), 40 * 40);
        assert_eq!(tiles[20 * 40 + 20], 0);
        assert_eq!(tiles[20], 1);
        assert_eq!(
            e.tile_rect(&r),
            TileRect {
                x0: 40.0,
                z0: 180.0,
                x1: 80.0,
                z1: 220.0
            }
        );
    }

    #[test]
    fn the_zones_the_lands_own_water_and_cover_where_they_changed_the_rest_the_generators() {
        let hill = WorldZone {
            kind: ZoneKind::Hill,
            poly: vec![[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]],
        };
        let woods = WorldZone {
            kind: ZoneKind::Woods,
            poly: vec![[300.0, 300.0], [350.0, 300.0], [350.0, 350.0]],
        };
        let mut e = LandEditor::new(
            land_of(512.0, |_, _| 2.0),
            Box::new(FREE),
            LandEditorOptions {
                zones: Some(vec![hill.clone(), woods]),
                ..Default::default()
            },
        );
        stroke(
            &mut e,
            brush(LandTool::Meadow, 30.0, 1.0),
            &[[100.0, 100.0]],
        );
        let zones = e.zones_of(None);
        assert!(
            zones
                .iter()
                .filter(|z| z.kind == ZoneKind::Meadow)
                .any(|z| inside(&z.poly, 100.0, 100.0))
        );
        assert!(!zones.iter().any(|z| z.kind == ZoneKind::Woods));
        assert_eq!(
            zones
                .iter()
                .filter(|z| z.kind == ZoneKind::Hill)
                .cloned()
                .collect::<Vec<_>>(),
            vec![hill]
        );
        stroke(&mut e, brush(LandTool::Lake, 20.0, 0.5), &[[400.0, 100.0]]);
        let zones = e.zones_of(None);
        let water: Vec<&WorldZone> = zones.iter().filter(|z| z.kind == ZoneKind::Water).collect();
        assert_eq!(water.len(), 1);
        assert!(inside(&water[0].poly, 400.0, 100.0));
        assert!(!inside(&water[0].poly, 400.0, 125.0));
        let sea = with_sea(land_of(256.0, |x, _| if x < 30.0 { -2.0 } else { 1.0 }));
        let sea = Land {
            wl: sea
                .h
                .iter()
                .map(|&h| if h < 0 { SEA_CM } else { NONE })
                .collect(),
            ..sea
        };
        let shore = &land_zones(&sea, true, false)[0];
        assert!(shore.poly.iter().fold(f64::INFINITY, |m, p| m.min(p[0])) < -40.0);
        assert_eq!(wet_tiles(&sea, 256, 256)[100 * 256 + 10], 1);
    }

    #[test]
    fn a_straight_cross_of_rivers_the_waters_outline_keeps_to_its_tiles_at_the_corners() {
        let mut land = land_of(512.0, |_, _| 3.0);
        let cols = land.cols as usize;
        let wet2 = |x: f64, z: f64| (x - 256.0).abs() < 15.0 || (z - 256.0).abs() < 15.0;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                if wet2(i as f64 * LAND_CELL, j as f64 * LAND_CELL) {
                    (land.h[j * cols + i], land.wl[j * cols + i]) = (0, 150);
                }
            }
        }
        let water: Vec<Vec<[f64; 2]>> = land_zones(&land, true, false)
            .into_iter()
            .map(|z| z.poly)
            .collect();
        let tiles = wet_tiles(&land, 512, 512);
        let in_water = |x: i64, z: i64| {
            water
                .iter()
                .any(|poly| inside(poly, x as f64 + 0.5, z as f64 + 0.5))
        };
        let near = |x: i64, z: i64, wet: u8| {
            for dz in -2_i64..=2 {
                for dx in -2_i64..=2 {
                    if ((dx * dx + dz * dz) as f64).sqrt() <= 2.0
                        && tiles[((z + dz) * 512 + x + dx) as usize] == wet
                    {
                        return true;
                    }
                }
            }
            false
        };
        let mut checked = 0;
        for (cx, cz) in [(241, 241), (271, 241), (241, 271), (271, 271)] {
            for z in cz - 40..cz + 40 {
                for x in cx - 40..cx + 40 {
                    let wet = tiles[(z * 512 + x) as usize];
                    if near(x, z, if wet != 0 { 0 } else { 1 }) {
                        continue;
                    }
                    assert_eq!(in_water(x, z), wet == 1, "{x}, {z}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20000);
        // (The town check of a road beside it, `townProblems`, is G-08's: not ported here.)
    }

    #[test]
    fn a_draft_takes_the_land_once_it_is_shaped() {
        let draft = NeighbourhoodDraft {
            name: "x".into(),
            size: None,
            width: 256.0,
            depth: 256.0,
            slots: vec![],
            roads: vec![],
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: None,
            open: Some(crate::open_draft::OpenWorldDraft {
                areas: vec![],
                zones: vec![],
                water: vec![256.0 * 256.0, 0.0],
                pads: Default::default(),
                parking: vec![],
                car_parks: None,
                places: None,
                centre: None,
                high_streets: None,
                squares: None,
                relief: None,
                heights: None,
                land: None,
                plan: None,
                site: None,
                gentle: None,
                uses: None,
            }),
            diagnostics: None,
        };
        let mut e = editor(land_of(256.0, |_, _| 1.0));
        assert!(apply_land(&draft, &e).open.unwrap().land.is_none());
        stroke(&mut e, brush(LandTool::Lake, 20.0, 0.5), &[[128.0, 128.0]]);
        let shaped = apply_land(&draft, &e);
        let open = shaped.open.unwrap();
        assert_eq!(open.land.as_ref(), Some(&e.land));
        assert_eq!(unrle(&open.water, 256 * 256)[128 * 256 + 128], 1);
        assert!(open.zones.iter().any(|z| z.kind == ZoneKind::Water));
        assert_eq!(draft.open.unwrap().water, vec![256.0 * 256.0, 0.0]);
    }

    // ---- cost ----

    #[test]
    fn earth_by_the_cubic_metre_water_and_cover_by_the_square_metre_mountains_cheap_undo_a_refund()
    {
        let mut e = editor(flat(256.0));
        let raised = stroke(
            &mut e,
            brush(LandTool::Raise, 20.0, 1.0),
            &hold([128.0, 128.0], 0.5),
        )
        .unwrap();
        let moved: f64 = e.land.h.iter().map(|&h| h as f64).sum();
        let volume = (moved / 100.0) * 4.0;
        assert_eq!(e.cost(raised, &PRICES), js::round(volume * 3.0));
        let back = e.undo().unwrap();
        assert_eq!(e.cost(back, &PRICES), -js::round(volume * 3.0));
        let again = e.redo().unwrap();
        assert_eq!(e.cost(again, &PRICES), js::round(volume * 3.0));

        let lake = stroke(&mut e, brush(LandTool::Lake, 10.0, 0.5), &[[60.0, 60.0]]).unwrap();
        let wet = (0..e.land.h.len())
            .filter(|&k| e.land.wl[k] != NONE && e.land.wl[k] > e.land.h[k])
            .count() as f64;
        assert_eq!(e.cost(lake, &PRICES), js::round(wet * 4.0 * 2.0));

        let woods = stroke(&mut e, brush(LandTool::Woods, 20.0, 1.0), &[[200.0, 200.0]]).unwrap();
        let cells = e.land.cover.iter().filter(|&&c| c == COVER.woods).count() as f64;
        assert_eq!(e.cost(woods, &PRICES), js::round(cells * 16.0 * 6.0));

        e.begin(brush(LandTool::Woods, 10.0, 1.0), 40.0, 200.0);
        e.move_to(60.0, 200.0, 0.1);
        let sofar = e.running(&PRICES);
        assert!(sofar > 0.0);
        let done = e.end().unwrap();
        assert_eq!(e.cost(done, &PRICES), sofar);
        e.begin(
            Brush {
                tool: LandTool::Peak,
                radius: 60.0,
                strength: 1.0,
                height: Some(40.0),
            },
            128.0,
            128.0,
        );
        let ghost = e.running(&PRICES);
        let peak = e.end().unwrap();
        assert!((e.cost(peak, &PRICES) - ghost).abs() <= 2.0);
        assert!(e.cost(peak, &PRICES) > 0.0);
        assert!(e.cost(peak, &PRICES) < e.cost(raised, &PRICES));
    }

    #[test]
    fn a_reset_refunds_what_the_strokes_cost_its_undo_charges_it_back() {
        let mut land = flat(256.0);
        land.cover.fill(COVER.woods);
        let mut e = editor(land);
        let first = stroke(&mut e, brush(LandTool::Clear, 20.0, 1.0), &[[128.0, 128.0]]).unwrap();
        let mut funds = -e.cost(first, &PRICES);
        let paid = -funds;
        assert!(paid > 0.0);
        e.reset();
        e.undo();
        let id = e.redo().unwrap();
        funds -= e.cost(id, &PRICES);
        assert_eq!(funds, 0.0);
        let id = e.undo().unwrap();
        funds -= e.cost(id, &PRICES);
        assert_eq!(funds, -paid);
        let id = e.redo().unwrap();
        funds -= e.cost(id, &PRICES);
        assert_eq!(funds, 0.0);
    }

    // ---- the point brush ----

    struct Changes {
        h: Vec<usize>,
        wet: Vec<usize>,
        cover: Vec<usize>,
    }
    fn changes(land: &Land, before: &Bytes) -> Changes {
        Changes {
            h: (0..land.h.len())
                .filter(|&k| land.h[k] != before.0[k] || land.wl[k] != before.1[k])
                .collect(),
            wet: (0..land.wl.len())
                .filter(|&k| (land.wl[k] != NONE) != (before.1[k] != NONE))
                .collect(),
            cover: (0..land.cover.len())
                .filter(|&k| land.cover[k] != before.2[k])
                .collect(),
        }
    }
    const OFFSETS: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [0.3, 0.0],
        [-0.7, 0.4],
        [0.99, -0.99],
        [-0.49, 0.95],
        [0.6, 0.6],
    ];

    #[test]
    fn four_m_and_under_is_a_point_brush() {
        assert!(is_point(POINT / 2.0));
        assert!(!is_point(POINT / 2.0 + 0.01));
        assert_eq!(
            aim_of(&brush(LandTool::Raise, 0.5, 1.0), 101.0, 98.9),
            [102.0, 98.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Woods, 2.0, 1.0), 101.0, 99.9),
            [102.0, 98.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Woods, 2.0, 1.0), 100.1, 100.1),
            [102.0, 102.0]
        );
        assert_eq!(
            aim_of(&brush(LandTool::Raise, 3.0, 1.0), 101.0, 98.9),
            [101.0, 98.9]
        );
    }

    #[test]
    fn a_shape_tool_at_1_to_4_m_changes_exactly_the_sample_nearest_the_pointer() {
        let rough = |x: f64, z: f64| fbm(x / 6.0, z / 6.0, 3.0, 3, 0.0) * 4.0;
        for tool in [
            LandTool::Raise,
            LandTool::Lower,
            LandTool::Smooth,
            LandTool::Flatten,
        ] {
            for size in [1.0, 2.0, 3.0, 4.0] {
                for [dx, dz] in OFFSETS {
                    let mut e = editor(land_of(128.0, rough));
                    let press = if tool == LandTool::Flatten {
                        [60.0 + dx, 64.0 + dz]
                    } else {
                        [64.0 + dx, 64.0 + dz]
                    };
                    e.begin(brush(tool, size / 2.0, 1.0), press[0], press[1]);
                    let before = bytes(&e.land);
                    e.move_to(64.0 + dx, 64.0 + dz, 0.05);
                    e.move_to(64.0 + dx, 64.0 + dz, 0.05);
                    e.end();
                    let changed = changes(&e.land, &before).h;
                    if tool == LandTool::Flatten {
                        assert_eq!(
                            changed,
                            vec![at(&e.land, 62.0, 64.0), at(&e.land, 64.0, 64.0)]
                        );
                        continue;
                    }
                    assert_eq!(changed, vec![at(&e.land, 64.0, 64.0)]);
                }
            }
        }
        let mut e = editor(flat(128.0));
        stroke(
            &mut e,
            brush(LandTool::Raise, 0.5, 1.0),
            &hold([64.6, 63.5], 1.0),
        );
        assert!(e.land.h[at(&e.land, 64.0, 64.0)] > 700);
        assert_eq!(e.land.h.iter().filter(|&&v| v != 0).count(), 1);
    }

    #[test]
    fn a_2_m_lake_is_one_sample_of_water_dry_at_2_m_takes_one_away() {
        for [dx, dz] in OFFSETS {
            let mut e = editor(land_of(128.0, |_, _| 3.0));
            let before = bytes(&e.land);
            stroke(
                &mut e,
                brush(LandTool::Lake, 1.0, 0.5),
                &[[64.0 + dx, 64.0 + dz]],
            );
            let c = changes(&e.land, &before);
            let mid = at(&e.land, 64.0, 64.0);
            assert_eq!(c.wet, vec![mid]);
            assert_eq!(e.land.wl[mid], 290);
            assert!(e.land.h[mid] < 290);
            assert_eq!(c.h.len(), 9);
            for k in c.h {
                if k != mid {
                    assert_eq!(e.land.h[k], 315);
                }
            }
        }
        let mut e = editor(land_of(128.0, |_, _| 3.0));
        stroke(&mut e, brush(LandTool::Lake, 12.0, 0.5), &[[64.0, 64.0]]);
        let before = bytes(&e.land);
        stroke(&mut e, brush(LandTool::Dry, 1.0, 1.0), &[[63.2, 64.9]]);
        assert_eq!(changes(&e.land, &before).wet, vec![at(&e.land, 64.0, 64.0)]);
    }

    #[test]
    fn cover_at_4_m_paints_the_one_4_m_cell_under_the_pointer() {
        let cw = cover_span(64.0) as usize;
        let mut offsets = OFFSETS.to_vec();
        offsets.extend([[1.9, 1.9], [-1.9, -1.9]]);
        for [dx, dz] in offsets {
            let mut e = editor(flat(128.0));
            let before = bytes(&e.land);
            stroke(
                &mut e,
                brush(LandTool::Woods, 2.0, 1.0),
                &[[66.0 + dx, 66.0 + dz]],
            );
            assert_eq!(changes(&e.land, &before).cover, vec![16 * cw + 16]);
            assert_eq!(e.land.cover[16 * cw + 16], COVER.woods);
        }
        let mut e = editor(flat(128.0));
        stroke(&mut e, brush(LandTool::Meadow, 2.5, 1.0), &[[64.1, 64.1]]);
        assert_eq!(e.land.cover[16 * cw + 16], COVER.meadow);
    }

    #[test]
    fn dragged_it_stamps_each_sample_it_crosses_once_side_by_side_held_still_it_goes_on() {
        let mut e = editor(flat(128.0));
        e.begin(brush(LandTool::Lake, 1.0, 0.5), 20.3, 20.4);
        e.move_to(60.2, 40.1, 1.0 / 60.0);
        e.move_to(100.9, 61.0, 1.0 / 60.0);
        let s = e.current().unwrap();
        assert_eq!(s.stamps, 1 + 40 + 21);
        let points: HashSet<String> = s.path.iter().map(|[x, z]| format!("{x},{z}")).collect();
        assert_eq!(points.len(), s.path.len());
        for k in 1..s.path.len() {
            assert_eq!(
                (s.path[k][0] - s.path[k - 1][0]).abs() + (s.path[k][1] - s.path[k - 1][1]).abs(),
                LAND_CELL
            );
        }
        e.end();
        let cols = e.land.cols as usize;
        let wet: HashSet<usize> = (0..e.land.wl.len())
            .filter(|&k| e.land.wl[k] != NONE)
            .collect();
        assert_eq!(wet.len(), 62);
        let mut seen = vec![at(&e.land, 20.0, 20.0)];
        let mut n = 0;
        while n < seen.len() {
            let k = seen[n];
            for m in [k.wrapping_sub(1), k + 1, k.wrapping_sub(cols), k + cols] {
                if wet.contains(&m) && !seen.contains(&m) {
                    seen.push(m);
                }
            }
            n += 1;
        }
        assert_eq!(seen.len(), 62);

        let mut e2 = editor(flat(128.0));
        e2.begin(brush(LandTool::Woods, 2.0, 1.0), 10.0, 10.0);
        e2.move_to(50.0, 10.0, 1.0 / 60.0);
        assert_eq!(e2.current().unwrap().stamps, 1 + 10);
        e2.end();
        assert_eq!(
            e2.land.cover.iter().filter(|&&c| c == COVER.woods).count(),
            11
        );

        let mut e3 = editor(flat(128.0));
        e3.begin(brush(LandTool::Raise, 0.5, 0.0), 64.0, 64.0);
        for _ in 0..30 {
            e3.move_to(64.4, 63.8, 1.0 / 30.0);
        }
        e3.end();
        assert!(e3.land.h[at(&e3.land, 64.0, 64.0)] > 40);
        assert_eq!(e3.land.h.iter().filter(|&&v| v != 0).count(), 1);
    }

    #[test]
    fn undo_gives_back_every_byte_of_point_strokes() {
        let mut land = land_of(256.0, |x, z| fbm(x / 40.0, z / 40.0, 9.0, 3, 0.0) * 10.0);
        for k in 0..land.h.len() {
            if land.h[k] < 300 {
                land.wl[k] = 300;
            }
        }
        let mut e = editor(land);
        let mut states = vec![bytes(&e.land)];
        let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
            (
                brush(LandTool::Raise, 0.5, 1.0),
                line([30.3, 40.7], [90.1, 70.2], 30),
            ),
            (
                brush(LandTool::Lower, 2.0, 0.4),
                line([50.5, 50.5], [52.0, 90.0], 10),
            ),
            (
                brush(LandTool::Smooth, 1.5, 1.0),
                line([30.0, 30.0], [120.0, 120.0], 20),
            ),
            (
                brush(LandTool::Lake, 1.0, 0.5),
                line([140.4, 140.6], [180.3, 150.9], 12),
            ),
            (
                brush(LandTool::River, 2.0, 0.5),
                line([200.0, 40.0], [120.0, 200.0], 50),
            ),
            (
                brush(LandTool::Dry, 1.0, 1.0),
                line([140.4, 140.6], [160.0, 146.0], 8),
            ),
            (
                brush(LandTool::Fields, 2.0, 1.0),
                line([10.0, 200.0], [90.0, 230.0], 20),
            ),
        ];
        for (b, points) in &strokes {
            stroke(&mut e, *b, points);
            states.push(bytes(&e.land));
        }
        for n in (0..strokes.len()).rev() {
            e.undo();
            assert_eq!(bytes(&e.land), states[n]);
        }
        for state in states.iter().skip(1) {
            e.redo();
            assert_eq!(&bytes(&e.land), state);
        }
    }

    #[test]
    fn a_30_m_brush_stamps_on_a_1024_m_land_in_well_under_a_frame() {
        let mut land = land_of(1024.0, |x, z| fbm(x / 120.0, z / 120.0, 4.0, 4, 0.0) * 30.0);
        for k in 0..land.h.len() {
            if land.h[k] < 800 {
                land.wl[k] = 800;
            }
        }
        let mut e = editor(land.clone());
        let mut times: Vec<(LandTool, f64)> = Vec::new();
        for tool in [
            LandTool::Raise,
            LandTool::Smooth,
            LandTool::Flatten,
            LandTool::Level,
            LandTool::Lake,
            LandTool::River,
            LandTool::Dry,
            LandTool::Woods,
        ] {
            let b = brush(tool, 30.0, 0.6);
            let mut s = stroke_of(b, Some(&land), None);
            let n = 100;
            let t0 = std::time::Instant::now();
            for k in 0..n {
                stamp(
                    &mut land,
                    &b,
                    &crate::land_brush::Stamp {
                        x: 200.0 + k as f64 * 6.0,
                        z: 200.0 + k as f64 * 5.0,
                        dt: 1.0 / 60.0,
                    },
                    &mut s,
                    &FREE,
                    None,
                );
            }
            times.push((tool, t0.elapsed().as_secs_f64() * 1000.0 / n as f64));
            e.begin(b, 200.0, 600.0);
            for k in 1..=n {
                e.move_to(200.0 + k as f64 * 6.0, 600.0 - k as f64 * 3.0, 1.0 / 60.0);
            }
            e.end();
        }
        e.undo();
        e.zones_of(None);
        // (The TS's 10 ms bound; a debug build runs some 5 times slower than the release the game uses.)
        for (tool, ms) in times {
            assert!(ms < 50.0, "{tool:?}: {ms} ms");
        }
    }

    // ---- the goldens ----

    #[test]
    fn the_editor_matches_the_golden() {
        use crate::built_surface::tests::{nums, same_all};
        use serde_json::Value;
        let g: Value = serde_json::from_str(include_str!("../goldens/edit.json")).unwrap();
        let from = |v: &Value| -> Vec<f64> { nums(v) };
        let b = &g["built"];
        let roads: Vec<RoadPlan> = serde_json::from_value(b["roads"].clone()).unwrap();
        let plots = b["plots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                [
                    p["x"].as_f64().unwrap(),
                    p["z"].as_f64().unwrap(),
                    p["w"].as_f64().unwrap(),
                    p["d"].as_f64().unwrap(),
                ]
            })
            .collect();
        let built = BuiltLand {
            width: 256.0,
            depth: 256.0,
            plots,
            roads,
        };
        let guard = Protection::new(128, 128, Some(&built));
        same_all(
            "dist",
            &guard.dist.iter().map(|&d| d as f64).collect::<Vec<_>>(),
            &from(&g["dist"]),
        );
        same_all(
            "dry",
            &guard.dry.iter().map(|&d| d as f64).collect::<Vec<_>>(),
            &from(&g["dry"]),
        );
        same_all(
            "dryLots",
            &guard.dry_lots.iter().map(|&d| d as f64).collect::<Vec<_>>(),
            &from(&g["dryLots"]),
        );
        let mut land = blank_land(256.0, 256.0, "drawn");
        land.h = from(&g["start"]["h"]).iter().map(|&h| h as i16).collect();
        land.wl = from(&g["start"]["wl"]).iter().map(|&h| h as i16).collect();
        let hill = WorldZone {
            kind: ZoneKind::Hill,
            poly: vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]],
        };
        let mut e = LandEditor::for_world(
            land,
            built,
            Generated {
                water: None,
                zones: Some(vec![hill]),
            },
            false,
            None,
            false,
        );
        let strokes: Vec<(Brush, Vec<[f64; 2]>)> = vec![
            (
                brush(LandTool::Raise, 24.0, 0.8),
                vec![
                    [60.0, 60.0],
                    [70.0, 64.0],
                    [90.0, 80.0],
                    [90.0, 80.0],
                    [90.0, 80.0],
                ],
            ),
            (
                brush(LandTool::Lake, 14.0, 0.5),
                vec![[200.0, 60.0], [210.0, 70.0]],
            ),
            (
                brush(LandTool::Woods, 20.0, 1.0),
                vec![[40.0, 160.0], [80.0, 170.0]],
            ),
            (
                brush(LandTool::River, 5.0, 0.5),
                (0..30)
                    .map(|k| [20.0 + k as f64 * 7.0, 240.0 - k as f64 * 2.0])
                    .collect(),
            ),
            (
                Brush {
                    tool: LandTool::Peak,
                    radius: 40.0,
                    strength: 1.0,
                    height: Some(20.0),
                },
                vec![[180.0, 180.0]],
            ),
            (
                brush(LandTool::Flatten, 2.0, 1.0),
                vec![[30.4, 120.2], [36.9, 125.1], [50.0, 125.0]],
            ),
        ];
        let mut costs = Vec::new();
        for (b, pts) in &strokes {
            let id = e.stroke(*b, pts, 1.0 / 60.0);
            costs.push(id.map_or(f64::NAN, |id| e.cost(id, &PRICES)));
        }
        let back = e.undo().unwrap();
        costs.push(e.cost(back, &PRICES));
        e.reset();
        let undone = e.undo().unwrap();
        costs.push(e.cost(undone, &PRICES));
        same_all("costs", &costs, &from(&g["costs"]));
        let a = &g["after"];
        same_all(
            "h",
            &e.land.h.iter().map(|&v| v as f64).collect::<Vec<_>>(),
            &from(&a["h"]),
        );
        same_all(
            "wl",
            &e.land.wl.iter().map(|&v| v as f64).collect::<Vec<_>>(),
            &from(&a["wl"]),
        );
        same_all(
            "cover",
            &e.land.cover.iter().map(|&v| v as f64).collect::<Vec<_>>(),
            &from(&a["cover"]),
        );
        same_all(
            "flow",
            &e.land
                .flow
                .as_ref()
                .unwrap()
                .iter()
                .map(|&v| v as f64)
                .collect::<Vec<_>>(),
            &from(&a["flow"]),
        );
        same_all("water", &e.water(None), &from(&g["water"]));
        let zones: Vec<WorldZone> = serde_json::from_value(g["zones"].clone()).unwrap();
        assert_eq!(e.zones_of(None), zones);
        let all: Vec<WorldZone> = serde_json::from_value(g["allZones"].clone()).unwrap();
        assert_eq!(land_zones(&e.land, true, true), all);
        let tiles = e.water_tiles(&LandRect {
            i0: 15.0,
            j0: 90.0,
            i1: 45.0,
            j1: 110.0,
        });
        same_all(
            "tiles",
            &tiles.iter().map(|&v| v as f64).collect::<Vec<_>>(),
            &from(&g["tiles"]),
        );
        let st = e.stats();
        assert_eq!(
            (st.undo as f64, st.redo as f64, st.bytes as f64, st.edited),
            (
                g["stats"]["undo"].as_f64().unwrap(),
                g["stats"]["redo"].as_f64().unwrap(),
                g["stats"]["bytes"].as_f64().unwrap(),
                g["stats"]["edited"].as_bool().unwrap()
            )
        );
    }
}
