//! A big world, laid out from its `WorldSpec`: a place's land first (`land_draft`), its town laid on it (`lay_on`,
//! `generate_from_spec`); a main town, villages, the motorway, country roads, bridges, lots, the dense pass, parking,
//! outdoor places and trails, zones.
//!
//! The world being laid is `Gen`'s and `Ways`'; what refers to a part of it holds an index (a port by its road and
//! end, a way by its place in its list). The draws keep their order: the goldens pin it.

mod from_spec;
mod land;
mod pieces;
mod sites;
mod village;
mod ways;
pub use from_spec::generate_from_spec;

#[cfg(test)]
mod ported;
#[cfg(test)]
mod preview;
use sites::{Gen, Later};
use village::{
    crossing, facing_pts, linked_region, next_course, rect_gap, unique_name, village_per_piece,
};
#[cfg(test)]
pub(crate) mod tests;
#[cfg(any(test, feature = "test-support"))]
pub mod value;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use client_base::chunks::distance_to_rect;
use client_base::content_index::Content;
use client_base::js;
use client_base::noise::{between, clamp01, fbm, forkable, mulberry32};
use client_base::pmath;
use client_base::protocol_town::{
    AreaKind, CarPark, Hills, ParkingBay, RoadCrossing, RoadEnd, RoadKind, RoadPlan, TownArea,
    TownSize, WaterSide, WorldSize, WorldZone, ZoneKind as WorldZoneKind,
};
use client_base::road_kinds::is_separated;

use crate::bridges::deck_of;
use crate::centre::{Ground, choose_centre, densest_centre};
use crate::country_cells::{CELL, Cells};
use crate::country_router::{COUNTRY_GRADE, CountryRouter, Port, RouterSpec};
use crate::dense::{DenseArea, DenseInput, DensePass, NEAR_CORNER, raise_places, town_places};
use crate::footprints::tiles_of;
use crate::land::{LAND_CELL, Land, height_at as land_height_at};
use crate::land_edit::{BuiltLand, deck_tiles, land_zones, wet_tiles};
use crate::land_follow::GENTLE_TILT;
use crate::land_masks::{outlines, rasterize, rle};
use crate::land_pieces::{Bounds, DryPieces, bridge_sites, dry_pieces};
use crate::motorway::{
    Area, MotorwayRoute, MotorwaySite, clear_of_motorway, route_motorway, with_villages,
};
use crate::oneway::one_way_pairs;
use crate::open_draft::{Centre, CentreOutline, LandPlan, OpenWorldDraft};
use crate::parking::{
    Also, CarParkLaid, Drives, LOOSE_BEND, PARK_BEND, ParkAs, beside_place, by_square,
    clear_of_drives, drive_lines, park_along, verge_parking,
};
use crate::place_lots::{PlaceWhat, place_of_template};
use crate::places::area_size;
use crate::roads::{
    Pt, RoadIndex, centroid, crop_roads, dist, evenly, inside, keep_of, lengths, point_at,
    raster_roads, round2, straight_around,
};
use crate::town::{
    At, BIG_COURTS, LotPlacer, footprint_in, frontage_of, reaches_road, wanted_lots,
};
use crate::town_types::{
    Diagnostics, Dropped, Frontage, LotSize, NeighbourhoodDraft, PlotSlot, PublicKind, Rect,
    SlotKind, Templates, Unplaced, VillagesLeft, WorldInfo, bounds_of, plot_rect,
};
use crate::world::{
    WaterKind, WildBoxes, WorldSpec, WorldStep, avenue_name, place_of, spec_of, street_names,
    world_name, world_tagline,
};
use crate::world_options::PartialWorldOptions;

pub use crate::bridges::{BRIDGE_IN, BRIDGE_SPAN, DECK_PAST};
pub use land::{River, cells8, island_sea, plan_land};
pub use pieces::{
    AreaPlan, FARM_SHOP_REACH, Hamlet, HamletSite, Laying, Region, Spot, along_country_roads,
    area_centre, corners_of, corners_with, farm_shops, hamlet_fits, hamlet_lots, hamlet_of,
    join_up, meets_of, name_lots, named_lots, paraded, place_reaches, put_area, put_hamlet,
    put_place, rect, settle_roads, site_for, terrace_rows, trail_to,
};

