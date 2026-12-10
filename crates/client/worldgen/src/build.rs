//! Step 3's Build (the `build` job). The town made from step 2's layout, its streets
//! and the uses the player painted, on the land: an untouched layout with the proposal's own seed is the generator's
//! town as it is; else the town is built again where the layout changed.
//!
//! The lot placers share one `Ground` with the dense pass: the ground lives in the pass's placer and is lent to each
//! other placer while it lays (`lend`).
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use client_base::content_index::Content;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{
    AreaKind, BuildingUse, CarPark, ParkingBay, RoadKind, RoadPlan, TownArea, TownSize,
};
use client_base::protocol_world::WorldStructure;

use crate::country_cells::Cells;
use crate::dense::{DenseDraft, DensePass, RowLimits, terrace_units};
use crate::edit::buildup::{road_key, with_buildings};
use crate::edit::ground::{
    entry_of, front_of, in_centre, open_without_bays, town_ground, without_bays,
};
use crate::edit::lots::{placed, remove_lots, renumber};
use crate::edit::uses::{road_reach, uses_of_draft};
use crate::edit::{off_rect, rect, spec_for, stream};
use crate::footprints::rect_poly;
use crate::land::{encode_land, height_at};
use crate::land_follow::{open_under_built, settle_land};
use crate::land_masks::unrle;
use crate::macro_::{
    AREA_APART, AreaPlan, BEND, BEND_MOST, BIG_PLACES, CORNER, FARM_SHOP_REACH, PLACE_BAYS,
    SQUARE_BAYS, cells8, corners_of, grown, hamlet_of, meets_of, parking_for, place_reaches,
    trail_to,
};
use crate::parking::{
    Also, CarParkLaid, Drives, PARK_BEND, ParkAs, bay_rect, beside_place, by_square, drive_lines,
    park_along, verge_parking,
};
use crate::place_lots::{PlaceWhat, place_of_template, place_unit};
use crate::places::{CIVIC, ZoneKind, civic_choices, civic_too_big, draft_area_size, zone};
use crate::proposal::{
    Proposal, SPOT_NEAR, fronted, green_spots, hatched, rect_cells, stretches_of,
};
use crate::roads::{
    Pt, RoadIndex, centroid, dist, inside, left_of, lengths, point_at, straight_around,
};
use crate::town::{
    Ground, LotPlacer, frontage_of, generated_houses, lot_at, shuffled, wanted_lots,
};
use crate::town_preview::preview_world;
use crate::town_types::HouseTemplate;
use crate::town_types::{
    Diagnostics, Dims, Facing, Frontage, LotSize, NeighbourhoodDraft, PlotSlot, PublicKind,
    PublicTemplate, Rect, SlotKind, Templates, Unplaced, bounds_of, plot_rect, slot_dims,
};
use crate::uses::{USE_CELL, UseKind, layout_hash, unpack_uses, use_code};
use crate::world::SizeSpec;

mod areas;
mod fill;
mod infill;
mod kept;
mod lay_out;
#[cfg(test)]
mod tests;
pub use areas::areas_for;
use fill::{
    Grid, cell_mid, green_patches, lend, place_named, place_painted, placer_on, public_lot,
    room_along, row_along, site_in,
};
use infill::{fold_small_villages, infill_spots, parked_again};
use kept::{cleared_for, own_trail};
pub use lay_out::lay_out_uses;

