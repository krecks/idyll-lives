//! The land round a town and what grows on it, as the renderer builds it: `LandscapeLayout` and its helpers.
//!
//! The land's shape (rolling hills, a valley's rim, mountains, fields, a sea or a lake, levelled under the country
//! roads; with a height field, the field's inside the world), the terrain's colours, where the woods and the lawn's
//! flowers grow. Everything is generated deterministically from the town's seed, so a loaded game looks the same, with
//! the same plants in the same order. Placements are matrices in game space (the layout of `math.rs`): 16 floats each.
//!
//! The layout borrows the worlds it lays out (`'w`: its surface borrows their roads); the patchwork of fields is made by
//! a `Painter` for as long as it is borrowed (its fields' tests read the layout).

mod built_field;
mod ground;
mod growth;
mod land;
mod painter;
mod palette;
mod placement;
mod relay;
mod water;
mod woods;

pub use built_field::BuiltField;
use built_field::{ReliefGrid, relief_sum};
pub use painter::{Farmland, Painter};
use palette::{TerrainPalette, crop_index, lerp, terrain_palette};
use placement::{
    FLOWER_DRIFTS, FLOWER_PATCHES, FlowerBlock, WoodBlock, WoodsRules, placed, put_plant, scatter,
};
pub use placement::{LawnPlacement, Placements, Sectors, Woods};
use woods::{mown_tiles, thin};

use super::{Matrix, ground_depth};
use crate::environment::RGB;
use crate::farmland::{
    Crop, FieldClip, FieldGrid, FieldPainter, FieldPoint, FieldTest, FieldVerdict, HEDGE_LOOK,
    HEDGE_STEP, HEDGE_TREE_EVERY, HEDGE_WIDTH, MARGIN, Patchwork, crop_colour, paint_fields,
};
use crate::land_bake::{
    BakeSource, CapWet, EDGE_POND, EXIT_MOST, LandExit, LandWater, ROUND_CELL, VALLEY_BANK,
    VALLEY_IN, WaterGrid, carried_wet_edge_at, cover_at, edge_water, edge_water_at, land_exits,
    land_top, land_water, rounded_water, sea_rims, sea_ways, valley_cap, water_grid_at,
    water_metres, wet_distance, wet_edge_at,
};
use crate::math::{compose, quat_axis_angle};
use crate::roads::country_roads::{CountryRoads, ROAD_VERGE, RoadLand};
use crate::roads::land_surface::surface_of;
use crate::roads::road_meshes::{TownExit, town_exits};
use crate::roads::street_ground::lots_filled;
use crate::tune::tuned;
use crate::zones::{ZONE_CELL, ZoneField};
use client_base::js;
use client_base::noise::{Mulberry32, fbm, hash, mulberry32, ridged, smoothstep, value_noise};
use client_base::protocol_town::{
    LandscapeParams, LandscapeWater, WaterSide, WorldSize, WorldZone, ZoneKind,
};
use client_base::protocol_world::WorldStructure;
use client_worldgen::built_surface::{BuiltSurface, SETTLE_PASSES, SurfaceChange};
use client_worldgen::land::{
    COVER, COVER_CELL, LAND_CELL, Land, LandRect, NONE, SEA_CM, decode_land,
    height_at as land_height,
};
use serde_json::{Value, json};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashSet};
use std::f64::consts::PI;
use std::sync::LazyLock;