use land::{
    DryLand, LAKE_WORLD, MASSIF_FLAT, MASSIF_NEAR, MASSIF_RISE, RIVER, RIVER_FLAT, across,
    add_height, bare_draft, coast_of, heights_of, hill_cut, island_rise, lake_rise, lake_wet,
    mirrored, relief_of, settle_town, shore_at, shore_of, side_of, town_cover, valley_z,
    water_side, woods_noise,
};
use pieces::{boxes_near, straight};
use ways::{Link, Ways};

/// The world's draws, as a JS `() => number`.
pub type Rand<'a> = dyn FnMut() -> f64 + 'a;

/// Areas this far apart at least (their middles, m), and as far as this from the one they join; best this far from the nearest.
pub const AREA_APART: f64 = 170.0;
const AREA_REACH: f64 = 440.0;
const AREA_AIM: f64 = 230.0;
/// No area nearer the world's edge than this (m), nor nearer another's box.
const EDGE: f64 = 50.0;
const BOX_GAP: f64 = 24.0;
/// An area's road out of it ends this far inside the world's edge at least (m).
const PORT_IN: f64 = EDGE / 2.0;
/// Trails' width (m).
pub const TRAIL_WIDTH: f64 = 2.0;
/// Houses with no room in any area go along a country road, as far as this from their own area's box (m).
const SPILL: f64 = 140.0;
/// The main town's terrace rows with no room in it go along the country roads leaving it, as far as this (m).
const TERRACE_SPILL: f64 = 110.0;
/// Land steeper than this is no place for a farmstead or a cottage; in a place's world nor for any lot out along a
/// country road, within `SPILL_LOOK` m of where it goes.
const STEEP: f64 = 0.25;
const PLACE_STEEP: f64 = 0.12;
const SPILL_LOOK: f64 = 12.0;
/// An orchard beside a farmstead: this deep from the lot's side (m), a gap of this from it.
const ORCHARD: f64 = 26.0;
const ORCHARD_GAP: f64 = 3.0;
/// An area's lots keep their middles this far along their road from where it meets another (m), and off where it
/// turns more than `TIGHT_BEND` (radians) over as far.
pub const CORNER: f64 = 18.0;
pub const TIGHT_BEND: f64 = 0.9;
/// A home by a country road stands where it turns less than `BEND_MOST` (radians) over `BEND` m either side.
pub const BEND: f64 = 16.0;
pub const BEND_MOST: f64 = 0.3;
/// Public parking spaces by the verge nearest an area's middle (`parking_for`).
const PARKING_MAIN: f64 = 4.0;
const PARKING_VILLAGE: f64 = 2.0;
const HOMES_PER_SPACE_MAIN: f64 = 25.0;
const HOMES_PER_SPACE_VILLAGE: f64 = 15.0;
/// A main town's car park by its square (bays, fewest and most), and one by each big place's lot.
pub const SQUARE_BAYS: [usize; 2] = [6, 10];
pub const PLACE_BAYS: [usize; 2] = [4, 6];
/// The places a car park is laid beside (their layouts).
pub const BIG_PLACES: [&str; 7] = [
    "school",
    "leisure",
    "medical",
    "hotel",
    "townHall",
    "gardenCentre",
    "church",
];
/// How far out from its heart a main town is built up before its houses go down, of the way to its box's corners.
const INNER: f64 = 0.5;
/// How far past an area's box the country roads into it are built along (m).
const APPROACH: f64 = 180.0;
/// Among a place's mountains, a hamlet's box no higher or lower than the area it joins by more than this share of a
/// country road's climb over the gap between them; and how much a metre of height counts against a site there.
const REACHABLE: f64 = 0.7;
/// What two areas' gentle ground may differ by besides, where their boxes come nearest (m).
const PLANE_SLACK: f64 = 2.0;
/// How many of the motorway's courses a world is laid on at most.
const MOTORWAY_COURSES: usize = 2;
const MOUNTAIN_LOW: f64 = 0.3;
/// A stream of draws of its own for the massif's height.
const MASSIF: i32 = 0x6d617373;
/// A stream of its own for how a place's land looks.
const LOOK: i32 = 0x6c6f6f6b;
/// A place's outdoor places no further than this from their area's box (m).
const SPOT_REACH: f64 = 130.0;
/// A place's lots keep this far from the water (m).
pub const SHORE_GAP: usize = 3;
/// Streams of their own for the named places' lots and for their names.
const PLACES: i32 = 0x706c6163;
const PLACE_NAMES: i32 = 0x6e616d65;
/// A main town's box is put against the shore if the shore is no further than this from its site (m).
const SNAP_REACH: f64 = 260.0;
/// More bridges over a river: this far from each other at least and from the areas' boxes (m).
const BRIDGE_APART: f64 = 220.0;
const BRIDGE_CLEAR: f64 = 30.0;
/// On a shaped land cut into pieces by its water: a bridge between two crosses this much water at most (m), is
/// chosen from the best so many crossings to each piece, and keeps this far (m) from the others.
const PIECE_SPAN: f64 = BRIDGE_SPAN - 2.0 * DECK_PAST - 1.0;
const PIECE_TRIES: usize = 12;
const PIECE_BRIDGES_APART: f64 = 80.0;
/// A causeway's inland end this far from the coast (m).
const CAUSEWAY_IN: f64 = 30.0;
/// The world's edges (north, east, south, west): which way is out over each, and their names.
const EDGE_OUT: [Pt; 4] = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
const EDGE_NAMES: [&str; 4] = ["North", "East", "South", "West"];
/// A T leaves a street where it turns less than this (radians) over 14 m either side.
const T_BEND: f64 = 0.3;
/// How many, in words (the ways out the world wants at least).
const WORDS: [&str; 5] = ["no", "one", "two", "three", "four"];

