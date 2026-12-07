//! The land round a town and what grows on it, as the renderer builds it: a port of `LandscapeLayout` and its helpers
//! in web/src/render/shared/nature.ts (S-07).
//!
//! The land's shape (rolling hills, a valley's rim, mountains, fields, a sea or a lake, levelled under the country
//! roads; with a height field, the field's inside the world), the terrain's colours, where the woods and the lawn's
//! flowers grow. Everything is generated deterministically from the town's seed, so a loaded game looks the same, with
//! the same plants in the same order. Placements are matrices in game space (the layout of `math.rs`): 16 floats each.
//!
//! Differences from the TS: the layout borrows the worlds it lays out (`'w`: its surface borrows their roads); the
//! patchwork of fields, which the TS kept per land version, is made by a `Painter` for as long as it is borrowed (its
//! fields' tests read the layout); the `R` engine subclass of the country roads is gone (`CountryRoads` itself).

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
use crate::roads::land_surface::{junction_key, surface_of};
use crate::roads::road_meshes::{TownExit, town_exits};
use crate::roads::street_ground::lots_filled;
use crate::tune::tuned;
use crate::zones::{ZONE_CELL, ZoneField};
use client_base::js;
use client_base::noise::{Mulberry32, fbm, hash, mulberry32, ridged, smoothstep, value_noise};
use client_base::protocol_town::{
    LandscapeParams, LandscapeWater, RoadPlan, WaterSide, WorldSize, WorldZone, ZoneKind,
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
/// The woods in this many sectors round the town (see the TS).
const FOREST_SECTORS: f64 = 8.0;
pub const SPLIT_TRIANGLES: f64 = 36_000.0;
/// The most samples a side of each part `take_roads` says to draw again (128 m).
const TAKEN_BLOCK: f64 = 64.0;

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

/// An sRGB hex colour (`#rrggbb`) as 0..1 channels.
fn hex(c: &str) -> RGB {
    let p = |a: usize| f64::from(u8::from_str_radix(&c[a..a + 2], 16).unwrap_or(0)) / 255.0;
    RGB {
        r: p(1),
        g: p(3),
        b: p(5),
    }
}

/// The colour `t` of the way from `a` to `b`, per channel, into `out`.
fn lerp(a: RGB, b: RGB, t: f64, out: &mut RGB) {
    out.r = a.r + (b.r - a.r) * t;
    out.g = a.g + (b.g - a.g) * t;
    out.b = a.b + (b.b - a.b) * t;
}

/// The terrain's colours: a world's four greens, and the rest.
#[derive(Clone)]
struct TerrainPalette {
    lush: RGB,
    grass: RGB,
    meadow: RGB,
    hill: RGB,
    dirt: RGB,
    sand: RGB,
    wet_sand: RGB,
    rock: RGB,
    snow: RGB,
    alpine: RGB,
    hedge: RGB,
    /// Each crop's colour from afar (`crop_colour`); none for pasture (the lawn shows).
    crops: [Option<RGB>; 7],
}

fn crop_index(c: Crop) -> usize {
    match c {
        Crop::Wheat => 0,
        Crop::Rows => 1,
        Crop::Plough => 2,
        Crop::Stubble => 3,
        Crop::Hay => 4,
        Crop::Rape => 5,
        Crop::Pasture => 6,
    }
}

fn terrain_palette(greens: &[String; 4]) -> TerrainPalette {
    let crops = [
        Crop::Wheat,
        Crop::Rows,
        Crop::Plough,
        Crop::Stubble,
        Crop::Hay,
        Crop::Rape,
        Crop::Pasture,
    ]
    .map(|c| crop_colour(c).map(|[r, g, b]| RGB { r, g, b }));
    TerrainPalette {
        lush: hex(&greens[0]),
        grass: hex(&greens[1]),
        meadow: hex(&greens[2]),
        hill: hex(&greens[3]),
        dirt: hex("#7C6748"),
        sand: hex("#D8C89A"),
        wet_sand: hex("#A99A72"),
        rock: hex("#7A7064"),
        snow: hex("#F1F3F4"),
        alpine: hex("#8FA266"),
        hedge: hex(HEDGE_LOOK.leaf),
        crops,
    }
}

/// A placement's matrix: scaled, turned `yaw` about up, at (x, y, z).
fn placed(sx: f64, sy: f64, sz: f64, yaw: f64, x: f64, y: f64, z: f64) -> Matrix {
    let mut m = [0f64; 16];
    compose(
        sx,
        sy,
        sz,
        &quat_axis_angle(0.0, 1.0, 0.0, yaw),
        x,
        y,
        z,
        &mut m,
    );
    m.map(|v| v as f32)
}

/// Placements by model key.
pub type Placements = BTreeMap<String, Vec<Matrix>>;

/// A plant into `near` (`close`: a full model, and its placement in `plants`) or `far`, by its kind.
fn put_plant(
    kind: &str,
    x: f64,
    y: f64,
    z: f64,
    scale: f64,
    up: f64,
    yaw: f64,
    close: bool,
    near: &mut Placements,
    far: &mut Placements,
    plants: &mut Vec<PlantPlacement>,
) {
    if close {
        plants.push(PlantPlacement {
            key: kind.to_string(),
            x,
            y,
            z,
            sx: scale,
            sy: up,
            sz: scale,
            yaw,
        });
    }
    let bucket = if close { near } else { far };
    bucket
        .entry(kind.to_string())
        .or_default()
        .push(placed(scale, up, scale, yaw, x, y, z));
}

fn scatter(x: f64, z: f64, rand: &mut Mulberry32, scale: f64) -> Matrix {
    // (In this order, as ever: the turn, then the spot within the tile.)
    let yaw = rand.next() * PI * 2.0;
    let px = x + rand.next();
    let pz = z + rand.next();
    placed(scale, scale, scale, yaw, px, 0.0, pz)
}

/// Which group a point of the woods is in (`Woods::sector`): one of the `FOREST_SECTORS` round the town, or a square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sectors {
    Squares(f64),
    Round { cx: f64, cz: f64 },
}

impl Sectors {
    pub fn sector(&self, x: f64, z: f64) -> String {
        match *self {
            Sectors::Squares(cell) => format!(
                "{}:{}",
                js::number_to_string((x / cell).floor()),
                js::number_to_string((z / cell).floor())
            ),
            Sectors::Round { cx, cz } => {
                let s = ((libm::atan2(z - cz, x - cx) / (PI * 2.0) + 1.0) * FOREST_SECTORS).floor()
                    % FOREST_SECTORS;
                js::number_to_string(s)
            }
        }
    }
}

/// The woods as placed: matrices per model key, near the town (full models, casting) and far (their far versions).
#[derive(Clone, Debug)]
pub struct Woods {
    pub near: Placements,
    pub far: Placements,
    pub sectors: Sectors,
}

/// The lawn's flowers as placed: each model's matrices, and the town tile under each (-1 outside it).
#[derive(Clone, Debug, PartialEq)]
pub struct LawnPlacement {
    pub key: String,
    pub matrices: Vec<Matrix>,
    pub tiles: Vec<i32>,
    /// Drawn in squares this wide (m; `cell_of`) the game leaves out past a distance; None: one draw.
    pub cell: Option<f64>,
    /// They keep a tile's distance from what hides the lawn (`LawnLayer.clear`).
    pub clear: bool,
}

impl LawnPlacement {
    /// Which group an instance at (x, z) is drawn in (`cell`).
    pub fn cell_of(&self, x: f64, z: f64) -> Option<String> {
        self.cell.map(|c| {
            format!(
                "{}:{}",
                js::number_to_string((x / c).floor()),
                js::number_to_string((z / c).floor())
            )
        })
    }
}