/// How far the landscape extends beyond the town (metres): towns of older code, and worlds (which reach further, to a
/// farther horizon). The valley's rim rises over `RING` either way.
pub const RING: f64 = 150.0;
const WORLD_RING: f64 = 260.0;
/// How far (m) `world`'s landscape reaches past its land's edge (the layout's own ring, known before one is made).
pub fn landscape_ring(world: &WorldStructure) -> f64 {
    if world.meta.as_ref().is_some_and(|m| m.world.is_some()) {
        WORLD_RING
    } else {
        RING
    }
}
/// Flat apron around the town before the hills start.
pub const APRON: f64 = 6.0;
/// A big world's distance-from-built grid (m a cell; `distance_to_town`).
const BUILT_CELL: f64 = 2.0;
/// A big world's woods are drawn in squares this wide (m), those far off left out; the preset's own where it gives one.
pub const BIG_WOODS_CELL: f64 = 256.0;
/// A big world's lawn flowers are drawn in squares this wide (m), those far off left out.
const BIG_FLOWERS_CELL: f64 = 128.0;
/// A big world's orchards: fruit trees in rows this far apart (m), and this far apart along a row.
const ORCHARD_ROWS: f64 = 6.0;
const ORCHARD_STEP: f64 = 5.0;
/// A big world's hill zones rise this high (m) at most (between what is built: the land there stays flat).
const BIG_HILLS: f64 = 16.0;
const TERRAIN_STEP: f64 = 2.5;
/// A big world's ground tiles (m), laid from the terrain's corner.
pub const GROUND_TILE: f64 = 128.0;
/// At most this many terrain quads across (a wider landscape gets coarser ones).
const TERRAIN_SEGMENTS: f64 = 260.0;
/// Trees within this distance of the town cast shadows; further ones don't.
const SHADOW_RANGE: f64 = 28.0;
/// A land drawn from its height field: past the world's edge the landscape's own land, moved by how far the field's edge
/// stands off it there, the move fading out over this far (m).
const LAND_EDGE_FADE: f64 = 60.0;
/// Past the world's edge only a height field's sea runs on: its other water ends there, behind a bank this far over its
/// level (m), and the landscape's water past the edge is left out within this far (m) along the edge of it.
const END_BANK: f64 = 0.25;
const END_REACH: f64 = 20.0;
/// A height field whose top stands over this (m) has rock, snow and a treeline on it, as mountains do.
const LAND_PEAKS: f64 = 40.0;
/// A land drawn from its height field grows its woods and flowers in squares this wide (m), each from a stream of its
/// own: a stroke of the brushes grows only the squares it reached again.
pub const LAND_BLOCK: f64 = 32.0;
/// A square's woods on a grid of this many points across.
const BLOCK_GRID: usize = 8;
/// The cover's kinds as zones (`COVER`).
const COVER_ZONES: [(ZoneKind, u8); 3] = [
    (ZoneKind::Woods, COVER.woods),
    (ZoneKind::Meadow, COVER.meadow),
    (ZoneKind::Fields, COVER.fields),
];
/// Mountains: no trees above about this height (m).
const TREELINE: f64 = 12.0;
/// Mountains: bare rock and then snow from these shares of their height up to these.
const ROCK_SNOW: [[f64; 2]; 2] = [[0.16, 0.28], [0.33, 0.45]];
const RELIEF_ROCK_SNOW: [[f64; 2]; 2] = [[0.45, 0.6], [0.76, 0.92]];
/// A world with a relief grid among mountains: no trees above this share of the mountains' height.
const RELIEF_TREELINE: f64 = 0.3;
/// How smoothly (m) a relief grid's land meets the most it may rise from what is built (`smooth_min`).
const RELIEF_BLEND: f64 = 6.0;
/// A relief grid's land rises at most this steeply from what is built where the world doesn't say.
const RELIEF_SLOPE: f64 = 0.5;
/// The mountains past a relief world's edge rise over this far (m) out from it.
const EDGE_MOUNTAINS: [f64; 2] = [10.0, 150.0];
/// The random draws a lawn tuft took (its scale, turn and spot), still taken so the flowers stand where they did.
const TUFT_DRAWS: usize = 4;
/// No lawn this close to a road's edge (m): the grass's blades lean, and would reach over it.
const LAWN_CLEAR: f64 = 0.6;
/// How far past what the town builds the ground's own colour begins a field's crop or a hedge's shade (m, fading in
/// over 2 more), and past a country road's edge (1 m more).
const FIELD_CLEAR: f64 = 0.5;
/// Height of the sea or a lake (m); the shore is where the land meets it.
pub const WATER_Y: f64 = -0.35;
/// Past the world's edge a height field's water is rounded: from the edge's own carried straight out at the edge to
/// wholly rounded this far (m) past it.
const ROUND_IN: f64 = 8.0;
/// Inside the world's edge, within this far (m) of it, a height field's shore is drawn into the water rounded past the
/// edge where that is wetter (`shore_in`).
const BLEND_IN: f64 = 8.0;
/// Past the world's edge, behind the sandy bank of a height field's water the land rises no steeper than this (19°).
const SHORE_RISE: f64 = 0.35;
/// Past the world's edge a height field's edge's stand off the landscape is carried out over this (m).
const BANK_TOP: f64 = WATER_Y + 1.0;
/// How far (m) round a road, lot or building that came or went the land's plants and lawn are grown again.
const RELAY_REACH: f64 = 12.0;
/// Sand from the shoreline up the bank (m).
const BEACH: f64 = 8.0;
/// The woods in this many sectors round the town.
const FOREST_SECTORS: f64 = 8.0;
pub const SPLIT_TRIANGLES: f64 = 36_000.0;