/// The public parking spaces an area with `homes` homes gets (`main`: the main town).
pub fn parking_for(homes: f64, main: bool) -> f64 {
    if main {
        PARKING_MAIN.max(js::round(homes / HOMES_PER_SPACE_MAIN))
    } else {
        PARKING_VILLAGE.max(js::round(homes / HOMES_PER_SPACE_VILLAGE))
    }
}

/// `(seed ^ k) >>> 0`.
fn xor_seed(seed: f64, k: i32) -> f64 {
    f64::from((js::to_int32(seed) ^ k) as u32)
}

fn range(rand: &mut Rand, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * rand()
}

/// How far `p` is from rectangle `r` (0 inside it).
fn off_rect(r: &Rect, [x, z]: Pt) -> f64 {
    distance_to_rect(x, z, r.x, r.z, r.w, r.d)
}

fn by_num(a: f64, b: f64) -> std::cmp::Ordering {
    // (A JS sort's comparator `a - b`: NaN keeps the order.)
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// A `w` × `d` mask of tiles grown by `by` tiles every way (a square round each).
pub fn grown(mask: &[u8], w: usize, d: usize, by: usize) -> Vec<u8> {
    let by = by as i64;
    let mut across = vec![0u8; mask.len()];
    for z in 0..d {
        let mut last = i64::MIN / 2;
        for x in 0..w {
            if mask[z * w + x] != 0 {
                last = x as i64;
            }
            if x as i64 - last <= by {
                across[z * w + x] = 1;
            }
        }
        let mut next = i64::MAX / 2;
        for x in (0..w).rev() {
            if mask[z * w + x] != 0 {
                next = x as i64;
            }
            if next - x as i64 <= by {
                across[z * w + x] = 1;
            }
        }
    }
    let mut out = vec![0u8; mask.len()];
    for x in 0..w {
        let mut last = i64::MIN / 2;
        for z in 0..d {
            if across[z * w + x] != 0 {
                last = z as i64;
            }
            if z as i64 - last <= by {
                out[z * w + x] = 1;
            }
        }
        let mut next = i64::MAX / 2;
        for z in (0..d).rev() {
            if across[z * w + x] != 0 {
                next = z as i64;
            }
            if next - z as i64 <= by {
                out[z * w + x] = 1;
            }
        }
    }
    out
}

/// How a town is laid on a land (`generate_from_spec`'s `lay`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayOptions {
    pub town_seed: Option<f64>,
    pub site: Option<Pt>,
    pub water_kept: bool,
    pub plan: Option<LandPlan>,
    /// Why the world is laid with no motorway: laid again without it.
    pub no_motorway: Option<String>,
    /// How many of the motorway's courses to pass over.
    pub motorway_skip: Option<usize>,
}