/// The lawn's flowers in drifts (see the TS).
struct FlowerDrifts {
    span: f64,
    from: f64,
    full: f64,
    dense: f64,
    single: f64,
}
static FLOWER_DRIFTS: LazyLock<FlowerDrifts> = LazyLock::new(|| {
    let base = json!({ "span": 6, "from": 0.6, "full": 0.76, "dense": 0.22, "single": 0.006 });
    let v = tuned("flowers", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    FlowerDrifts {
        span: n("span"),
        from: n("from"),
        full: n("full"),
        dense: n("dense"),
        single: n("single"),
    }
});

/// The patches of small flowers where the lawn's flowers gather (see the TS).
struct FlowerPatches {
    from: f64,
    full: f64,
    dense: f64,
    kinds: [String; 3],
    kind_span: f64,
    split: [f64; 2],
    cell: f64,
}
static FLOWER_PATCHES: LazyLock<FlowerPatches> = LazyLock::new(|| {
    let base = json!({
        "from": 0.74, "full": 0.92, "dense": 1.6,
        "kinds": ["model.flowers.daisies", "model.flowers.buttercups", "model.flowers.violets"],
        "kindSpan": 17, "split": [0.52, 0.64], "cell": 32,
    });
    let v = tuned("patches", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let s = |i: usize| v["kinds"][i].as_str().unwrap_or("").to_string();
    FlowerPatches {
        from: n("from"),
        full: n("full"),
        dense: n("dense"),
        kinds: [s(0), s(1), s(2)],
        kind_span: n("kindSpan"),
        split: [
            v["split"][0].as_f64().unwrap_or(f64::NAN),
            v["split"][1].as_f64().unwrap_or(f64::NAN),
        ],
        cell: n("cell"),
    }
});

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

/// The same road laid out again (not just another object of it): its middle, width, kind, ends and decks.
fn same_road(a: &RoadPlan, b: &RoadPlan) -> bool {
    a.width == b.width
        && a.kind == b.kind
        && a.ends == b.ends
        && a.points == b.points
        && a.bridge == b.bridge
        && a.bridges.as_deref().unwrap_or(&[]) == b.bridges.as_deref().unwrap_or(&[])
}

/// A relief grid's checksum (for `LandscapeLayout::key`).
fn relief_sum(cols: f64, rows: f64, h: &[f64]) -> String {
    let mut s: u32 = 0x811c9dc5;
    for &v in h {
        s = js::imul(s as i32 ^ js::to_int32(v), 0x01000193) as u32;
    }
    format!(
        "{}x{}:{}",
        js::number_to_string(cols),
        js::number_to_string(rows),
        js::to_radix(u64::from(s), 36)
    )
}

/// A big world's relief grid in metres over the built level, and how steeply the land may rise from what is built.
#[derive(Clone)]
struct ReliefGrid {
    cell: f64,
    cols: f64,
    rows: f64,
    h: Vec<f32>,
    slope: f64,
}

/// A big world's distance (m) from anything built, on a `BUILT_CELL` m grid.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltField {
    gw: usize,
    gd: usize,
    dist: Vec<f32>,
}

impl BuiltField {
    /// `LandscapeLayout::built_changed` of two fields: None when their sizes differ.
    fn changed_from(&self, a: &BuiltField, reach: f64) -> Option<[f64; 4]> {
        let b = self;
        if (a.gw, a.gd) != (b.gw, b.gd) {
            return None;
        }
        let mut bx = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let r = reach as f32;
        for (k, (&p, &q)) in a.dist.iter().zip(&b.dist).enumerate() {
            if p == q || p.min(q) >= r {
                continue;
            }
            let (cx, cz) = (k % b.gw, k / b.gw);
            let (x, z) = (cx as f64 * BUILT_CELL, cz as f64 * BUILT_CELL);
            let out = |c: usize, n: usize| {
                if c == 0 {
                    -reach
                } else if c + 1 == n {
                    reach
                } else {
                    0.0
                }
            };
            let (ox, oz) = (out(cx, b.gw), out(cz, b.gd));
            bx = [
                bx[0].min(x + ox.min(0.0)),
                bx[1].min(z + oz.min(0.0)),
                bx[2].max(x + BUILT_CELL + ox.max(0.0)),
                bx[3].max(z + BUILT_CELL + oz.max(0.0)),
            ];
        }
        // (A cell's worth round: the texels on its edges.)
        Some(if bx[0] <= bx[2] {
            [
                bx[0] - BUILT_CELL,
                bx[1] - BUILT_CELL,
                bx[2] + BUILT_CELL,
                bx[3] + BUILT_CELL,
            ]
        } else {
            bx
        })
    }
}

/// A height field's woods in a square: what grows there.
#[derive(Clone, Debug, Default)]
struct WoodBlock {
    near: Placements,
    far: Placements,
    plants: Vec<PlantPlacement>,
}

/// A height field's lawn flowers in a square: each model's matrices and town tiles, in the order they first came.
type FlowerBlock = Vec<(String, Vec<Matrix>, Vec<i32>)>;

/// The woods' numbers as the landscape has them.
#[derive(Clone, Copy)]
struct WoodsRules {
    beach: f64,
    treeline: f64,
    scatter: f64,
    bush_to: f64,
    small_to: f64,
    top: f64,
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

    /// Whether `world` is another town on the land this landscape was laid out for, which it can take on in place
    /// (`relayout`).
    pub fn can_relay(&self, world: &WorldStructure) -> bool {
        self.surface.is_some()
            && world
                .meta
                .as_ref()
                .and_then(|m| m.land.as_ref())
                .is_some_and(|l| l.seeded == "follow")
            && Self::relay_key(world) == Self::relay_key(self.laid_out)
    }

    /// Whether `world` lays out the same town as the one laid out (the same land, roads and lots).
    pub fn same_layout(&self, world: &WorldStructure) -> bool {
        let a = self.laid_out;
        let land = |w: &WorldStructure| w.meta.as_ref().and_then(|m| m.land.clone());
        let (la, lb) = (land(a), land(world));
        if la != lb {
            return false;
        }
        let rects = |w: &WorldStructure| {
            w.plots
                .iter()
                .map(|p| [p.x, p.z, p.w, p.d])
                .collect::<Vec<_>>()
        };
        let roads = |w: &WorldStructure| {
            w.meta
                .as_ref()
                .and_then(|m| m.roads.clone())
                .unwrap_or_default()
        };
        a.plots.len() == world.plots.len() && rects(a) == rects(world) && roads(a) == roads(world)
    }

    /// `base_key` without the roads: what another town on the same land keeps (`can_relay`).
    pub fn relay_key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        let look = meta.and_then(|m| m.world.as_ref());
        let options = look
            .and_then(|l| l.options.as_ref())
            .map(|o| {
                format!(
                    ":o{}",
                    canonical_json(&serde_json::to_value(o).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        let relief = meta
            .and_then(|m| m.relief.as_ref())
            .map(|r| format!(":r{}", relief_sum(r.cols, r.rows, &r.h)))
            .unwrap_or_default();
        let look = look
            .map(|l| {
                format!(
                    ":{}:{}",
                    l.kind,
                    canonical_json(&serde_json::to_value(&l.landscape).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        format!(
            "{}:{}x{}:{}{look}{options}{relief}",
            js::number_to_string(meta.and_then(|m| m.seed).unwrap_or(1.0)),
            js::number_to_string(world.width),
            js::number_to_string(ground_depth(world)),
            meta.and_then(|m| m.name.as_deref()).unwrap_or("")
        )
    }

    /// Identity of a town's landscape (built once per town and kept while it is shown). A world with a height field is
    /// told by `:L`, not by its zones or its field's contents.
    pub fn key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        if meta.is_some_and(|m| m.land.is_some()) {
            return format!("{}:L", Self::base_key(world));
        }
        let zones = meta
            .and_then(|m| m.zones.as_ref())
            .map(|z| format!(":z{}", z.len()))
            .unwrap_or_default();
        format!("{}{zones}", Self::base_key(world))
    }

    /// `key` without the zones and the height field.
    pub fn base_key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        let look = meta.and_then(|m| m.world.as_ref());
        let mut streets: Vec<String> = meta
            .and_then(|m| m.streets.as_ref())
            .into_iter()
            .flatten()
            .map(|s| js::number_to_string(s.z))
            .collect();
        streets.extend(
            meta.and_then(|m| m.roads.as_ref())
                .into_iter()
                .flatten()
                .map(|r| {
                    let p = r
                        .points
                        .first()
                        .map(|p| {
                            format!(
                                "{},{}",
                                js::number_to_string(p[0]),
                                js::number_to_string(p[1])
                            )
                        })
                        .unwrap_or_default();
                    format!("{p}:{}", r.points.len())
                }),
        );
        let options = look
            .and_then(|l| l.options.as_ref())
            .map(|o| {
                format!(
                    ":o{}",
                    canonical_json(&serde_json::to_value(o).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        let relief = meta
            .and_then(|m| m.relief.as_ref())
            .map(|r| format!(":r{}", relief_sum(r.cols, r.rows, &r.h)))
            .unwrap_or_default();
        let look = look
            .map(|l| {
                format!(
                    ":{}:{}",
                    l.kind,
                    canonical_json(&serde_json::to_value(&l.landscape).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        format!(
            "{}:{}x{}:{}:{}{look}{options}{relief}",
            js::number_to_string(meta.and_then(|m| m.seed).unwrap_or(1.0)),
            js::number_to_string(world.width),
            js::number_to_string(ground_depth(world)),
            meta.and_then(|m| m.name.as_deref()).unwrap_or(""),
            streets.join(",")
        )
    }

    /// Takes on another town on the same land (`can_relay`): its roads and lots, and its land. Says what its drawing
    /// must do again: the samples whose drawn land changed and the box (m) its roads, lots, buildings or land changed
    /// in; None: nothing.
    pub fn relayout(&mut self, world: &'w WorldStructure) -> Option<Relaid> {
        let before = self.laid_out;
        let field = self.height_field().cloned();
        let drawn = self.terrain_field.clone();
        // (Its measures kept for the same land: `adopt_land`.)
        self.measured = field.clone().map(|f| {
            let m = Measures {
                wet_sd: self.wet_sd.take(),
                edge_wet: self.edge_wet.take(),
                edge_rims: self.edge_rims.take(),
                exits: std::mem::take(&mut self.exits),
                round: std::mem::take(&mut self.round),
                field_water: self.field_water,
                field_top: self.field_top,
                cover_seen: self.cover_seen.take(),
                field_zones: self.field_zones.take(),
            };
            (f, self.built.is_some(), m)
        });
        self.laid_out = world;
        let big = world
            .meta
            .as_ref()
            .and_then(|m| m.world.as_ref())
            .is_some_and(|l| l.size == Some(WorldSize::Big));
        self.built = big.then(|| Self::built_field(world, self.w, self.d));
        self.passes = town_exits(world);
        self.set_land(None);
        self.measured = None;
        self.roads = self.lay_roads(world);
        let now = self.height_field()?;
        let (cols, rows) = (now.cols, now.rows);
        let (mut i0, mut j0, mut i1, mut j1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        let mut take = |i: f64, j: f64| {
            i0 = i0.min(i);
            j0 = j0.min(j);
            i1 = i1.max(i + 1.0);
            j1 = j1.max(j + 1.0);
        };
        let same = field
            .as_ref()
            .is_some_and(|f| f.cols == cols && f.rows == rows);
        let terrain = self.terrain_field.as_ref();
        for k in 0..(cols * rows) as usize {
            let moved = match (&field, &drawn, terrain) {
                (Some(f), Some(dr), Some(t)) if same => {
                    (f64::from(dr[k]) - f64::from(t[k])).abs() > 1e-3
                        || f.h[k] != now.h[k]
                        || f.wl[k] != now.wl[k]
                }
                _ => true,
            };
            if moved {
                take((k as f64) % cols, (k as f64 / cols).floor());
            }
        }
        if let Some(f) = field
            .as_ref()
            .filter(|f| same && f.cover.len() == now.cover.len())
        {
            let cw = ((cols * LAND_CELL) / COVER_CELL).ceil();
            for k in 0..now.cover.len() {
                if f.cover[k] == now.cover[k] {
                    continue;
                }
                let (x, z) = (
                    (k as f64 % cw) * COVER_CELL,
                    (k as f64 / cw).floor() * COVER_CELL,
                );
                take((x / LAND_CELL).floor(), (z / LAND_CELL).floor());
                take(
                    (cols - 1.0).min(((x + COVER_CELL) / LAND_CELL).ceil()),
                    (rows - 1.0).min(((z + COVER_CELL) / LAND_CELL).ceil()),
                );
            }
        }
        let mut bx = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut add = |x0: f64, z0: f64, x1: f64, z1: f64| {
            bx[0] = bx[0].min(x0);
            bx[1] = bx[1].min(z0);
            bx[2] = bx[2].max(x1);
            bx[3] = bx[3].max(z1);
        };
        let roads_of = |w: &WorldStructure| {
            w.meta
                .as_ref()
                .and_then(|m| m.roads.clone())
                .unwrap_or_default()
        };
        for (a, b) in [(before, world), (world, before)] {
            let others = roads_of(b);
            for r in roads_of(a) {
                if others.contains(&r) {
                    continue;
                }
                let m = r.width / 2.0 + ROAD_VERGE + RELAY_REACH;
                for [x, z] in &r.points {
                    add(x - m, z - m, x + m, z + m);
                }
            }
            for p in &a.plots {
                if !b
                    .plots
                    .iter()
                    .any(|q| q.x == p.x && q.z == p.z && q.w == p.w && q.d == p.d)
                {
                    add(
                        p.x - RELAY_REACH,
                        p.z - RELAY_REACH,
                        p.x + p.w + RELAY_REACH,
                        p.z + p.d + RELAY_REACH,
                    );
                }
            }
        }
        if bx[0] <= bx[2] {
            take(
                0f64.max((bx[0] / LAND_CELL).floor()),
                0f64.max((bx[1] / LAND_CELL).floor()),
            );
            take(
                (cols - 1.0).min((bx[2] / LAND_CELL).ceil()),
                (rows - 1.0).min((bx[3] / LAND_CELL).ceil()),
            );
        }
        if i0 > i1 {
            return None;
        }
        let rect = LandRect {
            i0: i0.max(0.0),
            j0: j0.max(0.0),
            i1: i1.min(cols),
            j1: j1.min(rows),
        };
        Some(Relaid {
            rect,
            bx: [
                rect.i0 * LAND_CELL - RELAY_REACH,
                rect.j0 * LAND_CELL - RELAY_REACH,
                rect.i1 * LAND_CELL + RELAY_REACH,
                rect.j1 * LAND_CELL + RELAY_REACH,
            ],
        })
    }

    /// The woods' trees and bushes within `range` m of a point (those near the town only), for the birds.
    pub fn woods_near(&self, x: f64, z: f64, range: f64) -> Vec<PlantPlacement> {
        self.near_woods
            .iter()
            .filter(|p| libm::hypot(p.x - x, p.z - z) < range)
            .cloned()
            .collect()
    }

    /// Whether mountains rise round the town (the haze is thinner, so they're seen).
    pub fn mountainous(&self) -> bool {
        self.land.mountains.is_some_and(|m| m != 0.0)
    }

    /// Whether there is a sea or a lake (a big world's: water zones; with a height field, its water too).
    pub fn watered(&self) -> bool {
        self.drawn_watered || (self.height_field().is_some() && self.field_water.any)
    }

    /// Whether the water sheet at the sea's level is drawn.
    pub fn sea_sheet(&self) -> bool {
        self.drawn_watered || (self.height_field().is_some() && self.field_water.sea)
    }

    /// Draws the land from `land` from now on (the brushes change it in place, then `land_changed`); None: from the
    /// world's own (`meta.land`) if it has one, else from the landscape.
    pub fn set_land(&mut self, land: Option<Land>) {
        self.field_own = None;
        self.surface = None;
        self.stale = None;
        self.wet_sd = None;
        self.edge_wet = None;
        self.edge_rims = None;
        self.cover_seen = None;
        self.field_zones = None;
        if land.is_some()
            || self
                .laid_out
                .meta
                .as_ref()
                .is_some_and(|m| m.land.is_some())
        {
            self.adopt_land(land);
        }
        self.land_version += 1;
    }

    /// The samples in `rect` of the height field changed (a stroke done): its water's edge, its highest point and the
    /// zones of the cover kinds that changed made again; on a land its town follows, the surface solved again, the
    /// land it grades drawn from it again (the samples it changed join `rect`'s).
    pub fn land_changed(&mut self, rect: LandRect, solved: bool) -> LandRect {
        if self.height_field().is_none() {
            return rect;
        }
        let mut out = rect;
        if !solved {
            let plots = self.laid_out.plots.len();
            let settled = self.settled.take();
            if let Some(surface) = self.surface.as_mut() {
                let change = settled.unwrap_or_else(|| surface.update(&rect));
                self.built_moved = !change.roads.is_empty() || !change.plots.is_empty();
                self.stale = None;
                self.terrain_field = Some(lots_filled(surface, plots));
                if let Some(m) = change.rect {
                    out = LandRect {
                        i0: rect.i0.min(m.i0),
                        j0: rect.j0.min(m.j0),
                        i1: rect.i1.max(m.i1),
                        j1: rect.j1.max(m.j1),
                    };
                }
            }
        }
        self.measure_land(Some(rect));
        self.land_version += 1;
        out
    }

    /// Takes on `world`'s roads and junctions on this land: the surface is solved again for it, on the same land. Says
    /// the samples to draw again, in blocks of `TAKEN_BLOCK` samples at most; none: nothing to draw.
    pub fn take_roads(&mut self, world: &'w WorldStructure) -> Vec<LandRect> {
        if self.surface.is_none() {
            return Vec::new();
        }
        let before = self.laid_out;
        if std::ptr::eq(world, before) {
            return Vec::new();
        }
        let none = Vec::new();
        let old = before
            .meta
            .as_ref()
            .and_then(|m| m.roads.as_ref())
            .unwrap_or(&none);
        let now = world
            .meta
            .as_ref()
            .and_then(|m| m.roads.as_ref())
            .unwrap_or(&none);
        if now == old
            && junction_key(world.junctions.as_deref()) == junction_key(before.junctions.as_deref())
        {
            return Vec::new();
        }
        let drawn = self.terrain_field.clone();
        self.laid_out = world;
        let land = self
            .surface
            .take()
            .map(|s| s.land)
            .or(self.field_own.take());
        self.adopt_land(land);
        self.built_moved = true;
        self.land_version += 1;
        let Some(field) = self.height_field() else {
            return Vec::new();
        };
        let (cols, rows) = (field.cols, field.rows);
        let mut blocks: Vec<(f64, [f64; 4])> = Vec::new();
        let mut take = |i0: f64, j0: f64, i1: f64, j1: f64| {
            let (i0, j0, i1, j1) = (i0.max(0.0), j0.max(0.0), i1.min(cols), j1.min(rows));
            let mut bj = (j0 / TAKEN_BLOCK).floor();
            while bj * TAKEN_BLOCK < j1 {
                let mut bi = (i0 / TAKEN_BLOCK).floor();
                while bi * TAKEN_BLOCK < i1 {
                    let r = [
                        i0.max(bi * TAKEN_BLOCK),
                        j0.max(bj * TAKEN_BLOCK),
                        i1.min((bi + 1.0) * TAKEN_BLOCK),
                        j1.min((bj + 1.0) * TAKEN_BLOCK),
                    ];
                    let key = bj * 65536.0 + bi;
                    match blocks.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, b)) => {
                            *b = [
                                b[0].min(r[0]),
                                b[1].min(r[1]),
                                b[2].max(r[2]),
                                b[3].max(r[3]),
                            ]
                        }
                        None => blocks.push((key, r)),
                    }
                    bi += 1.0;
                }
                bj += 1.0;
            }
        };
        match (&drawn, &self.terrain_field) {
            (Some(dr), Some(t)) if dr.len() == t.len() => {
                for k in 0..t.len() {
                    if (f64::from(dr[k]) - f64::from(t[k])).abs() > 1e-3 {
                        let (i, j) = (k as f64 % cols, (k as f64 / cols).floor());
                        take(i, j, i + 1.0, j + 1.0);
                    }
                }
            }
            _ => take(0.0, 0.0, cols, rows),
        }
        let pad = 4.0;
        for (i, r) in now.iter().enumerate() {
            if i < old.len() && same_road(r, &old[i]) {
                continue;
            }
            let xs = r.points.iter().map(|p| p[0]);
            let zs = r.points.iter().map(|p| p[1]);
            let (x0, x1) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
            let (z0, z1) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
            take(
                (x0 / LAND_CELL).floor() - pad,
                (z0 / LAND_CELL).floor() - pad,
                (x1 / LAND_CELL).ceil() + pad,
                (z1 / LAND_CELL).ceil() + pad,
            );
        }
        blocks
            .into_iter()
            .map(|(_, [i0, j0, i1, j1])| LandRect { i0, j0, i1, j1 })
            .collect()
    }

    /// An earth stroke done over the samples in `rect`, on a land its town follows: the land settled under what is
    /// built, its surface solved for it (kept for the `land_changed` that follows). Says the samples it changed besides
    /// `rect`'s (None: none, or no town on the land).
    pub fn settle_land(&mut self, rect: LandRect, before: Option<&[i16]>) -> Option<LandRect> {
        let surface = self.surface.as_mut()?;
        let (more, change) = surface.settle_cuts(&rect, SETTLE_PASSES, before);
        self.settled = Some(change);
        more
    }

    /// `settle_land` done elsewhere on the same world (the game's editor settles on a surface of its own, `surface`, solved
    /// for the land as settled; `change`: what it moved): taken on with this landscape's own land, kept for the
    /// `land_changed` that follows, so the stroke's surface is solved once.
    pub fn take_settled(&mut self, mut surface: BuiltSurface<'w>, change: SurfaceChange) {
        let Some(own) = self.surface.as_mut() else {
            return;
        };
        std::mem::swap(&mut surface.land, &mut own.land);
        *own = surface;
        self.settled = Some(change);
    }

    /// The samples in `rect` changed under a stroke still going (a brush's stamp): drawn from the field as it is there
    /// until the stroke is done and the surface is solved again.
    pub fn land_stamped(&mut self, rect: LandRect) {
        if self.surface.is_none() {
            return;
        }
        self.stale = Some(match self.stale {
            Some(s) => LandRect {
                i0: s.i0.min(rect.i0),
                j0: s.j0.min(rect.j0),
                i1: s.i1.max(rect.i1),
                j1: s.j1.max(rect.j1),
            },
            None => rect,
        });
    }

    /// A height field taken on (None: the world's own, `meta.land`): its water, top and zones, and on a land its town
    /// follows the surface its town stands on.
    fn adopt_land(&mut self, land: Option<Land>) {
        let world = self.laid_out;
        match land {
            Some(l) if l.seeded == "follow" => {
                self.surface = surface_of(world, Some(l));
                self.field_own = None;
            }
            Some(l) => {
                self.surface = None;
                self.field_own = Some(l);
            }
            None => {
                self.surface = surface_of(world, None);
                self.field_own = match (
                    &self.surface,
                    world.meta.as_ref().and_then(|m| m.land.as_ref()),
                ) {
                    (None, Some(file)) => Some(decode_land(file)),
                    _ => None,
                };
            }
        }
        self.stale = None;
        self.terrain_field = self
            .surface
            .as_ref()
            .map(|s| lots_filled(s, world.plots.len()));
        self.cover_seen = None;
        // (The land `relayout` measured before, the same: its measures again, as `measure_land` would make them.)
        match self.measured.take() {
            Some((f, built, m))
                if built == self.built.is_some() && self.height_field() == Some(&f) =>
            {
                (self.wet_sd, self.edge_wet, self.edge_rims) = (m.wet_sd, m.edge_wet, m.edge_rims);
                (self.exits, self.round) = (m.exits, m.round);
                (self.field_water, self.field_top) = (m.field_water, m.field_top);
                (self.cover_seen, self.field_zones) = (m.cover_seen, m.field_zones);
            }
            _ => self.measure_land(None),
        }
    }

    /// The land (m) inside the world as its terrain draws it: `terrain_field`, or the field's where a stroke still
    /// going changed it, or the field's.
    fn field_at(&self, x: f64, z: f64) -> f64 {
        let field = self.height_field().expect("a height field");
        if let Some(t) = &self.terrain_field {
            let fresh = match self.stale {
                None => true,
                Some(r) => {
                    x < (r.i0 - 1.0) * LAND_CELL
                        || z < (r.j0 - 1.0) * LAND_CELL
                        || x > r.i1 * LAND_CELL
                        || z > r.j1 * LAND_CELL
                }
            };
            if fresh {
                return between(t, field.cols, field.rows, x, z);
            }
        }
        land_height(field, x, z)
    }

    /// The height field's water, top and (a big world's) zones from its cover: the cover kinds changed in `rect`, or all.
    fn measure_land(&mut self, rect: Option<LandRect>) {
        let land = self.height_field().expect("a height field");
        let wet_sd = wet_distance(land);
        let edge_wet = edge_water(land, END_REACH);
        let edge_rims = sea_rims(land, wet_sd.as_deref());
        let mut exits = land_exits(land, EXIT_MOST);
        exits.extend(sea_ways(land));
        let field_water = land_water(land);
        let field_top = land_top(land);
        let cover = land.cover.clone();
        let cols = land.cols;
        // (The zones made again only when the cover changed: a mask a kind.)
        let mut masks: Option<Vec<(ZoneKind, Vec<u8>)>> = None;
        if self.built.is_some() {
            let seen = self.cover_seen.as_ref();
            let mut changed: HashSet<u8> = HashSet::new();
            let mut skip = false;
            if let (Some(seen), Some(rect)) = (seen, rect) {
                if seen.len() == cover.len() {
                    let cw = ((cols * LAND_CELL) / COVER_CELL).ceil();
                    let cd = cover.len() as f64 / cw;
                    let ci0 = 0f64.max(((rect.i0 * LAND_CELL) / COVER_CELL).floor() - 1.0);
                    let cj0 = 0f64.max(((rect.j0 * LAND_CELL) / COVER_CELL).floor() - 1.0);
                    let ci1 = cw.min(((rect.i1 * LAND_CELL) / COVER_CELL).ceil() + 1.0);
                    let cj1 = cd.min(((rect.j1 * LAND_CELL) / COVER_CELL).ceil() + 1.0);
                    let mut j = cj0;
                    while j < cj1 {
                        let mut i = ci0;
                        while i < ci1 {
                            let k = (j * cw + i) as usize;
                            if seen[k] != cover[k] {
                                changed.insert(seen[k]);
                                changed.insert(cover[k]);
                            }
                            i += 1.0;
                        }
                        j += 1.0;
                    }
                    skip = changed.is_empty();
                }
            }
            if !skip {
                let partial = seen.is_some_and(|s| s.len() == cover.len()) && rect.is_some();
                let gw = 1f64.max((self.w / ZONE_CELL).ceil());
                let gd = 1f64.max((self.d / ZONE_CELL).ceil());
                let mut list = Vec::new();
                for (kind, value) in COVER_ZONES {
                    if partial && !changed.contains(&value) && self.field_zones.is_some() {
                        continue;
                    }
                    let mut mask = vec![0u8; (gw * gd) as usize];
                    for j in 0..gd as usize {
                        for i in 0..gw as usize {
                            if cover_at(
                                land,
                                (i as f64 + 0.5) * ZONE_CELL,
                                (j as f64 + 0.5) * ZONE_CELL,
                            ) == value
                            {
                                mask[j * gw as usize + i] = 1;
                            }
                        }
                    }
                    list.push((kind, mask));
                }
                masks = Some(list);
            }
        }
        self.wet_sd = wet_sd;
        self.edge_wet = edge_wet;
        self.edge_rims = edge_rims;
        self.exits = exits;
        self.round = OnceCell::new();
        self.field_water = field_water;
        self.field_top = field_top;
        if let Some(masks) = masks {
            self.cover_seen = Some(cover);
            match self.field_zones.as_mut() {
                Some(z) => {
                    for (kind, mask) in &masks {
                        z.set_mask(*kind, mask);
                    }
                }
                None => {
                    let refs: Vec<(ZoneKind, &[u8])> =
                        masks.iter().map(|(k, m)| (*k, m.as_slice())).collect();
                    self.field_zones =
                        Some(ZoneField::new(self.zone_list, self.w, self.d, Some(&refs)));
                }
            }
        }
    }

    /// What covers the ground at (x, z) (`COVER`): the height field's cover, else the zones' (fields, then woods, then
    /// meadows).
    pub fn cover_at(&self, x: f64, z: f64) -> u8 {
        if let Some(f) = self.height_field() {
            return cover_at(f, x, z);
        }
        let Some(zones) = &self.zones_today else {
            return COVER.open;
        };
        if zones.edge(ZoneKind::Fields, x, z) > 0.0 {
            COVER.fields
        } else if zones.edge(ZoneKind::Woods, x, z) > 0.0 {
            COVER.woods
        } else if zones.edge(ZoneKind::Meadow, x, z) > 0.0 {
            COVER.meadow
        } else {
            COVER.open
        }
    }

    /// The height the rock, the snow and the treeline go by.
    fn peaks(&self) -> f64 {
        let top = self.land.mountains.unwrap_or(0.0);
        if self.height_field().is_some() && self.field_top > LAND_PEAKS {
            top.max(self.field_top)
        } else {
            top
        }
    }

    /// Metres past the shoreline of the sea or the lake (above 0 in the water, below 0 on land); -Infinity without water.
    pub fn water_edge(&self, x: f64, z: f64) -> f64 {
        let Some(field) = self.height_field() else {
            return self.drawn_water_edge(x, z);
        };
        let mut e = wet_edge_at(
            field,
            self.wet_sd.as_deref(),
            x,
            z,
            self.edge_wet.as_deref(),
        );
        if x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return self.shore_in(x, z, e);
        }
        let (cx, cz) = (self.w.min(x.max(0.0)), self.d.min(z.max(0.0)));
        let out = libm::hypot(x - cx, z - cz);
        let k = smoothstep(0.0, ROUND_IN, out);
        let grid = if k > 0.0 && edge_water_at(field, self.edge_wet.as_deref(), x, z) != EDGE_POND {
            self.past_water()
        } else {
            None
        };
        if let Some((grid, metres)) = grid {
            let g = water_grid_at(grid, x, z);
            let own = if g > e {
                e + (g - e)
                    * self.sea_past(
                        grid,
                        cx + ((x - cx) / out) * ROUND_IN,
                        cz + ((z - cz) / out) * ROUND_IN,
                    )
            } else {
                e
            };
            e = own + (water_grid_at(metres, x, z) - own) * k;
        }
        self.down_valleys(x, z, e)
    }

    /// The field's water's edge `e` at (x, z) inside the world, within `BLEND_IN` m of its edge drawn into the water
    /// rounded past it where that is wetter.
    fn shore_in(&self, x: f64, z: f64, e: f64) -> f64 {
        let (dx0, dz0, dx1, dz1) = (x, z, self.w - x, self.d - z);
        let d = dx0.min(dz0).min(dx1).min(dz1);
        if d >= BLEND_IN || self.wet_sd.is_none() {
            return e;
        }
        let (px, pz) = if d == dx0 {
            (-ROUND_IN, z)
        } else if d == dz0 {
            (x, -ROUND_IN)
        } else if d == dx1 {
            (self.w + ROUND_IN, z)
        } else {
            (x, self.d + ROUND_IN)
        };
        let field = self.height_field().expect("a height field");
        if edge_water_at(field, self.edge_wet.as_deref(), px, pz) == EDGE_POND {
            return e;
        }
        let grid = self.past_water();
        let g = grid.map_or(e, |(g, _)| water_grid_at(g, x, z));
        if g <= e {
            return e;
        }
        e + (g - e)
            * (1.0 - smoothstep(0.0, BLEND_IN, d))
            * self.sea_past(&grid.expect("a grid").0, px, pz)
    }

    fn sea_past(&self, grid: &WaterGrid, px: f64, pz: f64) -> f64 {
        smoothstep(-1.0, 3.0, water_grid_at(grid, px, pz))
    }

    /// The land `h` at (x, z) inside the world as drawn by its shore (`shore_in`).
    fn land_in(&self, x: f64, z: f64, h: f64) -> f64 {
        if self.wet_sd.is_none() || x.min(z).min(self.w - x).min(self.d - z) >= BLEND_IN {
            return h;
        }
        let field = self.height_field().expect("a height field");
        let e = wet_edge_at(
            field,
            self.wet_sd.as_deref(),
            x,
            z,
            self.edge_wet.as_deref(),
        );
        let moved = self.shore_in(x, z, e) - e;
        if moved > 0.0 {
            h + (self.bank(h, e + moved) - h) * smoothstep(0.0, 1.0, moved)
        } else {
            h
        }
    }

    /// The field's water rounded past its edge and its shore as metres from it: made when first asked after the
    /// field's water was measured. None without water.
    fn past_water(&self) -> Option<&(WaterGrid, WaterGrid)> {
        self.round
            .get_or_init(|| {
                let wet_sd = self.wet_sd.as_deref()?;
                let field = self.height_field()?;
                let pad = ((self.ring + 16.0) / ROUND_CELL).ceil() * ROUND_CELL;
                let (w, d) = (self.w, self.d);
                let (x0, z0, x1, z1) = (BLEND_IN, BLEND_IN, w - BLEND_IN, d - BLEND_IN);
                let edge = |x: f64, z: f64| {
                    carried_wet_edge_at(
                        field,
                        Some(wet_sd),
                        x,
                        z,
                        self.edge_wet.as_deref(),
                        self.edge_rims.as_deref(),
                    )
                };
                let held = |x: f64, z: f64| x >= x0 && z >= z0 && x <= x1 && z <= z1;
                let grid = rounded_water(-pad, -pad, w + pad, d + pad, &edge, Some(&held));
                let metres = water_metres(&grid);
                Some((grid, metres))
            })
            .as_ref()
    }

    /// The water's edge `e` at (x, z) past the field's edge, with a sea river's channel widening down its valley.
    fn down_valleys(&self, x: f64, z: f64, mut e: f64) -> f64 {
        let mut capped = CapWet::default();
        for exit in &self.exits {
            if !exit.sea {
                continue;
            }
            let [d, a] = self.exit_frame(exit, x, z);
            if d > 0.0 {
                valley_cap(exit, d, a, WATER_Y, &mut capped);
                e = e.max(capped.wet);
            }
        }
        e
    }

    /// `water_edge` as the landscape lays it out (without a height field).
    fn drawn_water_edge(&self, x: f64, z: f64) -> f64 {
        match &self.land.water {
            None => match &self.zones_today {
                Some(zones) => {
                    zones.edge(ZoneKind::Water, x, z)
                        - (fbm(x * 0.03, z * 0.03, self.seed + 61.0, 3, 0.0) - 0.45) * 6.0
                }
                None => f64::NEG_INFINITY,
            },
            Some(LandscapeWater::Sea { side, shore }) => {
                let past = if *side == WaterSide::Zmin {
                    -z
                } else {
                    z - self.d
                };
                past - shore - fbm(x * 0.02, 3.7, self.seed + 61.0, 3, 0.0) * 8.0
            }
            Some(LandscapeWater::Lake {
                x: wx,
                z: wz,
                rx,
                rz,
            }) => {
                let dx = (x - wx) / rx;
                let dz = (z - wz) / rz;
                let r = libm::hypot(dx, dz)
                    * (1.0
                        + (fbm(
                            libm::atan2(dz, dx) * 1.3 + 9.0,
                            0.5,
                            self.seed + 67.0,
                            2,
                            0.0,
                        ) - 0.5)
                            * 0.25);
                (1.0 - r) * rx.min(*rz)
            }
        }
    }

    /// A big world's distance from what is built (`distance_to_town`'s), to tell another town on the same land by
    /// (`built_changed`).
    pub fn built(&self) -> Option<&BuiltField> {
        self.built.as_ref()
    }

    /// The box (m) round the cells whose distance from what is built differs from `was`'s where either is under
    /// `reach` m (as far as `distance_to_town` matters), past the world's edge by `reach` where such a cell is on it
    /// (the edge cells' distances carry out). An empty box (`[∞, ∞, -∞, -∞]`) when none differ; None when they can't
    /// be told apart cell by cell (one has no field, or another size).
    pub fn built_changed(&self, was: Option<&BuiltField>, reach: f64) -> Option<[f64; 4]> {
        match (was, &self.built) {
            (None, None) => Some([
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ]),
            (Some(a), Some(b)) => b.changed_from(a, reach),
            _ => None,
        }
    }

    /// Distance from the town rectangle (0 inside); a big world: from what is built.
    pub fn distance_to_town(&self, x: f64, z: f64) -> f64 {
        let dx = (-x).max(0.0).max(x - self.w);
        let dz = (-z).max(0.0).max(z - self.d);
        let Some(b) = &self.built else {
            return libm::hypot(dx, dz);
        };
        let cx = 0f64.max(((b.gw - 1) as f64).min((self.w.min(x.max(0.0)) / BUILT_CELL).floor()))
            as usize;
        let cz = 0f64.max(((b.gd - 1) as f64).min((self.d.min(z.max(0.0)) / BUILT_CELL).floor()))
            as usize;
        libm::hypot(dx, dz) + f64::from(b.dist[cz * b.gw + cx])
    }

    fn built_field(world: &WorldStructure, w: f64, d: f64) -> BuiltField {
        let gw = (w / BUILT_CELL).ceil() as usize;
        let gd = (d / BUILT_CELL).ceil() as usize;
        let mut dist = vec![1e9f32; gw * gd];
        let mut mark = |x0: f64, z0: f64, x1: f64, z1: f64| {
            let mut cz = 0f64.max((z0 / BUILT_CELL).floor());
            while cz <= ((gd - 1) as f64).min((z1 / BUILT_CELL).floor()) {
                let mut cx = 0f64.max((x0 / BUILT_CELL).floor());
                while cx <= ((gw - 1) as f64).min((x1 / BUILT_CELL).floor()) {
                    dist[cz as usize * gw + cx as usize] = 0.0;
                    cx += 1.0;
                }
                cz += 1.0;
            }
        };
        for p in &world.plots {
            mark(p.x, p.z, p.x + p.w, p.z + p.d);
        }
        for r in world
            .meta
            .as_ref()
            .and_then(|m| m.roads.as_ref())
            .into_iter()
            .flatten()
        {
            let half = r.width / 2.0 + 2.0;
            for i in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[i], r.points[i + 1]);
                let n = 1f64.max((libm::hypot(bx - ax, bz - az) / BUILT_CELL).ceil());
                let mut k = 0.0;
                while k <= n {
                    let (x, z) = (ax + ((bx - ax) * k) / n, az + ((bz - az) * k) / n);
                    mark(x - half, z - half, x + half, z + half);
                    k += 1.0;
                }
            }
        }
        let c = BUILT_CELL;
        let diag = c * std::f64::consts::SQRT_2;
        let relax = |dist: &mut [f32], i: usize, j: usize, cost: f64| {
            let v = f64::from(dist[j]) + cost;
            if v < f64::from(dist[i]) {
                dist[i] = v as f32;
            }
        };
        for z in 0..gd {
            for x in 0..gw {
                let i = z * gw + x;
                if x > 0 {
                    relax(&mut dist, i, i - 1, c);
                }
                if z > 0 {
                    relax(&mut dist, i, i - gw, c);
                    if x > 0 {
                        relax(&mut dist, i, i - gw - 1, diag);
                    }
                    if x < gw - 1 {
                        relax(&mut dist, i, i - gw + 1, diag);
                    }
                }
            }
        }
        for z in (0..gd).rev() {
            for x in (0..gw).rev() {
                let i = z * gw + x;
                if x < gw - 1 {
                    relax(&mut dist, i, i + 1, c);
                }
                if z < gd - 1 {
                    relax(&mut dist, i, i + gw, c);
                    if x < gw - 1 {
                        relax(&mut dist, i, i + gw + 1, diag);
                    }
                    if x > 0 {
                        relax(&mut dist, i, i + gw - 1, diag);
                    }
                }
            }
        }
        BuiltField { gw, gd, dist }
    }

    /// Height of the land, levelled under the roads out of town. On a land its town follows, inside the world the
    /// surface anything stands on: a lot's pad, a road's height, else the graded land.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        if self.surface.is_some() && x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return if self.stale.is_some() {
                self.stale_at(x, z)
            } else {
                self.built_at(x, z)
            };
        }
        let h = self.ground(x, z);
        let Some(road) = self.roads.near(x, z) else {
            return h;
        };
        // Level with the road across it, then graded back into the land beside it.
        let t = 1.0
            - smoothstep(
                road.width / 2.0 + 0.4,
                road.width / 2.0 + ROAD_VERGE,
                road.dist,
            );
        h + (road.h - 0.02 - h) * t
    }

    /// Whether the land has lots' pads (a land its town follows: `pad_at`).
    pub fn has_pads(&self) -> bool {
        self.surface.is_some()
    }

    /// On a land its town follows, the pad (m) of the lot a point is in (the highest where two touch), or None.
    pub fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        self.surface.as_ref()?.pad_at(x, z)
    }

    fn stale_at(&self, x: f64, z: f64) -> f64 {
        let r = self.stale.expect("a stroke going");
        if x < (r.i0 - 1.0) * LAND_CELL
            || z < (r.j0 - 1.0) * LAND_CELL
            || x > r.i1 * LAND_CELL
            || z > r.j1 * LAND_CELL
        {
            return self.built_at(x, z);
        }
        land_height(self.height_field().expect("a height field"), x, z)
    }

    fn built_at(&self, x: f64, z: f64) -> f64 {
        let s = self.surface.as_ref().expect("a surface");
        if let Some(pad) = s.pad_at(x, z) {
            return pad;
        }
        match s.road_at(x, z) {
            Some((road, at)) => s.road_y(road, at),
            None => self.field_at(x, z),
        }
    }

    /// The terrain's height (m) at a point of its grid: `height_at`, but on a land its town follows the graded land
    /// inside the world (by the edge as its shore is drawn, `land_in`).
    pub fn terrain_at(&self, x: f64, z: f64) -> f64 {
        if self.surface.is_some() && x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return self.land_in(x, z, self.field_at(x, z));
        }
        self.height_at(x, z)
    }

    /// How high the mountains rise on this side, 0..1.
    fn openness(&self, z: f64) -> f64 {
        smoothstep(-0.9, 0.1, (z - self.d / 2.0) / (self.d / 2.0 + 90.0))
    }

    /// Height the mountains (if any) add at a point `dist` from the town.
    fn mountain(&self, x: f64, z: f64, dist: f64) -> f64 {
        let top = self.land.mountains.unwrap_or(0.0);
        if top == 0.0 {
            return 0.0;
        }
        let ramp = if self.relief.is_some() {
            smoothstep(
                EDGE_MOUNTAINS[0],
                EDGE_MOUNTAINS[1],
                libm::hypot((-x).max(0.0).max(x - self.w), (-z).max(0.0).max(z - self.d)),
            )
        } else {
            smoothstep(APRON + 10.0, APRON + 130.0, dist)
        };
        if ramp <= 0.0 {
            return 0.0;
        }
        let open = self.openness(z);
        let mut pass = 1.0f64;
        for e in &self.passes {
            let past = (x - e.x) * e.dx + (z - e.z) * e.dz;
            if past <= 0.0 {
                continue;
            }
            let aside = ((x - e.x) * e.dz - (z - e.z) * e.dx).abs();
            pass = pass.min(
                1.0 - smoothstep(0.0, 50.0, past) * (1.0 - smoothstep(14.0, 70.0, aside)) * 0.8,
            );
        }
        let crest = ridged(x * 0.0075, z * 0.0075, self.seed + 211.0, 5);
        top * ramp * open * pass * (0.25 + 0.75 * crest)
    }

    /// Height of the land before the roads are cut in (see the TS).
    pub fn ground(&self, x: f64, z: f64) -> f64 {
        let Some(field) = self.height_field() else {
            return self.drawn_ground(x, z, true);
        };
        let edge_wet = self.edge_wet.as_deref();
        if x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            let h = self.land_in(x, z, self.field_at(x, z));
            return if (x > (field.cols - 1.0) * LAND_CELL || z > (field.rows - 1.0) * LAND_CELL)
                && edge_water_at(field, edge_wet, x, z) == EDGE_POND
            {
                self.end_bank(field, x, z, h)
            } else {
                h
            };
        }
        let cx = self.w.min(x.max(0.0));
        let cz = self.d.min(z.max(0.0));
        let pond = edge_water_at(field, edge_wet, x, z) == EDGE_POND;
        let e = if pond {
            None
        } else {
            Some(self.water_edge(x, z))
        };
        let today = self.past_ground(x, z, e);
        let fade = 1.0 - smoothstep(0.0, LAND_EDGE_FADE, libm::hypot(x - cx, z - cz));
        if fade <= 0.0 {
            return self.valley(x, z, today);
        }
        let edge = if pond {
            self.end_bank(field, cx, cz, self.field_at(cx, cz))
        } else {
            self.land_in(cx, cz, self.field_at(cx, cz))
        };
        let base = self.past_ground(
            cx,
            cz,
            if pond {
                None
            } else {
                Some(self.water_edge(cx, cz))
            },
        );
        let carry = match e {
            None => edge - base,
            Some(e) => {
                (edge.max(BANK_TOP) - base.max(BANK_TOP))
                    * (1.0 - smoothstep(-self.beach * 1.5, 0.0, e))
            }
        };
        let h = today + carry * fade;
        self.valley(
            x,
            z,
            if pond {
                h.max(WATER_Y + END_BANK * fade)
            } else {
                h
            },
        )
    }

    /// The ground `h` past the land's edge at (x, z), opened into a valley where a river leaves the land. Only ever lowered.
    fn valley(&self, x: f64, z: f64, mut h: f64) -> f64 {
        let mut capped = CapWet::default();
        for e in &self.exits {
            if e.wide == Some(true) {
                continue;
            }
            let [d, a] = self.exit_frame(e, x, z);
            if d <= 0.0 {
                continue;
            }
            valley_cap(e, d, a, WATER_Y, &mut capped);
            let (cap, wet) = (capped.cap, capped.wet);
            let k = smoothstep(0.0, VALLEY_IN, d).max(1.0 - smoothstep(0.0, VALLEY_BANK, -wet));
            if h > cap || (!e.sea && wet > -VALLEY_BANK) {
                h += (cap - h) * k;
            }
        }
        h
    }

    /// How far (m) (x, z) lies past the land's edge on `exit`'s side, and across from its middle along that side.
    fn exit_frame(&self, e: &LandExit, x: f64, z: f64) -> [f64; 2] {
        let across = e.side == 0 || e.side == 2;
        let d = match e.side {
            0 => -z,
            1 => x - self.w,
            2 => z - self.d,
            _ => -x,
        };
        [d, ((if across { x } else { z }) - e.at).abs()]
    }

    /// The ways out as measured now (kept by a stroke's end to see whether its valleys moved).
    pub fn land_exits(&self) -> &[LandExit] {
        &self.exits
    }

    /// The box (m) of the land past the edge on each side whose ways out are not the same as `before`'s. None: none did.
    pub fn valleys_moved(&self, before: &[LandExit]) -> Option<[f64; 4]> {
        let side_list = |list: &[LandExit], side: u8| {
            list.iter()
                .filter(|e| e.side == side)
                .cloned()
                .collect::<Vec<_>>()
        };
        let (size, _) = self.terrain_grid();
        let (x0, z0, x1, z1) = (
            self.w / 2.0 - size / 2.0,
            self.d / 2.0 - size / 2.0,
            self.w / 2.0 + size / 2.0,
            self.d / 2.0 + size / 2.0,
        );
        let mut bx: Option<[f64; 4]> = None;
        for side in 0..4u8 {
            if side_list(before, side) == side_list(&self.exits, side) {
                continue;
            }
            let ring = match side {
                0 => [x0, z0, x1, 0.0],
                1 => [self.w, z0, x1, z1],
                2 => [x0, self.d, x1, z1],
                _ => [x0, z0, 0.0, z1],
            };
            bx = Some(match bx {
                Some(b) => [
                    b[0].min(ring[0]),
                    b[1].min(ring[1]),
                    b[2].max(ring[2]),
                    b[3].max(ring[3]),
                ],
                None => ring,
            });
        }
        bx
    }

    /// The ground `h` at (x, z), by the field's edge where a pond or a river reaches it, raised to the bank it ends behind.
    fn end_bank(&self, field: &Land, x: f64, z: f64, h: f64) -> f64 {
        let k = ((field.rows - 1.0).min(0f64.max(js::round(z / LAND_CELL))) * field.cols
            + (field.cols - 1.0).min(0f64.max(js::round(x / LAND_CELL)))) as usize;
        let level = field.wl[k];
        if level != NONE && level != SEA_CM && level > field.h[k] {
            h.max((f64::from(level) / 100.0).max(WATER_Y) + END_BANK)
        } else {
            h
        }
    }

    /// `ground` as the landscape lays it out (without a height field); `dig`: its water's bed and banks too.
    fn drawn_ground(&self, x: f64, z: f64, dig: bool) -> f64 {
        let dist = self.distance_to_town(x, z);
        let l = &self.land;
        let water = self.drawn_watered;
        let mut h = 0.0;
        if dist > APRON {
            let rise = smoothstep(APRON, APRON + l.rise, dist);
            let open = if self.mountainous() {
                self.openness(z)
            } else {
                1.0
            };
            let hills = (fbm(x * 0.018, z * 0.018, self.seed, 4, 0.0) * l.hills
                - (l.hills * 4.0) / 14.0)
                * (0.15 + 0.85 * open);
            let rim_from = if self.zones_today.is_some() {
                libm::hypot((-x).max(0.0).max(x - self.w), (-z).max(0.0).max(z - self.d))
            } else {
                dist - l.rim_from
            };
            let rim = libm::pow(rim_from.max(0.0) / RING, 2.0) * l.rim * open;
            let low: f64 = if water { 0.0 } else { -0.4 };
            if self.relief.is_some() {
                let r = self.relieved(x, z, dist, open);
                h = low.max(rise * hills + rim + r) + 0f64.max(self.mountain(x, z, dist) - 0.5 * r);
            } else {
                let zoned = match &self.zones_today {
                    Some(zones) => {
                        zones.share(ZoneKind::Hill, x, z, 40.0)
                            * BIG_HILLS
                            * (0.55
                                + 0.9 * fbm(x * 0.008 + 5.0, z * 0.008, self.seed + 303.0, 3, 0.0))
                    }
                    None => 0.0,
                };
                h = low.max(rise * (hills + zoned) + rim) + self.mountain(x, z, dist);
            }
        }
        if !water || dist == 0.0 || !dig {
            return h;
        }
        let e = self.drawn_water_edge(x, z);
        let beach = self.beach;
        if e < -beach * 1.5 {
            return h;
        }
        if e > 0.0 {
            return WATER_Y - 4f64.min(e * 0.22 + e * e * 0.004);
        }
        let bank = WATER_Y - e * 0.09;
        h + (h.min(bank) - h) * smoothstep(-beach * 1.5, -beach * 0.3, e)
    }

    /// The landscape's own land at (x, z) past a height field's edge, by the field's water there (`e`; None by a pond's end).
    fn past_ground(&self, x: f64, z: f64, e: Option<f64>) -> f64 {
        let h = self.drawn_ground(x, z, false);
        match e {
            None => h,
            Some(e) => self.bank(h, e),
        }
    }

    /// The land `h` brought down by water whose edge is `e` m off.
    fn bank(&self, h: f64, e: f64) -> f64 {
        let beach = self.beach * 1.5;
        if e > 0.0 {
            return h.min(WATER_Y - 4f64.min(e * 0.22 + e * e * 0.004));
        }
        h.min(WATER_Y + (-e).min(beach) * 0.09 + (-e - beach).max(0.0) * SHORE_RISE)
    }

    /// The relief grid's height (m) at (x, z), read between the cells' middles, the edge's past the world's edge.
    pub fn relief_at(&self, x: f64, z: f64) -> f64 {
        let Some(r) = &self.relief else { return 0.0 };
        let gx = (r.cols - 1.0).min(0f64.max(x / r.cell - 0.5));
        let gz = (r.rows - 1.0).min(0f64.max(z / r.cell - 0.5));
        let (x0, z0) = (gx.floor(), gz.floor());
        let (x1, z1) = ((r.cols - 1.0).min(x0 + 1.0), (r.rows - 1.0).min(z0 + 1.0));
        let (u, v) = (gx - x0, gz - z0);
        let at = |z: f64, x: f64| f64::from(r.h[(z * r.cols + x) as usize]);
        let (a, b, c, d) = (at(z0, x0), at(z0, x1), at(z1, x0), at(z1, x1));
        (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v
    }

    /// What a relief grid raises the land by at (x, z), `dist` m from what is built.
    fn relieved(&self, x: f64, z: f64, dist: f64, open: f64) -> f64 {
        let r = self.relief_at(x, z);
        if r <= 0.0 {
            return 0.0;
        }
        let mut g = r * (0.85 + 0.3 * fbm(x * 0.012, z * 0.012, self.seed + 517.0, 3, 0.0));
        if self.mountainous() && g > 15.0 {
            g += g
                * 0.35
                * (ridged(x * 0.0075, z * 0.0075, self.seed + 211.0, 5) - 0.5)
                * smoothstep(15.0, 25.0, g)
                * (0.4 + 0.6 * open);
        }
        smooth_min(
            g,
            self.relief.as_ref().expect("a relief").slope * 0f64.max(dist - APRON),
            RELIEF_BLEND,
        )
    }

    /// No trees above this (m) among mountains, give or take, and the alpine meadow from about here.
    fn tree_top(&self) -> f64 {
        let top = self.peaks();
        if self.relief.is_some() && top != 0.0 {
            top * RELIEF_TREELINE
        } else {
            TREELINE
        }
    }

    /// The terrain's square (m across, centred on the town) and its quads across.
    pub fn terrain_grid(&self) -> (f64, f64) {
        let size = self.w.max(self.d) + self.ring * 2.0;
        (size, TERRAIN_SEGMENTS.min(js::round(size / TERRAIN_STEP)))
    }

    /// The sheet of the sea or the lake: its size, at the water line under the whole landscape: (size, x, y, z).
    pub fn water_sheet(&self) -> [f64; 4] {
        [self.terrain_grid().0, self.w / 2.0, WATER_Y, self.d / 2.0]
    }

    /// The layout as it paints and grows: with the farmland's patchwork made for as long as it is borrowed.
    pub fn painter(&self) -> Painter<'_, 'w> {
        Painter {
            l: self,
            pw: self.patchwork(),
        }
    }

    /// The farmland's patchwork: a big world's fields where its field zones are (a height field's cover), an older
    /// town's in a ring round it. None: no farmland.
    fn patchwork(&self) -> Option<Patchwork<'_>> {
        let zones = self.zones();
        let grid = match zones {
            Some(z) => {
                if z.has(ZoneKind::Fields) {
                    Some(self.land.fields.as_ref().map_or(
                        FieldGrid {
                            size: 34.0,
                            angle: hash(3.0, 5.0, self.seed) * PI,
                        },
                        |g| FieldGrid {
                            size: g.size,
                            angle: g.angle,
                        },
                    ))
                } else {
                    None
                }
            }
            None => self.land.fields.as_ref().map(|g| FieldGrid {
                size: g.size,
                angle: g.angle,
            }),
        }?;
        let top = self.peaks();
        let clip: FieldClip<'_> = Box::new(move |x, z| self.field_clip(x, z));
        let test: FieldTest<'_> = Box::new(move |x, z| {
            // (No fields up a mountain past its trees.)
            if top != 0.0 && self.height_at(x, z) > self.tree_top() {
                return FieldVerdict::Never;
            }
            let [edge, dry] = self.field_clip(x, z);
            if dry <= 0.0 || self.distance_to_town(x, z) < APRON + 3.0 {
                return FieldVerdict::Out;
            }
            let inside = if self.zones().is_some() {
                edge > 0.0
            } else {
                self.distance_to_town(x, z) < self.ring * 0.72
            };
            if inside {
                FieldVerdict::In
            } else {
                FieldVerdict::Out
            }
        });
        Some(Patchwork::new(grid, self.seed, test, Some(clip)))
    }

    /// Where the fields stop: the farmland's own edge (a big world's field zones), and the dry land's.
    fn field_clip(&self, x: f64, z: f64) -> [f64; 2] {
        let zones = self.zones();
        let mut dry = if self.watered() {
            -self.water_edge(x, z) - self.beach
        } else {
            f64::INFINITY
        };
        if zones.is_some() {
            dry = dry.min(x).min(z).min(self.w - x).min(self.d - z);
        }
        [
            zones.map_or(f64::INFINITY, |z0| z0.edge(ZoneKind::Fields, x, z)),
            dry,
        ]
    }

    /// The woods' numbers as the landscape has them.
    fn woods_rules(&self) -> WoodsRules {
        let scrub = self.land.scrub.map(|s| 0.92f64.min(s.max(0.0)));
        let (bush_to, small_to) = match scrub {
            None => (0.2, 0.26),
            Some(s) => (0.08 + (s * 2.0) / 3.0, 0.08 + s),
        };
        WoodsRules {
            beach: self.beach,
            treeline: self.tree_top(),
            scatter: self.land.scatter.unwrap_or(1.0),
            bush_to,
            small_to,
            top: self.peaks(),
        }
    }

    /// How the woods' squares are named.
    pub fn woods_sectors(&self) -> Sectors {
        let cell = if self.built.is_some() {
            self.growth.big_woods_cell
        } else {
            self.growth.woods_cell
        };
        if cell > 0.0 {
            Sectors::Squares(cell)
        } else {
            Sectors::Round {
                cx: self.w / 2.0,
                cz: self.d / 2.0,
            }
        }
    }

    /// The landscape's square and its `LAND_BLOCK` squares: the first's indices and how many across.
    fn block_grid(&self) -> (f64, f64, usize) {
        let size = self.w.max(self.d) + self.ring * 2.0;
        let x0 = self.w / 2.0 - size / 2.0;
        let z0 = self.d / 2.0 - size / 2.0;
        let bx0 = (x0 / LAND_BLOCK).floor();
        let bz0 = (z0 / LAND_BLOCK).floor();
        let n = (((x0 + size) / LAND_BLOCK).floor() - bx0)
            .max(((z0 + size) / LAND_BLOCK).floor() - bz0)
            + 1.0;
        (bx0, bz0, n as usize)
    }

    /// The squares (`block_grid` indices) a box (m) reaches, or all of them.
    fn blocks_in(&self, bx: Option<[f64; 4]>) -> Vec<usize> {
        let (bx0, bz0, n) = self.block_grid();
        let nf = n as f64;
        let [i0, j0, i1, j1] = match bx {
            Some(b) => [
                (b[0] / LAND_BLOCK).floor() - bx0,
                (b[1] / LAND_BLOCK).floor() - bz0,
                (b[2] / LAND_BLOCK).floor() - bx0,
                (b[3] / LAND_BLOCK).floor() - bz0,
            ],
            None => [0.0, 0.0, nf - 1.0, nf - 1.0],
        };
        let mut out = Vec::new();
        let mut j = j0.max(0.0);
        while j <= (nf - 1.0).min(j1) {
            let mut i = i0.max(0.0);
            while i <= (nf - 1.0).min(i1) {
                out.push((j * nf + i) as usize);
                i += 1.0;
            }
            j += 1.0;
        }
        out
    }

    /// Woods outside the town: mixed deciduous / birch / conifer stands with bushes and rocks (see the TS).
    pub fn woods(&mut self) -> Woods {
        let mut near = Placements::new();
        let mut far = Placements::new();
        let mut plants = Vec::new();
        let size = self.w.max(self.d) + self.ring * 2.0;
        let x0 = self.w / 2.0 - size / 2.0;
        let z0 = self.d / 2.0 - size / 2.0;
        let mut rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x5eed));
        let blocks = if self.height_field().is_some() {
            // A height field's woods in squares, each from its own stream.
            let (_, _, n) = self.block_grid();
            let mut blocks = vec![None; n * n];
            let p = self.painter();
            p.woods_blocks(&mut blocks, None);
            p.gather_woods(&blocks, &mut near, &mut far, &mut plants);
            rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x0c4a2d));
            p.plant_orchards(&mut rand, &mut far);
            Some(blocks)
        } else {
            let p = self.painter();
            let rules = self.woods_rules();
            let spacing = 4.2;
            let mut gx = 0.0;
            while gx * spacing < size {
                let mut gz = 0.0;
                while gz * spacing < size {
                    let x = x0 + (gx + rand.next()) * spacing;
                    let z = z0 + (gz + rand.next()) * spacing;
                    p.plant(
                        x,
                        z,
                        &mut rand,
                        &rules,
                        1.0,
                        &mut near,
                        &mut far,
                        &mut plants,
                    );
                    gz += 1.0;
                }
                gx += 1.0;
            }
            p.farm_plants(
                [x0, z0, x0 + size, z0 + size],
                &mut near,
                &mut far,
                &mut plants,
            );
            p.plant_orchards(&mut rand, &mut far);
            None
        };
        self.wood_blocks = blocks;
        self.near_woods = plants;
        Woods {
            near,
            far,
            sectors: self.woods_sectors(),
        }
    }

    /// A height field's woods grown again where a box (m) reaches (a stroke's, done): the squares there from their own
    /// streams, the orchards on the land as it is now; all of the woods as placed, and which models' trees changed.
    pub fn woods_again(&mut self, bx: Option<[f64; 4]>) -> (Woods, HashSet<String>) {
        let (_, _, n) = self.block_grid();
        let mut blocks = self.wood_blocks.take().unwrap_or_else(|| vec![None; n * n]);
        let mut near = Placements::new();
        let mut far = Placements::new();
        let mut plants = Vec::new();
        let changed = {
            let p = self.painter();
            let mut changed = p.woods_blocks(&mut blocks, bx);
            p.gather_woods(&blocks, &mut near, &mut far, &mut plants);
            p.plant_orchards(
                &mut mulberry32(f64::from(js::to_int32(self.seed) ^ 0x0c4a2d)),
                &mut far,
            );
            if !self.orchards.is_empty() {
                changed.insert("model.tree.fruit".to_string());
            }
            changed
        };
        self.wood_blocks = Some(blocks);
        self.near_woods = plants;
        (
            Woods {
                near,
                far,
                sectors: self.woods_sectors(),
            },
            changed,
        )
    }

    /// Wildflowers on the town's tiles and round it (the grass itself is drawn on the GPU). The draws are the ones the
    /// lawn's tufts were placed with, in their order, so the flowers stand where they always have.
    pub fn lawns(&mut self, world: &WorldStructure) -> Vec<LawnPlacement> {
        if self.height_field().is_some() {
            self.flower_blocks = None;
            return self.lawns_again(world, None).0;
        }
        let fd = &*FLOWER_DRIFTS;
        let fp = &*FLOWER_PATCHES;
        let (ww, dd) = (world.width, ground_depth(world));
        let (wu, du) = (ww as usize, dd as usize);
        let mut rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x1a3d));
        // (Tiles whose middle is paved.)
        let paved = super::unlawned(world, false);
        let mut flowers: Vec<Matrix> = Vec::new();
        let mut flower_tiles: Vec<i32> = Vec::new();
        for z in 0..du {
            for x in 0..wu {
                let i = z * wu + x;
                if paved[i] != 0 {
                    continue;
                }
                // (Where the tufts were, before the grass: one or two a tile.)
                let n = if rand.next() < 0.5 { 2 } else { 1 };
                for _ in 0..n * TUFT_DRAWS {
                    rand.next();
                }
                let (xf, zf) = (x as f64, z as f64);
                let drift = smoothstep(
                    fd.from,
                    fd.full,
                    value_noise(xf / fd.span, zf / fd.span, self.seed + 421.0, 0.0),
                );
                if rand.next() < fd.single + fd.dense * drift
                    && !(self.zones().is_some()
                        && self.water_edge(xf + 0.5, zf + 0.5) > -self.beach * 0.6)
                {
                    let s = 0.8 + rand.next() * 0.5;
                    flowers.push(scatter(xf, zf, &mut rand, s));
                    flower_tiles.push(i as i32);
                }
            }
        }
        // Lawn detail around the town too, thinning out with distance.
        for _ in 0..5000 {
            let x = -APRON - 30.0 + rand.next() * (ww + APRON * 2.0 + 60.0);
            let z = -APRON - 30.0 + rand.next() * (dd + APRON * 2.0 + 60.0);
            let dist = self.distance_to_town(x, z);
            if dist == 0.0 || rand.next() < dist / 40.0 || self.water_edge(x, z) > -self.beach * 0.6
            {
                continue;
            }
            if let Some(road) = self.roads.near(x, z) {
                if road.dist < road.width / 2.0 + 0.3 {
                    continue;
                }
            }
            let scale = 0.8 + rand.next() * 0.7;
            let yaw = rand.next() * PI * 2.0;
            let px = x - 0.5 + rand.next();
            let pz = z - 0.5 + rand.next();
            if rand.next() >= 0.1 || self.roads.on_link(px, pz, 0.0) {
                continue;
            }
            flowers.push(placed(
                scale,
                scale,
                scale,
                yaw,
                px,
                self.height_at(x, z),
                pz,
            ));
            flower_tiles.push(-1);
        }
        // Where they gather, patches of one kind of small flower (draws of their own).
        let mut patch_rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x5d21f));
        let mut patches: Vec<(Vec<Matrix>, Vec<i32>)> = vec![(Vec::new(), Vec::new()); 3];
        let paved_near = super::unlawned(world, true);
        let clear_of_paving = |x: usize, z: usize| -> bool {
            for dz in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx >= 0
                        && nx < wu as i64
                        && nz >= 0
                        && nz < du as i64
                        && paved_near[nz as usize * wu + nx as usize] != 0
                    {
                        return false;
                    }
                }
            }
            true
        };
        let mown = mown_tiles(world, wu, du);
        // (None on a lighter lawn, Low's.)
        let rows = if self.growth.lawn_density >= 1.0 {
            du
        } else {
            0
        };
        for z in 0..rows {
            for x in 0..wu {
                let i = z * wu + x;
                if paved[i] != 0 || mown[i] == 0 || !clear_of_paving(x, z) {
                    continue;
                }
                let (xf, zf) = (x as f64, z as f64);
                let drift = smoothstep(
                    fp.from,
                    fp.full,
                    value_noise(xf / fd.span, zf / fd.span, self.seed + 421.0, 0.0),
                );
                if drift <= 0.0
                    || (self.zones().is_some()
                        && self.water_edge(xf + 0.5, zf + 0.5) > -self.beach * 0.6)
                {
                    continue;
                }
                let which =
                    value_noise(xf / fp.kind_span, zf / fp.kind_span, self.seed + 433.0, 0.0);
                let into = &mut patches[if which < fp.split[0] {
                    0
                } else if which < fp.split[1] {
                    1
                } else {
                    2
                }];
                let n = (drift * fp.dense + patch_rand.next()).floor() as usize;
                for _ in 0..n {
                    let s = 0.85 + patch_rand.next() * 0.5;
                    into.0.push(scatter(xf, zf, &mut patch_rand, s));
                    into.1.push(i as i32);
                }
            }
        }
        let d = self.growth.lawn_density;
        let cell = self.built.is_some().then_some(BIG_FLOWERS_CELL);
        let patch_cell = cell.unwrap_or(fp.cell);
        let mut out = vec![LawnPlacement {
            key: "model.flowers".into(),
            matrices: thin(flowers, d),
            tiles: thin(flower_tiles, d),
            cell,
            clear: false,
        }];
        for (k, (m, t)) in patches.into_iter().enumerate() {
            if m.is_empty() {
                continue;
            }
            out.push(LawnPlacement {
                key: fp.kinds[k].clone(),
                matrices: thin(m, d),
                tiles: thin(t, d),
                cell: Some(patch_cell),
                clear: true,
            });
        }
        out
    }

    /// A height field's lawn flowers grown again where a box (m) reaches (all: None), square by square from each one's
    /// own streams, standing on the land: all of them as placed, and which models' changed.
    pub fn lawns_again(
        &mut self,
        world: &WorldStructure,
        bx: Option<[f64; 4]>,
    ) -> (Vec<LawnPlacement>, HashSet<String>) {
        let (_, _, n) = self.block_grid();
        let mut blocks = self
            .flower_blocks
            .take()
            .unwrap_or_else(|| vec![None; n * n]);
        let changed = self.painter().lawn_blocks(world, &mut blocks, bx);
        let fp = &*FLOWER_PATCHES;
        let mut all: Vec<(String, Vec<Matrix>, Vec<i32>)> =
            std::iter::once("model.flowers".to_string())
                .chain(fp.kinds.iter().cloned())
                .map(|k| (k, Vec::new(), Vec::new()))
                .collect();
        for block in blocks.iter().flatten() {
            for (key, m, t) in block {
                let into = all
                    .iter_mut()
                    .find(|(k, _, _)| k == key)
                    .expect("a flower kind");
                into.1.extend_from_slice(m);
                into.2.extend_from_slice(t);
            }
        }
        self.flower_blocks = Some(blocks);
        let cell = if self.built.is_some() {
            BIG_FLOWERS_CELL
        } else {
            fp.cell
        };
        let lawns = all
            .into_iter()
            .filter(|(_, m, _)| !m.is_empty())
            .map(|(key, matrices, tiles)| LawnPlacement {
                clear: key != "model.flowers",
                key,
                matrices,
                tiles,
                cell: Some(cell),
            })
            .collect();
        (lawns, changed)
    }
}

