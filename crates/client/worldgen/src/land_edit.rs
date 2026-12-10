//! Shaping a world's land.
//!
//! Strokes of the land brushes (`land_brush.rs`) over its height field, with undo and redo per stroke, the built land
//! held off, and what a stroke changed turned into what the world keeps (the sim's water tiles, the zones the renderer
//! and the map read) and its price. The editor owns its land (`LandEditor.land`) and keeps two copies besides: as it
//! was first surveyed (for `reset`) and as it was before the stroke under way (a stroke's undo is cut from it at the
//! stroke's end).
//!
//! `end`, `stroke`, `undo` and `redo` hand back the patch's id, `patch(id)` is the patch as it is now, and
//! `cost(id, ..)` prices it.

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

mod draft;
mod protection;
mod stacks;
mod zones;
pub use draft::{apply_land, survey_draft};
pub use protection::{APRON, APRON_FADE, BuiltLand, LOT_SHORE, Protection, ROAD_SHORE, built_of};
pub(crate) use zones::ZONE_ORDER;
pub use zones::{deck_tiles, land_zones, wet_tile, wet_tiles};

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

// ---- The editor ------------------------------------------------------------------------------

/// How far sample (i, j) may change (0 on built land, 1 clear of it).
pub type FreeFn = Box<dyn Fn(f64, f64) -> f64>;
/// Whether sample (i, j) may be under water.
pub type WetFn = Box<dyn Fn(f64, f64) -> bool>;
/// At the end of an earth stroke on built land, the land that changed (`rect`) settled under what is built (the
/// renderer's `settleLand`), given the land and its heights before the stroke: the samples it changed besides.
pub type SettleFn = Box<dyn FnMut(&mut Land, &LandRect, &[i16]) -> Option<LandRect>>;

/// What `LandEditor` needs to know of its world beyond the land.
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

    /// A whole stroke of `brush` along `points`, `dt` seconds between them (default 1/60): its patch's id.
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

    /// The ghost of the mountain a `peak` or `range` stroke under way would raise on release, every `step` m
    /// (default 4).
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
}

#[cfg(test)]
mod tests;
use stacks::{copy_rect, cut, differs};
use zones::merge_zones;