/// `{ ...a, ...b }` of two partial options.
fn merged(a: &PartialWorldOptions, b: &PartialWorldOptions) -> PartialWorldOptions {
    PartialWorldOptions {
        town: b.town.or(a.town),
        villages: b.villages.or(a.villages),
        hills: b.hills.or(a.hills),
        woods: b.woods.or(a.woods),
        size: b.size.or(a.size),
    }
}

/// The spec of `kind` with `options`.
pub fn spec_for(kind: &str, options: &PartialWorldOptions) -> WorldSpec {
    spec_of(place_of(kind), options)
}

/// A place's land, with no town on it (step 1): `kind` with `options` from `seed`.
pub fn land_draft(
    content: &Content,
    kind: &str,
    options: &PartialWorldOptions,
    seed: f64,
) -> NeighbourhoodDraft {
    bare_draft(content, &spec_for(kind, options), seed)
}

/// A town laid on `land` (`land_draft`'s, shaped by the player or not).
pub fn lay_on(
    content: &Content,
    t: &Templates,
    land: &NeighbourhoodDraft,
    options: &PartialWorldOptions,
    lay: &LayOptions,
    name: Option<&str>,
    step: &mut dyn FnMut(WorldStep),
) -> Result<NeighbourhoodDraft, String> {
    let open = land.open.as_ref();
    let Some(field) = open.and_then(|o| o.land.as_ref()) else {
        return Err("The land has no height field to lay a town on.".into());
    };
    let kind = place_of(land.world.as_ref().map_or("country", |w| w.kind.as_str()));
    let plan = open.and_then(|o| o.plan.clone());
    let own: PartialWorldOptions = land
        .world
        .as_ref()
        .and_then(|w| w.options.as_ref())
        .map(PartialWorldOptions::from)
        .unwrap_or_default();
    let mut all = merged(&own, options);
    if let Some(p) = &plan {
        all.size = Some(p.size);
    }
    let spec = spec_of(kind, &all);
    let seed = land.seed.or(plan.as_ref().map(|p| p.seed)).unwrap_or(1.0);
    let lay = LayOptions {
        plan: plan.or_else(|| lay.plan.clone()),
        ..lay.clone()
    };
    generate_from_spec(content, t, &spec, seed, name, step, Some(field), Some(&lay))
}

/// A world of place `kind` with `options` from `seed` as a new game makes it: its land, then its town laid on it from
/// the same seed; or laid again on `land`, a land the player shaped.
#[allow(clippy::too_many_arguments)]
pub fn generate_world(
    content: &Content,
    t: &Templates,
    kind: &str,
    seed: f64,
    name: Option<&str>,
    step: &mut dyn FnMut(WorldStep),
    options: &PartialWorldOptions,
    land: Option<&Land>,
) -> Result<NeighbourhoodDraft, String> {
    if let Some(l) = land {
        return generate_from_spec(
            content,
            t,
            &spec_for(kind, options),
            seed,
            name,
            step,
            Some(l),
            None,
        );
    }
    let bare = land_draft(content, kind, options, seed);
    let lay = LayOptions {
        water_kept: true,
        ..Default::default()
    };
    lay_on(
        content,
        t,
        &bare,
        &PartialWorldOptions::default(),
        &lay,
        name,
        step,
    )
}