/// The tiles of the plots' mown lawns.
fn mown_tiles(world: &WorldStructure, wu: usize, du: usize) -> Vec<u8> {
    let mut mown = vec![0u8; wu * du];
    for p in &world.plots {
        let mut z = p.z.max(0.0);
        while z < (du as f64).min(p.z + p.d) {
            let (a, b) = (
                z as usize * wu + p.x.max(0.0) as usize,
                z as usize * wu + (wu as f64).min(p.x + p.w) as usize,
            );
            if a < b {
                mown[a..b].fill(1);
            }
            z += 1.0;
        }
    }
    mown
}

/// A lighter lawn keeps every so many of them, the same ones each time.
fn thin<T>(list: Vec<T>, d: f64) -> Vec<T> {
    if d >= 1.0 {
        return list;
    }
    list.into_iter()
        .enumerate()
        .filter(|(k, _)| ((*k as f64 + 1.0) * d).floor() > (*k as f64 * d).floor())
        .map(|(_, v)| v)
        .collect()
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

/// The layout as it paints the terrain and grows its plants, with the farmland's patchwork (see the file's comment).
pub struct Painter<'l, 'w> {
    l: &'l LandscapeLayout<'w>,
    pw: Option<Patchwork<'l>>,
}

/// A big world's farmland for the ground's colour maps: the box its fields reach (m), its key (which fields are farmed
/// and where they are cut, hashed), and how to paint them (`paint`).
pub struct Farmland<'p> {
    pub bx: [f64; 4],
    pub key: String,
    pw: &'p Patchwork<'p>,
}