/// The build seed of the proposal's own town.
pub const PROPOSAL_SEED: f64 = 0.0;
/// A lot goes where this share of the cells under it at least are painted its use.
pub const SHARE: f64 = 0.6;
const PUBLIC_TAKEN: f64 = 0.1;
const DIRTY_GROW: usize = 5;
const NEAR_AREA: f64 = 30.0;
const VILLAGE_CELLS: usize = 100;
const VILLAGE_LOTS: usize = 4;
const SPOT_LEAST: usize = 9;
const PROBES: [f64; 3] = [4.0, 8.0, 12.0];
const SHOP_LOTS: [&str; 3] = ["grocer", "bakery", "cafe"];
const GREEN_LOTS: [&str; 2] = ["park", "playground"];
const TERRACE_SHARE: f64 = 0.5;
const TERRACE_LOT: f64 = 220.0;
const HOUSE_MISSES: usize = 8;
const INFILL_APART: f64 = 10.0;
const FIT_REACH: f64 = 4.0;
const INFILL_NUDGE: [Pt; 9] = [
    [0.0, 0.0],
    [-2.0, 0.0],
    [2.0, 0.0],
    [0.0, -2.0],
    [0.0, 2.0],
    [-4.0, 0.0],
    [4.0, 0.0],
    [0.0, -4.0],
    [0.0, 4.0],
];

/// A town laid out: its draft, the menus' preview of it, the houses made for its lots, and
/// (a land whose town follows its slopes) its plan (the land as laid) and what in it is over a slope limit.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LaidTown {
    pub draft: NeighbourhoodDraft,
    pub preview: WorldStructure,
    pub houses: Vec<(String, Option<Arc<HouseTemplate>>)>,
    pub plan: Option<NeighbourhoodDraft>,
    pub marks: Option<Vec<String>>,
}

fn code(k: UseKind) -> u8 {
    use_code(k) as u8
}

/// The town's buildings each use is built with (by use code).
fn buildings(code: u8) -> Option<Vec<BuildingUse>> {
    use BuildingUse as B;
    match code {
        1 => Some(vec![B::House]),
        2 => Some(vec![B::Terrace, B::Flats]),
        3 => Some(vec![
            B::Shop,
            B::Cafe,
            B::Restaurant,
            B::Office,
            B::Workshop,
        ]),
        5 => Some(vec![B::Hall]),
        _ => None,
    }
}

/// Which use each kind of the town's buildings goes on.
fn use_of(u: BuildingUse) -> Option<UseKind> {
    use BuildingUse as B;
    Some(match u {
        B::House => UseKind::Homes,
        B::Terrace | B::Flats => UseKind::Rows,
        B::Shop | B::Cafe | B::Restaurant | B::Office | B::Workshop => UseKind::Shops,
        B::Hall | B::Church | B::School => UseKind::Public,
        B::Farm => return None,
    })
}

/// One 32-bit seed from a seed and words (numbers written as JavaScript writes them).
fn mix(seed: f64, words: &[&str]) -> f64 {
    crate::edit::mix(seed, words)
}

fn num(v: f64) -> String {
    js::number_to_string(v)
}

fn middle(a: &Rect) -> Pt {
    [a.x + a.w / 2.0, a.z + a.d / 2.0]
}

fn area_rect(a: &TownArea) -> Rect {
    rect(a.x, a.z, a.w, a.d)
}

/// A road's identity between the proposal and the layout: its line, kind and width.
fn road_id(r: &RoadPlan) -> String {
    js::stringify(&(
        &r.points,
        crate::town_check::road_kind_name(r.kind.unwrap_or(RoadKind::Street)),
        r.width,
    ))
}

/// `draft` without its uses.
fn without_uses(draft: &NeighbourhoodDraft) -> NeighbourhoodDraft {
    let mut out = draft.clone();
    if let Some(o) = out.open.as_mut() {
        o.uses = None;
    }
    out
}