/// `values` (a `cols` × `rows` grid of `LAND_CELL` m samples) at (`x`, `z`) on the triangles the terrain draws them as
/// (each cell split from its corner at (x, z + cell) to the one at (x + cell, z)), the edge's past the edge.
fn between(values: &[f32], cols: f64, rows: f64, x: f64, z: f64) -> f64 {
    let fx = (cols - 1.0).min(0f64.max(x / LAND_CELL));
    let fz = (rows - 1.0).min(0f64.max(z / LAND_CELL));
    let i = fx.floor().min(0f64.max(cols - 2.0));
    let j = fz.floor().min(0f64.max(rows - 2.0));
    let (i1, j1) = ((i + 1.0).min(cols - 1.0), (j + 1.0).min(rows - 1.0));
    let (u, v) = (fx - i, 1.0 - (fz - j));
    let at = |j: f64, i: f64| f64::from(values[(j * cols + i) as usize]);
    let (h00, h10, h01, h11) = (at(j1, i), at(j1, i1), at(j, i), at(j, i1));
    if u >= v {
        h00 + u * (h10 - h00) + v * (h11 - h10)
    } else {
        h00 + v * (h01 - h00) + u * (h11 - h01)
    }
}

/// A tree, bush or hedge as placed (the garden's, the street's, the woods'): its model, where it stands, its scale
/// (x, up, z) and turn.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantPlacement {
    pub key: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub sx: f64,
    pub sy: f64,
    pub sz: f64,
    pub yaw: f64,
}

/// The smaller of `a` and `b` (both 0 or more), rounded off where they come within `k` of each other, never below half
/// the smaller.
fn smooth_min(a: f64, b: f64, k: f64) -> f64 {
    let m = a.min(b);
    let t = (k - (a - b).abs()).max(0.0) / k;
    m - (t * t * k * 0.25).min(m * 0.5)
}

/// `v` as JSON with its objects' keys sorted (`canonicalJson`): two worlds whose look or options are the same but were
/// made in another order keep the same landscape.
fn canonical_json(v: &Value) -> String {
    match v {
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical_json).collect::<Vec<_>>().join(",")
        ),
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().filter(|k| !o[*k].is_null()).collect();
            keys.sort();
            format!(
                "{{{}}}",
                keys.iter()
                    .map(|k| format!("{}:{}", js::stringify(k), canonical_json(&o[*k])))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        other => js::stringify(other),
    }
}

/// How the layout draws what grows (the preset's: `QualitySettings.lawnDensity`, `streetLod`, `woodsCell`,
/// `OpenWorldQuality.woodsCell`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    /// The share of the lawn's flowers drawn (Low: half, and none of the patches in their drifts).
    pub lawn_density: f64,
    /// 1 draws them in their far versions (Low).
    pub lawn_lod: u8,
    /// The side (m) of the squares the game draws the woods in (0: the sectors).
    pub woods_cell: f64,
    /// A big world's.
    pub big_woods_cell: f64,
}

impl Default for Growth {
    fn default() -> Self {
        Growth {
            lawn_density: 1.0,
            lawn_lod: 0,
            woods_cell: 0.0,
            big_woods_cell: BIG_WOODS_CELL,
        }
    }
}

/// What `relayout` says its drawing must do again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relaid {
    pub rect: LandRect,
    pub bx: [f64; 4],
}