impl Farmland<'_> {
    /// The fields painted onto a canvas in world metres (`paint_fields`).
    pub fn paint<G: FieldPainter>(&self, g: &mut G) {
        paint_fields(g, self.pw, &self.bx);
    }
}

impl<'l, 'w> Painter<'l, 'w> {
    /// The layout painted.
    pub fn layout(&self) -> &'l LandscapeLayout<'w> {
        self.l
    }

    /// The same layout painted with no farmland at all (the tests' "bare" land).
    pub fn without_fields(&self) -> Painter<'l, 'w> {
        Painter {
            l: self.l,
            pw: None,
        }
    }

    /// The farmland's patchwork (None: no farmland).
    pub fn patchwork(&self) -> Option<&Patchwork<'l>> {
        self.pw.as_ref()
    }

    /// Where (x, z) is in the farmland's patchwork; None: no farmland.
    pub fn field_point(&self, x: f64, z: f64) -> Option<FieldPoint> {
        self.pw.as_ref().map(|pw| pw.at(x, z))
    }

    /// The terrain's heights and colours: each vertex of `positions` (x, y, z; in place) lifted to the land, and its
    /// colour (RGBA, sRGB) into `colors`, in alpha how much of it is lawn.
    pub fn shade_terrain(&self, positions: &mut [f32], colors: &mut [f32]) {
        let mut tmp = RGB::default();
        for (p, c) in positions
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(colors.as_chunks_mut::<4>().0.iter_mut())
        {
            let (x, z) = (f64::from(p[0]), f64::from(p[2]));
            let h = self.l.terrain_at(x, z);
            p[1] = h as f32;
            let lawn = self.terrain_colour(x, z, h, &mut tmp);
            c[0] = tmp.r as f32;
            c[1] = tmp.g as f32;
            c[2] = tmp.b as f32;
            c[3] = lawn as f32;
        }
    }

    /// The terrain's colour at (x, z), `h` high, into `out` (sRGB; it multiplies the grass detail texture), and how
    /// much of it is lawn, 0..1.
    pub fn terrain_colour(&self, x: f64, z: f64, h: f64, out: &mut RGB) -> f64 {
        let l = self.l;
        let p = &l.palette;
        let seed = l.seed;
        let road = l.roads.near(x, z);
        let mut lawn = 1.0;
        let patch = fbm(x * 0.06, z * 0.06, seed + 99.0, 3, 0.0);
        let fine = fbm(x * 0.21, z * 0.21, seed + 31.0, 2, 0.0);
        lerp(p.lush, p.grass, smoothstep(0.3, 0.55, fine), out);
        lerp(*out, p.meadow, smoothstep(0.5, 0.75, patch), out);
        lerp(*out, p.hill, smoothstep(1.0, 10.0, h), out);
        // A big world's meadows paler and flowery, its woods' floor the hills' deeper green.
        if let Some(zones) = l.zones() {
            lerp(
                *out,
                p.meadow,
                zones.share(ZoneKind::Meadow, x, z, 8.0) * 0.75,
                out,
            );
            lerp(
                *out,
                p.hill,
                zones.share(ZoneKind::Woods, x, z, 10.0) * 0.6,
                out,
            );
        }
        // Worn, earthy patches: sparse, and more common on the flat ground near the town.
        let bare = smoothstep(
            0.66,
            0.8,
            fbm(x * 0.09 + 13.0, z * 0.09 - 7.0, seed + 5.0, 3, 0.0),
        ) * (1.0 - smoothstep(2.0, 8.0, h));
        lerp(*out, p.dirt, bare * 0.85, out);
        lawn *= 1.0 - bare;
        // Farmland: each field its crop's colour as seen from afar, only well inside a field.
        if let Some(field) = self.field_point(x, z) {
            let clear = smoothstep(FIELD_CLEAR, FIELD_CLEAR + 2.0, l.distance_to_town(x, z))
                * road.map_or(1.0, |r| {
                    smoothstep(
                        r.width / 2.0 + FIELD_CLEAR + 1.0,
                        r.width / 2.0 + FIELD_CLEAR + 3.0,
                        r.dist,
                    )
                });
            let crop = if field.farmed {
                p.crops[crop_index(field.crop)]
            } else {
                None
            };
            if let Some(crop) = crop {
                lerp(
                    *out,
                    crop,
                    smoothstep(MARGIN + 2.0, MARGIN + 4.0, field.edge) * 0.95 * clear,
                    out,
                );
                lawn *= 1.0 - smoothstep(MARGIN - 0.5, MARGIN + 0.5, field.edge) * clear;
            }
            // No lawn in a hedge, its ground the hedge's shade.
            let hedge =
                (1.0 - smoothstep(HEDGE_WIDTH / 2.0, HEDGE_WIDTH / 2.0 + 2.0, field.hedge)) * clear;
            lerp(*out, p.hedge, hedge * 0.5, out);
            lawn *= 1.0 - hedge;
        }
        // Mountains: bare rock above the trees and on steep faces, snow on the tops.
        let top = l.peaks();
        if top != 0.0 {
            let steep = libm::hypot(l.height_at(x + 1.5, z) - h, l.height_at(x, z + 1.5) - h) / 1.5;
            let line = l.tree_top();
            lerp(
                *out,
                p.alpine,
                smoothstep(line * 0.8, line * 1.25, h + fine * 6.0) * 0.8,
                out,
            );
            let [rock, snow] = if l.relief.is_some() {
                RELIEF_ROCK_SNOW
            } else {
                ROCK_SNOW
            };
            let rocky = smoothstep(top * rock[0], top * rock[1], h + fine * 12.0)
                .max(smoothstep(0.7, 1.2, steep) * smoothstep(8.0, 18.0, h))
                * 0.92;
            lerp(*out, p.rock, rocky, out);
            let snowy = smoothstep(top * snow[0], top * snow[1], h + patch * 20.0)
                * (1.0 - smoothstep(1.5, 2.6, steep) * 0.5);
            lerp(*out, p.snow, snowy, out);
            lawn *= (1.0 - rocky) * (1.0 - snowy);
        }
        // A worn verge of dirt and gravel along the roads (no grass on them, nor leaning over their edge).
        if let Some(road) = road {
            let verge = 1.0 - smoothstep(road.width / 2.0, road.width / 2.0 + 2.2, road.dist);
            lerp(*out, p.dirt, 0.45 * verge, out);
            lawn *= 1.0 - verge;
            if road.dist < road.width / 2.0 + LAWN_CLEAR {
                lawn = 0.0;
            }
        }
        // The side roads joining the streets' ends, flat on the apron.
        if l.roads.on_link(x, z, LAWN_CLEAR) {
            lawn = 0.0;
        }
        // Sand along the water, darker where it is wet.
        let e = l.water_edge(x, z);
        let beach = l.beach;
        if e > -beach {
            let sandy = smoothstep(-beach, -beach * 0.45, e);
            lerp(*out, if e > -1.5 { p.wet_sand } else { p.sand }, sandy, out);
            lawn *= 1.0 - sandy;
        }
        lawn
    }

    /// A big world's farmland for the ground's colour maps (see `Farmland`). None: no farmland.
    pub fn farmland(&self) -> Option<Farmland<'_>> {
        let zones = self.l.zones()?;
        if !zones.has(ZoneKind::Fields) {
            return None;
        }
        let pw = self.pw.as_ref()?;
        let bx = zones.extent(ZoneKind::Fields)?;
        // (A field farmed reaches past the zones' edge by up to half of it.)
        let pad = pw.grid.size * 1.2;
        let reach = [bx[0] - pad, bx[1] - pad, bx[2] + pad, bx[3] + pad];
        let fields = pw.fields(&reach);
        let mut h: i32 = 0x811c9dc5u32 as i32;
        for f in &fields {
            let cut = pw.cut(f).map_or(0, |c| c.key);
            h = js::imul(
                js::imul(
                    js::imul(h ^ f.row as i32, 16_777_619) ^ f.col as i32,
                    16_777_619,
                ) ^ cut as i32,
                16_777_619,
            );
        }
        Some(Farmland {
            bx: reach,
            key: format!("{}:{}", fields.len(), h as u32),
            pw,
        })
    }

    /// The farmland's hedgerows and hay in a box (m), into `near` or `far` as the woods'.
    fn farm_plants(
        &self,
        bx: [f64; 4],
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        let Some(pw) = &self.pw else { return };
        let l = self.l;
        let seed = l.seed;
        let in_box = |x: f64, z: f64| x >= bx[0] && x < bx[2] && z >= bx[1] && z < bx[3];
        let clear = |x: f64, z: f64| {
            if l.distance_to_town(x, z) < APRON {
                return false;
            }
            if l.watered() && l.water_edge(x, z) > -l.beach * 0.8 {
                return false;
            }
            l.roads
                .near(x, z)
                .is_none_or(|r| r.dist >= r.width / 2.0 + 2.5)
        };
        let mut put = |kind: &str, x: f64, z: f64, scale: f64, up: f64, yaw: f64| {
            put_plant(
                kind,
                x,
                l.height_at(x, z) - 0.05,
                z,
                scale,
                up,
                yaw,
                l.built.is_none() && l.distance_to_town(x, z) < SHADOW_RANGE,
                near,
                far,
                plants,
            )
        };
        for e in pw.edges(&bx) {
            if !e.hedge {
                continue;
            }
            let len = libm::hypot(e.b[0] - e.a[0], e.b[1] - e.a[1]);
            if e.contour {
                let key = js::round(e.a[0] * 4.0) * 7919.0 + js::round(e.a[1] * 4.0);
                let h = hash(
                    key,
                    js::round(e.b[0] * 4.0) + js::round(e.b[1] * 4.0) * 131.0,
                    seed + 721.0,
                );
                if h * HEDGE_STEP >= len {
                    continue;
                }
                let [x, z] = pw.xz((e.a[0] + e.b[0]) / 2.0, (e.a[1] + e.b[1]) / 2.0);
                if !in_box(x, z) || !clear(x, z) {
                    continue;
                }
                let s = 1.55 + 0.5 * hash(key, 3.0, seed + 715.0);
                if hash(key, 5.0, seed + 709.0) < (0.55 * HEDGE_STEP) / HEDGE_TREE_EVERY {
                    put(
                        if h < 0.25 {
                            "model.tree.maple"
                        } else {
                            "model.tree"
                        },
                        x,
                        z,
                        0.85 + 0.4 * h,
                        0.9 + 0.3 * h,
                        h * PI * 2.0,
                    );
                } else {
                    put(
                        if h < 0.9 {
                            "model.bush"
                        } else {
                            "model.bush.small"
                        },
                        x,
                        z,
                        s,
                        s * (0.8 + 0.25 * h),
                        h * PI * 2.0,
                    );
                }
                continue;
            }
            let n = 1f64.max(js::round(len / HEDGE_STEP));
            let key = js::round(e.a[0] * 2.0) * 7919.0 + js::round(e.b[0] * 2.0);
            let lane = js::round(e.a[1] * 2.0) + js::round(e.b[1] * 2.0) * 131.0;
            // A tree in the hedge every `HEDGE_TREE_EVERY` m or so, not at every one.
            let mut tree_at: HashSet<i64> = HashSet::new();
            let mut k = 0.0;
            while (k + 0.5) * HEDGE_TREE_EVERY < len {
                if hash(key + k, lane, seed + 709.0) < 0.55 {
                    tree_at.insert(
                        (n - 1.0).min(
                            (((k + 0.2 + 0.6 * hash(k, key, seed + 711.0)) * HEDGE_TREE_EVERY)
                                / (len / n))
                                .floor(),
                        ) as i64,
                    );
                }
                k += 1.0;
            }
            let mut i = 0.0;
            while i < n {
                let h = hash(key + i * 3.0, lane, seed + 703.0);
                let t = (i + 0.5 + (h - 0.5) * 0.4) / n;
                let off = (hash(i, key + lane, seed + 705.0) - 0.5) * 0.6;
                let (ux, uz) = ((e.b[0] - e.a[0]) / len, (e.b[1] - e.a[1]) / len);
                let [x, z] = pw.xz(
                    e.a[0] + (e.b[0] - e.a[0]) * t - uz * off,
                    e.a[1] + (e.b[1] - e.a[1]) * t + ux * off,
                );
                if in_box(x, z) && clear(x, z) {
                    let yaw = h * PI * 2.0;
                    if tree_at.contains(&(i as i64)) {
                        let s = 0.85 + 0.4 * hash(i, key, seed + 713.0);
                        put(
                            if h < 0.5 {
                                "model.tree"
                            } else if h < 0.85 {
                                "model.tree.maple"
                            } else {
                                "model.tree.birch"
                            },
                            x,
                            z,
                            s,
                            s * (0.95 + 0.15 * h),
                            yaw,
                        );
                    } else {
                        let s = 1.55 + 0.5 * hash(i, key, seed + 715.0);
                        put(
                            if h < 0.9 {
                                "model.bush"
                            } else {
                                "model.bush.small"
                            },
                            x,
                            z,
                            s,
                            s * (0.8 + 0.25 * h),
                            yaw,
                        );
                    }
                }
                i += 1.0;
            }
        }
        for f in pw.fields(&bx) {
            if f.crop != Crop::Stubble {
                continue;
            }
            for [u, v, turn] in pw.bales(&f) {
                let [x, z] = pw.xz(u, v);
                if in_box(x, z) && clear(x, z) {
                    put("model.farm.hayBale", x, z, 1.0, 1.0, pw.grid.angle + turn);
                }
            }
        }
    }

    /// Whether a tree, bush or rock of the woods grows at (x, z) and which, by the draws of `rand` (always in the same
    /// order), into `near` or `far` (and `plants`, those near the town). `thin`: the share of the roll kept.
    fn plant(
        &self,
        x: f64,
        z: f64,
        rand: &mut Mulberry32,
        rules: &WoodsRules,
        thin: f64,
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        let l = self.l;
        let WoodsRules {
            beach,
            treeline,
            scatter,
            bush_to,
            small_to,
            top,
        } = *rules;
        let dist = l.distance_to_town(x, z);
        let ll = &l.land;
        if dist < APRON + ll.treeline {
            return;
        }
        let forest = fbm(x * 0.025, z * 0.025, l.seed + 7.0, 3, 0.0);
        let mut density =
            smoothstep(0.42 - ll.forest, 0.62 - ll.forest, forest) * 0.85 + 0.06 + ll.forest * 0.25
                - if dist < 14.0 { 0.05 } else { 0.0 };
        if let Some(zones) = l.zones() {
            if zones.edge(ZoneKind::Orchard, x, z) > -3.0 {
                return;
            }
            let wood = zones.share(ZoneKind::Woods, x, z, 8.0);
            density = wood * (0.6 + 0.3 * smoothstep(0.3, 0.6, forest))
                + (1.0 - wood) * (0.12 + 0.08 * smoothstep(0.42, 0.7, forest)) * scatter;
            density *= 1.0 - 0.6 * zones.share(ZoneKind::Meadow, x, z, 6.0);
        }
        if let Some(field) = self.field_point(x, z) {
            if field.hedge < HEDGE_WIDTH {
                return;
            }
            if field.farmed {
                if field.crop != Crop::Pasture {
                    return;
                }
                density *= 0.15;
            }
        }
        if l.watered() && l.water_edge(x, z) > -beach * 0.8 {
            return;
        }
        if top != 0.0 && l.height_at(x, z) > treeline + forest * 10.0 {
            return;
        }
        if let Some(road) = l.roads.near(x, z) {
            if road.dist < road.width / 2.0 + 2.5 {
                return;
            }
        }
        if l.ring > RING && dist > RING && rand.next() < 0.45 {
            return;
        }
        if rand.next() > density * thin {
            return;
        }
        let grove = fbm(x * 0.06 + 40.0, z * 0.06 - 15.0, l.seed + 3.0, 2, 0.0);
        let roll = rand.next();
        let kind = if roll < 0.08 {
            "model.rock"
        } else if roll < bush_to {
            "model.bush"
        } else if roll < small_to {
            "model.bush.small"
        } else if (forest > 0.56 && rand.next() < 1f64.min((0.62 * ll.conifers) / 0.5))
            || (ll.conifers > 0.5 && rand.next() < (ll.conifers - 0.5) * 1.6)
        {
            if rand.next() < 0.4 {
                "model.spruce"
            } else {
                "model.pine"
            }
        } else if grove > 0.55 - 0f64.max(ll.birches - 0.5) * 0.3
            && rand.next() < 1f64.min((0.7 * ll.birches) / 0.5)
        {
            "model.tree.birch"
        } else if rand.next() < 0.35 {
            "model.tree.maple"
        } else {
            "model.tree"
        };
        let tree = kind.starts_with("model.tree") || kind == "model.pine" || kind == "model.spruce";
        let scale = if kind == "model.rock" {
            0.6 + rand.next() * 0.7
        } else if tree {
            0.75 + rand.next() * 0.6
        } else {
            0.8 + rand.next() * 0.6
        };
        let up = scale * (0.9 + rand.next() * 0.25);
        let yaw = rand.next() * PI * 2.0;
        put_plant(
            kind,
            x,
            l.height_at(x, z) - 0.05,
            z,
            scale,
            up,
            yaw,
            l.built.is_none() && dist < SHADOW_RANGE && kind != "model.rock",
            near,
            far,
            plants,
        );
    }

    /// A big world's orchards into `far`: fruit trees in rows across each, by the draws of `draw`.
    fn plant_orchards(&self, draw: &mut Mulberry32, far: &mut Placements) {
        let l = self.l;
        if l.zones().is_none() {
            return;
        }
        for zone in &l.orchards {
            let (mut x0o, mut x1o, mut z0o, mut z1o) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for p in &zone.poly {
                x0o = x0o.min(p[0]);
                x1o = x1o.max(p[0]);
                z0o = z0o.min(p[1]);
                z1o = z1o.max(p[1]);
            }
            let along = x1o - x0o >= z1o - z0o;
            let (len, across) = if along {
                (x1o - x0o, z1o - z0o)
            } else {
                (z1o - z0o, x1o - x0o)
            };
            let rows = 1f64.max(((across - 2.0) / ORCHARD_ROWS).floor());
            let per = 1f64.max(((len - 2.0) / ORCHARD_STEP).floor());
            let mut r = 0.0;
            while r < rows {
                let mut k = 0.0;
                while k < per {
                    let u = (len - (per - 1.0) * ORCHARD_STEP) / 2.0
                        + k * ORCHARD_STEP
                        + (draw.next() - 0.5) * 0.6;
                    let v = (across - (rows - 1.0) * ORCHARD_ROWS) / 2.0
                        + r * ORCHARD_ROWS
                        + (draw.next() - 0.5) * 0.6;
                    let (x, z) = if along {
                        (x0o + u, z0o + v)
                    } else {
                        (x0o + v, z0o + u)
                    };
                    let scale = 0.85 + draw.next() * 0.3;
                    let sy = scale * (0.95 + draw.next() * 0.1);
                    let yaw = draw.next() * PI * 2.0;
                    far.entry("model.tree.fruit".into())
                        .or_default()
                        .push(placed(
                            scale,
                            sy,
                            scale,
                            yaw,
                            x,
                            l.height_at(x, z) - 0.05,
                            z,
                        ));
                    k += 1.0;
                }
                r += 1.0;
            }
        }
    }

    /// Grows the woods of the squares a box (m) reaches again (all: None) from each square's own stream. Says which
    /// models' trees changed.
    fn woods_blocks(
        &self,
        blocks: &mut [Option<WoodBlock>],
        bx: Option<[f64; 4]>,
    ) -> HashSet<String> {
        let l = self.l;
        let (bx0, bz0, n) = l.block_grid();
        let rules = l.woods_rules();
        let spacing = LAND_BLOCK / BLOCK_GRID as f64;
        let thin = libm::pow(spacing / 4.2, 2.0);
        let mut changed = HashSet::new();
        let size = l.w.max(l.d) + l.ring * 2.0;
        let (x0, z0) = (l.w / 2.0 - size / 2.0, l.d / 2.0 - size / 2.0);
        for b in l.blocks_in(bx) {
            let (bxi, bzi) = (bx0 + (b % n) as f64, bz0 + (b / n) as f64);
            let mut rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x5eed)) * 4294967296.0).floor(),
            );
            let mut block = WoodBlock::default();
            for gz in 0..BLOCK_GRID {
                for gx in 0..BLOCK_GRID {
                    let x = bxi * LAND_BLOCK + (gx as f64 + rand.next()) * spacing;
                    let z = bzi * LAND_BLOCK + (gz as f64 + rand.next()) * spacing;
                    if x < x0 || z < z0 || x >= x0 + size || z >= z0 + size {
                        continue;
                    }
                    self.plant(
                        x,
                        z,
                        &mut rand,
                        &rules,
                        thin,
                        &mut block.near,
                        &mut block.far,
                        &mut block.plants,
                    );
                }
            }
            self.farm_plants(
                [
                    x0.max(bxi * LAND_BLOCK),
                    z0.max(bzi * LAND_BLOCK),
                    (x0 + size).min((bxi + 1.0) * LAND_BLOCK),
                    (z0 + size).min((bzi + 1.0) * LAND_BLOCK),
                ],
                &mut block.near,
                &mut block.far,
                &mut block.plants,
            );
            if let Some(old) = &blocks[b] {
                changed.extend(old.near.keys().cloned());
                changed.extend(old.far.keys().cloned());
            }
            changed.extend(block.near.keys().cloned());
            changed.extend(block.far.keys().cloned());
            blocks[b] = Some(block);
        }
        changed
    }

    /// The squares' woods gathered into `near` and `far` (square by square, in order), and those near the town.
    fn gather_woods(
        &self,
        blocks: &[Option<WoodBlock>],
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        for block in blocks.iter().flatten() {
            for (from, into) in [(&block.near, &mut *near), (&block.far, &mut *far)] {
                for (key, list) in from {
                    into.entry(key.clone()).or_default().extend_from_slice(list);
                }
            }
            plants.extend_from_slice(&block.plants);
        }
    }

    /// A height field's lawn flowers of the squares a box reaches grown again into `blocks`; which models' changed.
    fn lawn_blocks(
        &self,
        world: &WorldStructure,
        blocks: &mut [Option<FlowerBlock>],
        bx: Option<[f64; 4]>,
    ) -> HashSet<String> {
        let l = self.l;
        let fd = &*FLOWER_DRIFTS;
        let fp = &*FLOWER_PATCHES;
        let (bx0, bz0, n) = l.block_grid();
        let (ww, dd) = (world.width, ground_depth(world));
        let (wu, du) = (ww as usize, dd as usize);
        let paved = super::unlawned(world, false);
        let paved_near = super::unlawned(world, true);
        let mown = mown_tiles(world, wu, du);
        let clear_of_paving = |x: usize, z: usize| -> bool {
            for dz in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx >= 0
                        && nx < wu as i64
                        && nz >= 0
                        && nz < du as i64
                        && paved_near[nz as usize * wu + nx as usize] != 0
                    {
                        return false;
                    }
                }
            }
            true
        };
        let wet = |x: f64, z: f64| l.watered() && l.water_edge(x, z) > -l.beach * 0.6;
        // (Round the town as one stream's 5000 tries over the town and its apron, as many a square.)
        let (ax0, az0, ax1, az1) = (
            -APRON - 30.0,
            -APRON - 30.0,
            ww + APRON + 30.0,
            dd + APRON + 30.0,
        );
        let tries =
            js::round((5000.0 * LAND_BLOCK * LAND_BLOCK) / ((ax1 - ax0) * (az1 - az0)) * 10.0)
                / 10.0;
        let d = l.growth.lawn_density;
        let mut changed = HashSet::new();
        let standing = |x: f64, z: f64, r: &mut Mulberry32, scale: f64| -> Matrix {
            let yaw = r.next() * PI * 2.0;
            let (px, pz) = (x + r.next(), z + r.next());
            placed(scale, scale, scale, yaw, px, l.height_at(px, pz), pz)
        };
        for b in l.blocks_in(bx) {
            let (bxi, bzi) = (bx0 + (b % n) as f64, bz0 + (b / n) as f64);
            let mut rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x1a3d)) * 4294967296.0).floor(),
            );
            let mut patch_rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x5d21f)) * 4294967296.0).floor(),
            );
            let mut out: FlowerBlock = Vec::new();
            let put = |out: &mut FlowerBlock, key: &str, m: Matrix, tile: i32| match out
                .iter_mut()
                .find(|(k, _, _)| k == key)
            {
                Some((_, ms, ts)) => {
                    ms.push(m);
                    ts.push(tile);
                }
                None => out.push((key.to_string(), vec![m], vec![tile])),
            };
            let (tx0, tz0) = (0f64.max(bxi * LAND_BLOCK), 0f64.max(bzi * LAND_BLOCK));
            let (tx1, tz1) = (
                ww.min((bxi + 1.0) * LAND_BLOCK),
                dd.min((bzi + 1.0) * LAND_BLOCK),
            );
            let mut z = tz0;
            while z < tz1 {
                let mut x = tx0;
                while x < tx1 {
                    let i = (z * ww + x) as usize;
                    if paved[i] == 0 {
                        let drift = smoothstep(
                            fd.from,
                            fd.full,
                            value_noise(x / fd.span, z / fd.span, l.seed + 421.0, 0.0),
                        );
                        if rand.next() < fd.single + fd.dense * drift && !wet(x + 0.5, z + 0.5) {
                            let s = 0.8 + rand.next() * 0.5;
                            let m = standing(x, z, &mut rand, s);
                            put(&mut out, "model.flowers", m, i as i32);
                        }
                        if !(d < 1.0 || mown[i] == 0 || !clear_of_paving(x as usize, z as usize)) {
                            let many = smoothstep(
                                fp.from,
                                fp.full,
                                value_noise(x / fd.span, z / fd.span, l.seed + 421.0, 0.0),
                            );
                            if !(many <= 0.0 || wet(x + 0.5, z + 0.5)) {
                                let which = value_noise(
                                    x / fp.kind_span,
                                    z / fp.kind_span,
                                    l.seed + 433.0,
                                    0.0,
                                );
                                let kind = &fp.kinds[if which < fp.split[0] {
                                    0
                                } else if which < fp.split[1] {
                                    1
                                } else {
                                    2
                                }];
                                let copies = (many * fp.dense + patch_rand.next()).floor() as usize;
                                for _ in 0..copies {
                                    let s = 0.85 + patch_rand.next() * 0.5;
                                    let m = standing(x, z, &mut patch_rand, s);
                                    put(&mut out, kind, m, i as i32);
                                }
                            }
                        }
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            // Lawn detail round the town too, thinning out with distance.
            let count = tries.floor() as usize + usize::from(rand.next() < tries % 1.0);
            for _ in 0..count {
                let x = bxi * LAND_BLOCK + rand.next() * LAND_BLOCK;
                let z = bzi * LAND_BLOCK + rand.next() * LAND_BLOCK;
                if x < ax0 || z < az0 || x >= ax1 || z >= az1 {
                    continue;
                }
                let dist = l.distance_to_town(x, z);
                if dist == 0.0 || rand.next() < dist / 40.0 || wet(x, z) {
                    continue;
                }
                if let Some(road) = l.roads.near(x, z) {
                    if road.dist < road.width / 2.0 + 0.3 {
                        continue;
                    }
                }
                if rand.next() >= 0.1 {
                    continue;
                }
                let s = 0.8 + rand.next() * 0.7;
                let m = standing(x - 0.5, z - 0.5, &mut rand, s);
                if l.roads.on_link(f64::from(m[12]), f64::from(m[14]), 0.0) {
                    continue;
                }
                put(&mut out, "model.flowers", m, -1);
            }
            for at in out.iter_mut() {
                at.1 = thin(std::mem::take(&mut at.1), d);
                at.2 = thin(std::mem::take(&mut at.2), d);
            }
            for (key, _, _) in blocks[b].iter().flatten().chain(out.iter()) {
                changed.insert(key.clone());
            }
            blocks[b] = Some(out);
        }
        changed
    }
}