/// The uses grid's cells whose middles a polygon covers (the one under its centroid if none).
fn poly_cells(poly: &[Pt], cols: usize, rows: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let (cf, rf) = (cols as f64, rows as f64);
    let lo = |k: usize| poly.iter().fold(f64::INFINITY, |a, p| a.min(p[k]));
    let hi = |k: usize| poly.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[k]));
    let (i0, i1) = (
        (lo(0) / USE_CELL).floor().max(0.0),
        (hi(0) / USE_CELL).floor().min(cf - 1.0),
    );
    let (j0, j1) = (
        (lo(1) / USE_CELL).floor().max(0.0),
        (hi(1) / USE_CELL).floor().min(rf - 1.0),
    );
    let mut j = j0;
    while j <= j1 {
        let mut i = i0;
        while i <= i1 {
            if inside(poly, (i + 0.5) * USE_CELL, (j + 0.5) * USE_CELL) {
                out.push((j * cf + i) as usize);
            }
            i += 1.0;
        }
        j += 1.0;
    }
    if out.is_empty() {
        let [cx, cz] = centroid(poly);
        let (ci, cj) = ((cx / USE_CELL).floor(), (cz / USE_CELL).floor());
        if ci >= 0.0 && cj >= 0.0 && ci < cf && cj < rf {
            out.push((cj * cf + ci) as usize);
        }
    }
    out
}

/// Whether `cells` (of `codes`) are painted `kind` enough for a lot or a building of it.
fn painted(codes: &[u8], cells: &[usize], kind: UseKind) -> bool {
    if cells.is_empty() {
        return false;
    }
    let (c, green, civic, shops) = (
        code(kind),
        code(UseKind::Green),
        code(UseKind::Public),
        code(UseKind::Shops),
    );
    let (mut n, mut other) = (0.0, 0.0);
    for &k in cells {
        if codes[k] == c {
            n += 1.0;
        } else if codes[k] == green {
            return false;
        } else if codes[k] == civic || codes[k] == shops {
            other += 1.0;
        }
    }
    n >= SHARE * cells.len() as f64 && other <= PUBLIC_TAKEN * cells.len() as f64
}

// ---- the job ----------------------------------------------------------------------------------------

/// The town step 2's layout `plan` builds: its draft (no uses), its preview, the houses
/// its lots use, and (a land whose town follows its slopes) its plan and marks.
pub fn build_from_uses(
    base: Option<&Proposal>,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    seed: f64,
) -> LaidTown {
    let preview = |d: &NeighbourhoodDraft| preview_world(content, t, d, None);
    if let Some(b) = base
        && seed == PROPOSAL_SEED
        && layout_hash(plan) == b.hash
    {
        let draft = without_uses(&b.built);
        let houses = generated_houses(t, draft.slots.iter().map(|s| s.template.as_str()));
        return LaidTown {
            preview: preview(&draft),
            houses,
            plan: b.built_plan.as_ref().map(without_uses),
            marks: b
                .built_plan
                .as_ref()
                .map(|_| b.built_marks.clone().unwrap_or_default()),
            draft,
        };
    }
    let laid = without_uses(&lay_out_uses(base, plan, t, content, seed));
    let settled = settle_land(&laid, preview, None, &content.career_categories, true);
    let mut draft = settled.draft;
    let mut world = settled.world;
    let land_now = draft
        .open
        .as_ref()
        .and_then(|o| o.land.clone().map(|l| (l, o.zones.clone())));
    if let Some((mut opened, was_zones)) = land_now.filter(|_| draft != laid) {
        // The cover opened under what was built since the land was laid, and the woods, meadows and fields made again.
        let (_, zones) = open_under_built(&mut opened, &world, &was_zones);
        if let Some(meta) = world.meta.as_mut() {
            meta.zones = Some(zones.clone());
            meta.land = Some(encode_land(&opened, None));
        }
        let o = draft.open.as_mut().unwrap();
        o.land = Some(opened);
        o.zones = zones;
    }
    let as_laid = laid.open.as_ref().and_then(|o| o.land.as_ref());
    let own = match (draft.open.as_ref(), as_laid) {
        (Some(o), Some(l)) if l.seeded == "follow" && o.land.as_ref() != Some(l) => {
            let mut p = draft.clone();
            p.open.as_mut().unwrap().land = Some(l.clone());
            Some(p)
        }
        _ => None,
    };
    let houses = generated_houses(t, draft.slots.iter().map(|s| s.template.as_str()));
    LaidTown {
        marks: own.as_ref().map(|_| settled.marks.clone()),
        plan: own,
        preview: world,
        houses,
        draft,
    }
}