/// The land round a town and what grows on it, as the renderer builds it (see the file's comment).
#[derive(Clone)]
pub struct LandscapeLayout<'w> {
    seed: f64,
    w: f64,
    d: f64,
    /// How the land looks (the world's kind rolled it; older towns: the classic valley).
    land: LandscapeParams,
    /// How far the land reaches past the town (m).
    pub ring: f64,
    beach: f64,
    relief: Option<ReliefGrid>,
    /// Where the roads leave town (the mountains part there).
    passes: Vec<TownExit>,
    /// The roads out of town (the ground is levelled under them).
    pub roads: CountryRoads,
    /// The woods' trees and bushes near the town (full models), where birds may live (`woods_near`).
    near_woods: Vec<PlantPlacement>,
    pub growth: Growth,
    /// The world it lays out.
    laid_out: &'w WorldStructure,
    /// The surface of the built land on a land its town follows; None: everything built at 0.
    pub surface: Option<BuiltSurface<'w>>,
    /// The height field when it has no surface (with one, the surface's land).
    field_own: Option<Land>,
    /// The samples a stroke still going has changed (`land_stamped`): drawn from the field there, not the surface.
    stale: Option<LandRect>,
    /// On a land its town follows, the land as its terrain draws it (`lots_filled`).
    terrain_field: Option<Vec<f32>>,
    settled: Option<SurfaceChange>,
    /// The last `land_changed` moved a road or a lot's pad.
    pub built_moved: bool,
    built: Option<BuiltField>,
    /// The zones made from a height field's cover (None: the world's own, `zones_today`).
    field_zones: Option<ZoneField>,
    zones_today: Option<ZoneField>,
    zone_list: &'w [WorldZone],
    drawn_watered: bool,
    wet_sd: Option<Vec<f32>>,
    edge_wet: Option<Vec<u8>>,
    edge_rims: Option<Vec<u16>>,
    field_water: LandWater,
    field_top: f64,
    cover_seen: Option<Vec<u8>>,
    /// Counts the field's changes (the town view's ground map is made again for a new one).
    pub land_version: u32,
    orchards: Vec<WorldZone>,
    exits: Vec<LandExit>,
    /// The field's water rounded past its edge and its shore as metres from it (`past_water`).
    round: OnceCell<Option<(WaterGrid, WaterGrid)>>,
    palette: TerrainPalette,
    wood_blocks: Option<Vec<Option<WoodBlock>>>,
    flower_blocks: Option<Vec<Option<FlowerBlock>>>,
    /// `relayout`'s land measured before, with the field it was measured on and whether the built field was there:
    /// taken on again by `adopt_land` when the field is the same (`measure_land` is the whole land's).
    measured: Option<(Land, bool, Measures)>,
}

/// What `measure_land` makes of the height field (and the built field's zones).
#[derive(Clone)]
struct Measures {
    wet_sd: Option<Vec<f32>>,
    edge_wet: Option<Vec<u8>>,
    edge_rims: Option<Vec<u16>>,
    exits: Vec<LandExit>,
    round: OnceCell<Option<(WaterGrid, WaterGrid)>>,
    field_water: LandWater,
    field_top: f64,
    cover_seen: Option<Vec<u8>>,
    field_zones: Option<ZoneField>,
}