#[cfg(test)]
mod built_tests {
    use super::{BUILT_CELL, BuiltField};

    #[test]
    fn a_built_field_says_the_box_where_its_distances_changed_within_reach_and_past_the_edge_there()
    {
        let field = |dist: Vec<f32>| BuiltField { gw: 4, gd: 3, dist };
        let was = field(vec![50.0; 12]);
        // Nothing changed; a change only past the reach: an empty box.
        assert!(
            field(vec![50.0; 12])
                .changed_from(&was, 40.0)
                .is_some_and(|b| b[0] > b[2])
        );
        // Inside: cell (1, 1), a cell round it.
        let mut d = vec![50.0; 12];
        d[4 + 1] = 10.0;
        assert_eq!(
            field(d).changed_from(&was, 60.0),
            Some([0.0, 0.0, 3.0 * BUILT_CELL, 3.0 * BUILT_CELL])
        );
        // On the edge (cell (3, 0)): out past it by the reach.
        let mut d = vec![50.0; 12];
        d[3] = 10.0;
        let b = field(d).changed_from(&was, 60.0).expect("a box");
        assert_eq!(
            b,
            [
                2.0 * BUILT_CELL,
                -60.0 - BUILT_CELL,
                4.0 * BUILT_CELL + 60.0 + BUILT_CELL,
                2.0 * BUILT_CELL
            ]
        );
        // Another size: can't be told.
        assert_eq!(
            BuiltField {
                gw: 3,
                gd: 4,
                dist: vec![0.0; 12]
            }
            .changed_from(&was, 60.0),
            None
        );
    }
}