impl<'w> LandscapeLayout<'w> {
    /// The layout of `world`'s land, drawing what grows as `growth` says.
    pub fn new(world: &'w WorldStructure, growth: Growth) -> Self {
        let meta = world.meta.as_ref();
        let (w, d) = (world.width, ground_depth(world));
        let land = meta
            .and_then(|m| m.world.as_ref())
            .map(|l| l.landscape.clone())
            .unwrap_or_else(client_base::protocol_town::default_landscape);
        let big = meta
            .and_then(|m| m.world.as_ref())
            .is_some_and(|l| l.size == Some(WorldSize::Big));
        let built = big.then(|| Self::built_field(world, w, d));
        let relief = match (built.is_some(), meta.and_then(|m| m.relief.as_ref())) {
            (true, Some(r))
                if r.cell > 0.0
                    && r.cols > 0.0
                    && r.rows > 0.0
                    && r.h.len() as f64 >= r.cols * r.rows =>
            {
                Some(ReliefGrid {
                    cell: r.cell,
                    cols: r.cols,
                    rows: r.rows,
                    h: r.h.iter().map(|v| (v / 10.0) as f32).collect(),
                    slope: land.slope.unwrap_or(RELIEF_SLOPE),
                })
            }
            _ => None,
        };
        let zone_list: &[WorldZone] = meta.and_then(|m| m.zones.as_deref()).unwrap_or(&[]);
        let zones_today = (built.is_some() && !zone_list.is_empty())
            .then(|| ZoneField::new(zone_list, w, d, None));
        let drawn_watered =
            land.water.is_some() || zones_today.as_ref().is_some_and(|z| z.has(ZoneKind::Water));
        let orchards = if built.is_some() {
            zone_list
                .iter()
                .filter(|z| z.kind == ZoneKind::Orchard)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let beach = land.beach.unwrap_or(BEACH);
        let palette = terrain_palette(&land.grass);
        let mut me = LandscapeLayout {
            seed: meta.and_then(|m| m.seed).unwrap_or(1.0),
            w,
            d,
            ring: landscape_ring(world),
            beach,
            relief,
            passes: Vec::new(),
            roads: CountryRoads::default(),
            near_woods: Vec::new(),
            growth,
            laid_out: world,
            surface: None,
            field_own: None,
            stale: None,
            terrain_field: None,
            settled: None,
            built_moved: false,
            built,
            field_zones: None,
            zones_today,
            zone_list,
            drawn_watered,
            wet_sd: None,
            edge_wet: None,
            edge_rims: None,
            field_water: LandWater {
                any: false,
                sea: false,
            },
            field_top: 0.0,
            cover_seen: None,
            land_version: 0,
            orchards,
            exits: Vec::new(),
            round: OnceCell::new(),
            palette,
            wood_blocks: None,
            flower_blocks: None,
            measured: None,
            land,
        };
        // (A world with a height field is drawn from it from the start, its roads laid on it.)
        if meta.is_some_and(|m| m.land.is_some()) {
            me.adopt_land(None);
        }
        me.passes = town_exits(world);
        me.roads = me.lay_roads(world);
        me
    }

    /// The world it lays out.
    pub fn laid_out(&self) -> &'w WorldStructure {
        self.laid_out
    }

    /// The zones as drawn now: a height field's cover's, else the world's own.
    fn zones(&self) -> Option<&ZoneField> {
        self.field_zones.as_ref().or(self.zones_today.as_ref())
    }

    /// The height field the land is drawn from (`set_land`), or None.
    pub fn height_field(&self) -> Option<&Land> {
        match &self.surface {
            Some(s) => Some(&s.land),
            None => self.field_own.as_ref(),
        }
    }

    /// The height field to change in place (the brushes), then `land_changed`.
    pub fn height_field_mut(&mut self) -> Option<&mut Land> {
        match &mut self.surface {
            Some(s) => Some(&mut s.land),
            None => self.field_own.as_mut(),
        }
    }

    /// The country roads of `world` laid on this landscape.
    fn lay_roads(&self, world: &WorldStructure) -> CountryRoads {
        let ground = |x: f64, z: f64| self.ground(x, z);
        let water_edge = |x: f64, z: f64| self.water_edge(x, z);
        let distance = |x: f64, z: f64| self.distance_to_town(x, z);
        let surface = |x: f64, z: f64| self.surface.as_ref().map_or(0.0, |s| s.at(x, z));
        let land = RoadLand {
            seed: self.seed,
            w: self.w,
            d: self.d,
            ring: self.ring,
            ground: &ground,
            water_edge: &water_edge,
            distance_to_town: &distance,
            follows: self.surface.is_some(),
            water: Some(WATER_Y),
            surface: if self.surface.is_some() {
                Some(&surface)
            } else {
                None
            },
        };
        CountryRoads::new(
            &land,
            world,
            world
                .meta
                .as_ref()
                .and_then(|m| m.name.as_deref())
                .unwrap_or(""),
        )
    }
}

impl BakeSource for LandscapeLayout<'_> {
    fn ground(&self, x: f64, z: f64) -> f64 {
        LandscapeLayout::ground(self, x, z)
    }
    fn water_edge(&self, x: f64, z: f64) -> f64 {
        LandscapeLayout::water_edge(self, x, z)
    }
    fn cover_at(&self, x: f64, z: f64) -> f64 {
        f64::from(LandscapeLayout::cover_at(self, x, z))
    }
}

impl<'l, 'w> Painter<'l, 'w> {}
