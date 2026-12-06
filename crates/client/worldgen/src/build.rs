//! Step 3's Build (the `build` job): a port of web/src/game/build.ts. The town made from step 2's layout, its streets
//! and the uses the player painted, on the land: an untouched layout with the proposal's own seed is the generator's
//! town as it is; else the town is built again where the layout changed (see the TS's note for every rule).
//!
//! The TS's lot placers share one `Ground` with the dense pass; here the ground lives in the pass's placer and is lent
//! to each other placer while it lays (`lend`).
#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use client_base::content_index::Content;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{
    BuildingUse, CarPark, ParkingBay, RoadKind, RoadPlan, TownArea, TownAreaKind, TownSize,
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

/// A town laid out (`townJobs.ts` `LaidTown`): its draft, the menus' preview of it, the houses made for its lots, and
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

/// One 32-bit seed from a seed and words (numbers written as the TS writes them).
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

// ---- areas ------------------------------------------------------------------------------------------

fn bounds(pts: &[Pt]) -> Rect {
    let lo = |k: usize| pts.iter().fold(f64::INFINITY, |a, p| a.min(p[k]));
    let hi = |k: usize| pts.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[k]));
    rect(lo(0), lo(1), hi(0) - lo(0), hi(1) - lo(1))
}

/// `draft`'s areas as Build makes them (see the TS's `areasFor`): the draft and the new villages' indices.
pub fn areas_for(
    draft: &NeighbourhoodDraft,
    content: &Content,
    seed: f64,
    dirty: Option<&[u8]>,
    fresh: Option<&BTreeSet<usize>>,
) -> (NeighbourhoodDraft, Vec<usize>) {
    let Some(open) = draft.open.as_ref().filter(|o| !o.areas.is_empty()) else {
        return (draft.clone(), Vec::new());
    };
    let mut areas: Vec<TownArea> = open.areas.clone();
    let mut roads = draft.roads.clone();
    let mut grow: Vec<Vec<Rect>> = vec![Vec::new(); areas.len()];
    let nearest_area = |areas: &[TownArea], pts: &[Pt]| {
        let (mut best, mut far) = (0usize, f64::INFINITY);
        for (k, a) in areas.iter().enumerate() {
            for &p in pts {
                let d = off_rect(&area_rect(a), p);
                if d < far {
                    best = k;
                    far = d;
                }
            }
        }
        (best, far)
    };
    // Streets and lanes of no area: the nearest within reach takes them in.
    let mut pending: Vec<usize> = Vec::new();
    for i in 0..roads.len() {
        let r = &roads[i];
        if r.area.is_some() || r.kind == Some(RoadKind::Country) || r.bridge.is_some() {
            continue;
        }
        let (area, far) = nearest_area(&areas, &r.points);
        if r.kind != Some(RoadKind::Trail) && far > NEAR_AREA {
            pending.push(i);
            continue;
        }
        let trail = r.kind == Some(RoadKind::Trail);
        let b = bounds(&r.points);
        roads[i].area = Some(area as f64);
        if !trail {
            grow[area].push(b);
        }
    }
    // A painted cluster out of every area's reach, along streets of no area: a village of its own.
    let mut villages: Vec<usize> = Vec::new();
    let layer = uses_of_draft(draft);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let codes = unpack_uses(&layer);
    if !pending.is_empty() {
        let mut far = vec![0u8; codes.len()];
        for k in 0..codes.len() {
            if codes[k] == 0 {
                continue;
            }
            let c: Pt = [
                ((k % cols) as f64 + 0.5) * USE_CELL,
                ((k / cols) as f64 + 0.5) * USE_CELL,
            ];
            if areas.iter().all(|a| off_rect(&area_rect(a), c) > NEAR_AREA) {
                far[k] = 1;
            }
        }
        let mut seen = vec![0u8; codes.len()];
        let spec = spec_for(draft);
        for k0 in 0..far.len() {
            if far[k0] == 0 || seen[k0] != 0 {
                continue;
            }
            let mut cells = Vec::new();
            let mut stack = vec![k0];
            seen[k0] = 1;
            while let Some(k) = stack.pop() {
                cells.push(k);
                let (i, j) = ((k % cols) as i64, (k / cols) as i64);
                for dj in -1..=1 {
                    for di in -1..=1 {
                        let (a, b) = (i + di, j + dj);
                        if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                            continue;
                        }
                        let n = b as usize * cols + a as usize;
                        if far[n] != 0 && seen[n] == 0 {
                            seen[n] = 1;
                            stack.push(n);
                        }
                    }
                }
            }
            if cells.len() < VILLAGE_CELLS
                || dirty.is_some_and(|d| !cells.iter().any(|&k| d[k] != 0))
            {
                continue;
            }
            // (Its streets: those of no area running by it, its frontage.)
            let mut near = vec![0u8; codes.len()];
            for &k in &cells {
                near[k] = 1;
            }
            let by = grown(&near, cols, rows, (24.0 / USE_CELL).ceil() as usize);
            let own: Vec<usize> = pending
                .iter()
                .copied()
                .filter(|&i| {
                    roads[i].points.iter().any(|&[x, z]| {
                        let (ci, cj) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
                        ci >= 0.0
                            && cj >= 0.0
                            && ci < cols as f64
                            && cj < rows as f64
                            && by[(cj * cols as f64 + ci) as usize] == 1
                    })
                })
                .collect();
            if own.is_empty() {
                continue;
            }
            let mut pts: Vec<Pt> = cells
                .iter()
                .flat_map(|&k| {
                    let (i, j) = ((k % cols) as f64, (k / cols) as f64);
                    [
                        [i * USE_CELL, j * USE_CELL],
                        [(i + 1.0) * USE_CELL, (j + 1.0) * USE_CELL],
                    ]
                })
                .collect();
            for &i in &own {
                pts.extend(&roads[i].points);
            }
            let b = bounds(&pts);
            let bx = rect(
                b.x.floor(),
                b.z.floor(),
                (b.x + b.w).ceil() - b.x.floor(),
                (b.z + b.d).ceil() - b.z.floor(),
            );
            if areas
                .iter()
                .any(|a| dist(middle(&area_rect(a)), middle(&bx)) < AREA_APART)
            {
                continue;
            }
            let names: Vec<String> = areas.iter().map(|a| a.name.clone()).collect();
            let mut rand = stream(mix(seed, &["village", &num(villages.len() as f64)]));
            let name = hamlet_of(content, &spec, &mut rand, areas.len() - 1, &names).name;
            areas.push(TownArea {
                name,
                kind: TownAreaKind::Hamlet,
                x: bx.x,
                z: bx.z,
                w: bx.w,
                d: bx.d,
            });
            let at = areas.len() - 1;
            grow.push(Vec::new());
            villages.push(at);
            for &i in &own {
                roads[i].area = Some(at as f64);
            }
            pending.retain(|i| !own.contains(i));
        }
    }
    // The rest of the roads of no area: the nearest area's, its box as it was.
    for &i in &pending {
        let (a, _) = nearest_area(&areas, &roads[i].points);
        roads[i].area = Some(a as f64);
    }
    // The stretches to be built grow their areas' boxes.
    let mut placed_open = open.clone();
    placed_open.areas = areas.clone();
    let placed_draft = NeighbourhoodDraft {
        roads: roads.clone(),
        open: Some(placed_open),
        ..draft.clone()
    };
    for st in stretches_of(&placed_draft, dirty, fresh) {
        if dirty.is_some() && !st.dirty {
            continue;
        }
        let r = &roads[st.road];
        let a = match r.area {
            Some(a) => a as usize,
            None => {
                let (area, far) = nearest_area(&areas, &[st.mid]);
                if far > NEAR_AREA {
                    continue;
                }
                area
            }
        };
        let ls = lengths(&r.points);
        let back = r.width / 2.0 + 18.0;
        let mut pts = Vec::new();
        for s in [st.s0, st.s1] {
            let pa = point_at(&r.points, s, &ls);
            let [lx, lz] = left_of(pa.t);
            let nn = [lx * st.side as f64, lz * st.side as f64];
            pts.push(pa.p);
            pts.push([pa.p[0] + nn[0] * back, pa.p[1] + nn[1] * back]);
        }
        grow[a].push(bounds(&pts));
    }
    for k in 0..grow.len() {
        if grow[k].is_empty() {
            continue;
        }
        let a = &areas[k];
        let mut pts: Vec<Pt> = vec![[a.x, a.z], [a.x + a.w, a.z + a.d]];
        for r in &grow[k] {
            pts.push([r.x, r.z]);
            pts.push([r.x + r.w, r.z + r.d]);
        }
        let b = bounds(&pts);
        let x = b.x.floor().max(0.0);
        let z = b.z.floor().max(0.0);
        let bx = rect(
            x,
            z,
            draft.width.min((b.x + b.w).ceil()) - x,
            draft.depth.min((b.z + b.d).ceil()) - z,
        );
        if areas
            .iter()
            .enumerate()
            .any(|(j, o)| j != k && dist(middle(&area_rect(o)), middle(&bx)) < AREA_APART)
        {
            continue;
        }
        areas[k] = TownArea {
            x: bx.x,
            z: bx.z,
            w: bx.w,
            d: bx.d,
            ..areas[k].clone()
        };
    }
    let mut out = placed_draft;
    out.open.as_mut().unwrap().areas = areas;
    (out, villages)
}

// ---- what of the proposal's town stays ---------------------------------------------------------------

/// The edge of the nearest road but a footpath to `p`, on `index`'s roads; Infinity if none within 60 m.
fn to_way(index: &RoadIndex, roads: &[RoadPlan], p: Pt) -> f64 {
    let mut best = f64::INFINITY;
    for (r, hit) in index.around(p[0], p[1], 60.0) {
        if roads[r].kind != Some(RoadKind::Trail) {
            best = best.min(hit.dist - roads[r].width / 2.0);
        }
    }
    best
}

/// The footpath outdoor lot `s` is at the end of (its end within 6 m of it).
fn own_trail(roads: &[RoadPlan], t: &Templates, s: &PlotSlot) -> Option<usize> {
    let r = plot_rect(t, s);
    roads.iter().position(|road| {
        road.kind == Some(RoadKind::Trail)
            && off_rect(&r, road.points[road.points.len() - 1]) <= 6.0
    })
}

/// What of the proposal's town is cleared for the layout `plan` (see the TS's `clearedFor`): lots, and the footpaths
/// that led to the outdoor spots cleared (by their index in `plan`).
fn cleared_for(
    town: &NeighbourhoodDraft,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    dirty: &[u8],
    zoned: Option<&[u8]>,
    area_map: &[i64],
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let layer = uses_of_draft(plan);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let mut lots = BTreeSet::new();
    let mut trails = BTreeSet::new();
    let ids: BTreeSet<String> = plan.roads.iter().map(road_id).collect();
    let same = town.roads.len() == plan.roads.len()
        && town.roads.iter().all(|r| ids.contains(&road_id(r)));
    // (The roads but the footpaths.)
    let ways: Vec<RoadPlan> = plan
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let ground = Ground::new(
        plan.width as usize,
        plan.depth as usize,
        &ways,
        &plan.greens,
    );
    let (was, now) = (RoadIndex::new(&town.roads), RoadIndex::new(&plan.roads));
    let over = |cells: &[usize], mask: &[u8]| cells.iter().any(|&c| mask[c] == 1);
    for s in &town.slots {
        let r = plot_rect(t, s);
        let farm = s.lot == Some(LotSize::Farm);
        let mask = match zoned {
            Some(z) if farm => z,
            _ => dirty,
        };
        let mut gone = area_map[s.area.unwrap_or(0.0) as usize] < 0
            || over(&rect_cells(&r, cols, rows), mask)
            || !ground.free(&r, 0.0, true);
        if !gone && s.kind == SlotKind::Outdoor {
            gone = own_trail(&town.roads, t, s)
                .is_none_or(|k| !ids.contains(&road_id(&town.roads[k])));
        } else if !gone && !same {
            let f = front_of(t, s);
            gone = to_way(&now, &plan.roads, f) > to_way(&was, &town.roads, f) + 0.5;
        }
        if !gone {
            continue;
        }
        lots.insert(s.index as usize);
        if s.kind == SlotKind::Outdoor
            && let Some(k) = own_trail(&plan.roads, t, s)
        {
            trails.insert(k);
        }
    }
    (lots, trails)
}

// ---- the fill ---------------------------------------------------------------------------------------

/// A public lot of `template` as `wanted_lots` makes one, in area `area`; none for a named place's layout.
fn public_lot(t: &Templates, template: &str, area: usize) -> Option<Unplaced> {
    let p = t.parks.iter().find(|q| q.id == template)?;
    if p.kind == Some(PublicKind::Place) {
        return None;
    }
    Some(Unplaced {
        kind: if p.kind == Some(PublicKind::Shop) {
            SlotKind::Shop
        } else {
            SlotKind::Park
        },
        area: Some(area as f64),
        template: p.id.clone(),
        name: p.name.clone(),
        lot: Some(LotSize::Medium),
        w: Some(t.plot.width),
        d: Some(t.plot.depth),
        garden: None,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    })
}

/// The uses grid a fill reads.
struct Grid<'g> {
    codes: &'g [u8],
    cols: usize,
    rows: usize,
}

/// Puts each of `wanted` along `frontage` as `LotPlacer.place` puts a lot, but only where the cells under it are
/// painted `kind`. How many went down.
#[allow(clippy::too_many_arguments)]
fn place_painted(
    placer: &mut LotPlacer,
    rand: &mut dyn FnMut() -> f64,
    t: &Templates,
    roads: &[RoadPlan],
    wanted: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
    kind: UseKind,
) -> usize {
    let mut n = 0;
    for u in wanted {
        let Dims { width, depth } = slot_dims(t, u);
        for f in frontage {
            let Some(at) = lot_at(
                &placer.ground,
                &roads[f.road as usize],
                f,
                width,
                depth,
                true,
            ) else {
                continue;
            };
            if !placer.drives_out(u, at) {
                continue;
            }
            if !painted(
                g.codes,
                &rect_cells(
                    &plot_rect(t, &placed(u, 0.0, at.x, at.z, at.facing)),
                    g.cols,
                    g.rows,
                ),
                kind,
            ) {
                continue;
            }
            placer.put(u, at, Some(f), None, rand);
            n += 1;
            break;
        }
    }
    n
}

/// Puts each of `wanted` (named places' lots) along `frontage` as `macro.ts` `putPlace` puts one, only where painted
/// `kind`; `fit`: moved up to `FIT_REACH` m along its road to where most of the cells under it are. How many went down.
#[allow(clippy::too_many_arguments)]
fn place_named(
    placer: &mut LotPlacer,
    rand: &mut dyn FnMut() -> f64,
    t: &Templates,
    roads: &[RoadPlan],
    wanted: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
    kind: UseKind,
    fit: bool,
) -> usize {
    let mut n = 0;
    for u in wanted {
        let Dims { width, depth } = slot_dims(t, u);
        let tried = |placer: &LotPlacer, k: usize| {
            let f = &frontage[k];
            let road = &roads[f.road as usize];
            let at = lot_at(&placer.ground, road, f, width, depth, false)?;
            if !place_reaches(t, road, u, at.x, at.z, at.facing) {
                return None;
            }
            let r = plot_rect(t, &placed(u, 0.0, at.x, at.z, at.facing));
            let cells = rect_cells(&r, g.cols, g.rows);
            if !painted(g.codes, &cells, kind) {
                return None;
            }
            let share = cells.iter().filter(|&&c| g.codes[c] == code(kind)).count() as f64
                / cells.len() as f64;
            Some((k, at, share))
        };
        let mut pick = None;
        for k in 0..frontage.len() {
            pick = tried(placer, k);
            if pick.is_some() {
                break;
            }
        }
        let Some(mut pk) = pick else { continue };
        if fit && pk.2 < 1.0 {
            let (road, side, s) = (frontage[pk.0].road, frontage[pk.0].side, frontage[pk.0].s);
            for k in 0..frontage.len() {
                let f = &frontage[k];
                if f.road != road || f.side != side || (f.s - s).abs() > FIT_REACH || k == pk.0 {
                    continue;
                }
                if let Some(other) = tried(placer, k)
                    && other.2 > pk.2
                {
                    pk = other;
                }
            }
        }
        placer.put(u, pk.1, Some(&frontage[pk.0]), None, rand);
        n += 1;
    }
    n
}

/// A row of terraced houses `units` along the first of `frontage` where the whole row fits as one lot on land painted
/// terraces and flats. The lots placed.
fn row_along(
    placer: &mut LotPlacer,
    t: &Templates,
    roads: &[RoadPlan],
    units: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
) -> Vec<usize> {
    let total = units.iter().fold(0.0, |n, u| n + slot_dims(t, u).width);
    let depth = units
        .iter()
        .fold(f64::NEG_INFINITY, |m, u| m.max(slot_dims(t, u).depth));
    for f in frontage {
        let Some(at) = lot_at(
            &placer.ground,
            &roads[f.road as usize],
            f,
            total,
            depth,
            true,
        ) else {
            continue;
        };
        let row = Unplaced {
            lot: Some(LotSize::Terrace),
            w: Some(total),
            d: Some(depth),
            ..units[0].clone()
        };
        if !painted(
            g.codes,
            &rect_cells(
                &plot_rect(t, &placed(&row, 0.0, at.x, at.z, at.facing)),
                g.cols,
                g.rows,
            ),
            UseKind::Rows,
        ) {
            continue;
        }
        let laid = placer.place_row(units, std::slice::from_ref(f), units[0].area);
        if !laid.is_empty() {
            return laid;
        }
    }
    Vec::new()
}

/// The smallest home's lot (m along its road, m deep).
const SMALLEST: [f64; 2] = [12.0, 16.0];

/// Whether any of `frontage` has room for the smallest home's lot on land painted homes.
fn room_along(placer: &LotPlacer, roads: &[RoadPlan], frontage: &[Frontage], g: &Grid) -> bool {
    let [w, d] = SMALLEST;
    frontage.iter().any(|f| {
        lot_at(&placer.ground, &roads[f.road as usize], f, w, d, true).is_some_and(|at| {
            let r = if (at.facing as u8) % 2 == 1 {
                rect(at.x, at.z, d, w)
            } else {
                rect(at.x, at.z, w, d)
            };
            painted(g.codes, &rect_cells(&r, g.cols, g.rows), UseKind::Homes)
        })
    })
}

/// The middle of cell `k` of a grid `cols` wide (m).
fn cell_mid(k: usize, cols: usize) -> Pt {
    [
        ((k % cols) as f64 + 0.5) * USE_CELL,
        ((k / cols) as f64 + 0.5) * USE_CELL,
    ]
}

/// Where outdoor place `place` goes on a patch of green, as `macro.ts` `siteFor` scores a site (see the TS's `siteIn`).
#[allow(clippy::too_many_arguments)]
fn site_in(
    place: &PublicTemplate,
    cells: &[usize],
    home: Pt,
    land: &Cells,
    water: &[u8],
    ground: &Ground,
    t: &Templates,
    g: &Grid,
    w: f64,
    d: f64,
    reach: Option<&[f32]>,
) -> Option<(f64, f64, Facing)> {
    let frame = place.lot.unwrap_or(t.plot);
    let wet = |x: f64, z: f64| {
        x >= 0.0 && z >= 0.0 && x < w && z < d && water[(z.floor() * w + x.floor()) as usize] == 1
    };
    let mut best: Option<((f64, f64, Facing), f64)> = None;
    use crate::town_types::PublicSite;
    for &k in cells {
        let c = cell_mid(k, g.cols);
        let mut n: Pt = [c[0] - home[0], c[1] - home[1]];
        let score;
        match place.site {
            Some(PublicSite::Water) => {
                let (mut sx, mut sz, mut hits) = (0.0, 0.0, 0);
                for a in 0..16 {
                    let ang = (a as f64 / 16.0) * std::f64::consts::PI * 2.0;
                    let (dx, dz) = (pmath::cos(ang), pmath::sin(ang));
                    if wet(c[0] + dx * 16.0, c[1] + dz * 16.0) {
                        sx += dx;
                        sz += dz;
                        hits += 1;
                    }
                }
                if hits == 0 || hits > 9 {
                    continue;
                }
                n = [sx, sz];
                score = -(hits as f64);
            }
            Some(PublicSite::Hill) => {
                score = -land.at(c[0], c[1]) + land.slope(land.cell(c[0], c[1])) * 60.0
            }
            Some(PublicSite::Woods) => {
                let mut trees = 0.0;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        trees += land.woods
                            [land.cell(c[0] + dx as f64 * 16.0, c[1] + dz as f64 * 16.0)]
                            as f64;
                    }
                }
                if trees < 5.0 {
                    continue;
                }
                score = -trees + land.slope(land.cell(c[0], c[1])) * 60.0;
            }
            _ => {
                score = land.woods[land.cell(c[0], c[1])] as f64 * 4.0
                    + land.slope(land.cell(c[0], c[1])) * 60.0
            }
        }
        // (Only a site that would score better is tested.)
        if best.as_ref().is_some_and(|b| score >= b.1) {
            continue;
        }
        let facing = if n[1].abs() >= n[0].abs() {
            if n[1] > 0.0 {
                Facing::North
            } else {
                Facing::South
            }
        } else if n[0] > 0.0 {
            Facing::West
        } else {
            Facing::East
        };
        let (fw, fd) = if (facing as u8) % 2 == 1 {
            (frame.depth, frame.width)
        } else {
            (frame.width, frame.depth)
        };
        let r = rect(
            js::round(c[0] - fw / 2.0),
            js::round(c[1] - fd / 2.0),
            fw,
            fd,
        );
        if !ground.free(
            &rect(r.x - 3.0, r.z - 3.0, r.w + 6.0, r.d + 6.0),
            8.0,
            false,
        ) {
            continue;
        }
        let shore = [0.0, 0.5, 1.0].iter().any(|&u| {
            [0.0, 0.5, 1.0]
                .iter()
                .any(|&q| wet(r.x - 2.0 + (r.w + 4.0) * u, r.z - 2.0 + (r.d + 4.0) * q))
        });
        if land.wet(c[0], c[1], 0.0) || shore {
            continue;
        }
        let under = rect_cells(&r, g.cols, g.rows);
        if !painted(g.codes, &under, UseKind::Green)
            || reach.is_some_and(|re| under.iter().any(|&q| re[q] as f64 <= SPOT_NEAR))
        {
            continue;
        }
        best = Some(((r.x, r.z, facing), score));
    }
    best.map(|b| b.0)
}

/// The patches of green in `codes` but the cells of `taken`, in the grid's order.
fn green_patches(codes: &[u8], cols: usize, rows: usize, taken: &[usize]) -> Vec<Vec<usize>> {
    let mut seen = vec![0u8; codes.len()];
    for &k in taken {
        seen[k] = 1;
    }
    let green = code(UseKind::Green);
    let mut out = Vec::new();
    for k0 in 0..codes.len() {
        if seen[k0] != 0 || codes[k0] != green {
            continue;
        }
        let mut cells = Vec::new();
        let mut stack = vec![k0];
        seen[k0] = 1;
        while let Some(k) = stack.pop() {
            cells.push(k);
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let n = b as usize * cols + a as usize;
                if seen[n] != 0 || codes[n] != green {
                    continue;
                }
                seen[n] = 1;
                stack.push(n);
            }
        }
        out.push(cells);
    }
    out
}

/// The ground lent between the dense pass's placer (which keeps it) and another placer, either way.
fn lend(pass: &mut DensePass, p: &mut LotPlacer) {
    std::mem::swap(&mut pass.lots.ground, &mut p.ground);
}

/// A placer for Build's fill (its ground lent from the pass when it lays).
fn placer_on<'a>(content: &'a Content, t: &'a Templates, roads: &'a [RoadPlan]) -> LotPlacer<'a> {
    LotPlacer::new(
        content,
        t,
        Ground::new(0, 0, &[], &[]),
        roads,
        [0.0, 0.0],
        true,
    )
}

/// The town `plan` (step 2's layout) builds, before its land is settled (see the TS's `layOutUses`). `base`: the
/// proposal it was laid out from (None: everything zoned is built from the uses).
pub fn lay_out_uses(
    base: Option<&Proposal>,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    seed: f64,
) -> NeighbourhoodDraft {
    let Some(open) = plan.open.as_ref().filter(|o| !o.areas.is_empty()) else {
        return plan.clone();
    };
    let (w, d) = (plan.width, plan.depth);
    let layer = uses_of_draft(plan);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let painted0 = unpack_uses(&layer);
    // (Land zoned too far from a road builds nothing, but a green that becomes an outdoor spot.)
    let mut codes = painted0.clone();
    let far = hatched(plan);
    for k in 0..codes.len() {
        if far[k] != 0 {
            codes[k] = 0;
        }
    }
    let full = base.is_none() || seed != PROPOSAL_SEED;
    let town = base.map(|b| without_uses(b.built_plan.as_ref().unwrap_or(&b.built)));

    // ---- what is built again ----
    let mut dirty = vec![0u8; codes.len()];
    let mut zoned: Option<Vec<u8>> = None;
    if full {
        dirty.fill(1);
        zoned = Some(painted0.iter().map(|&c| (c != 0) as u8).collect());
    } else {
        let was = unpack_uses(&uses_of_draft(&base.unwrap().plan));
        for k in 0..codes.len() {
            if painted0[k] != was[k] {
                dirty[k] = 1;
            }
        }
        dirty = grown(&dirty, cols, rows, DIRTY_GROW);
    }

    // ---- what of the proposal's town stays ----
    let mut draft_open = open.clone();
    draft_open.places = Some(Vec::new());
    draft_open.parking = Vec::new();
    draft_open.car_parks = Some(Vec::new());
    draft_open.pads = Default::default();
    let mut draft = NeighbourhoodDraft {
        slots: Vec::new(),
        households: Vec::new(),
        open: Some(draft_open),
        diagnostics: Some(Diagnostics {
            dropped: Vec::new(),
            roads: plan.diagnostics.as_ref().and_then(|g| g.roads.clone()),
            villages: None,
            pieces: None,
            slopes: None,
            motorway: None,
        }),
        ..plan.clone()
    };
    let mut touched: BTreeSet<i64> = BTreeSet::new();
    let mut cleared: Vec<PlotSlot> = Vec::new();
    if let Some(town) = town.as_ref().filter(|t| t.open.is_some()) {
        let tops = town.open.as_ref().unwrap();
        let area_map: Vec<i64> = tops
            .areas
            .iter()
            .map(|a| {
                open.areas
                    .iter()
                    .position(|b| b.name == a.name)
                    .map_or(-1, |i| i as i64)
            })
            .collect();
        let (gone_lots, gone_trails) =
            cleared_for(town, plan, t, &dirty, zoned.as_deref(), &area_map);
        let amap = |a: f64| area_map[a as usize];
        for &i in &gone_lots {
            touched.insert(amap(town.slots[i].area.unwrap_or(0.0)));
        }
        cleared.extend(gone_lots.iter().map(|&i| PlotSlot {
            area: Some(amap(town.slots[i].area.unwrap_or(0.0)) as f64),
            ..town.slots[i].clone()
        }));
        // (The land what was cleared stood on is built again too.)
        if !full {
            for &i in &gone_lots {
                for k in rect_cells(&plot_rect(t, &town.slots[i]), cols, rows) {
                    dirty[k] = 1;
                }
            }
        }
        let left = remove_lots(town, &gone_lots);
        let lo = left.open.as_ref().unwrap();
        // (Its car parks whose area stays and whose bays are all clear of the layout's roads, each whole.)
        let ground = Ground::new(w as usize, d as usize, &plan.roads, &plan.greens);
        let drop: Vec<usize> = (0..lo.parking.len())
            .filter(|&i| {
                amap(lo.parking[i].area) < 0
                    || !ground.free(
                        &bay_rect(lo.parking[i].x, lo.parking[i].z, lo.parking[i].yaw),
                        0.0,
                        false,
                    )
            })
            .collect();
        let (kept_bays, kept_parks) = without_bays(&lo.parking, lo.car_parks.as_deref(), drop);
        let parking: Vec<ParkingBay> = kept_bays
            .into_iter()
            .map(|p| ParkingBay {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let car_parks: Vec<CarPark> = kept_parks
            .unwrap_or_default()
            .into_iter()
            .map(|p| CarPark {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let roads: Vec<RoadPlan> = plan
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone_trails.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
        draft.roads = roads;
        draft.slots = left
            .slots
            .iter()
            .map(|s| PlotSlot {
                area: Some(amap(s.area.unwrap_or(0.0)) as f64),
                ..s.clone()
            })
            .collect();
        let o = draft.open.as_mut().unwrap();
        o.places = Some(
            lo.places
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|p| client_base::protocol_town::TownPlace {
                    area: amap(p.area) as f64,
                    ..p
                })
                .collect(),
        );
        o.pads = lo.pads.clone();
        o.parking = parking;
        o.car_parks = Some(car_parks);
    }
    touched.remove(&-1);

    // ---- the areas, and the stretches to fill ----
    let base_ids: BTreeSet<String> = town
        .as_ref()
        .map_or(BTreeSet::new(), |t| t.roads.iter().map(road_id).collect());
    let fresh: BTreeSet<usize> = (0..draft.roads.len())
        .filter(|&i| !base_ids.contains(&road_id(&draft.roads[i])))
        .collect();
    let (made_draft, made_villages) = areas_for(&draft, content, seed, Some(&dirty), Some(&fresh));
    draft = made_draft;
    let areas: Vec<TownArea> = draft.open.as_ref().unwrap().areas.clone();
    let area_rects: Vec<Rect> = areas.iter().map(area_rect).collect();
    let nearest_area = |p: Pt| {
        (0..area_rects.len()).fold(0, |k, i| {
            if off_rect(&area_rects[i], p) < off_rect(&area_rects[k], p) {
                i
            } else {
                k
            }
        })
    };
    let mut stretches: Vec<(crate::proposal::Stretch, usize)> =
        stretches_of(&draft, Some(&dirty), Some(&fresh))
            .into_iter()
            .filter(|st| st.dirty)
            .map(|st| {
                let a = draft.roads[st.road]
                    .area
                    .map_or_else(|| nearest_area(st.mid), |a| a as usize);
                (st, a)
            })
            .collect();
    stretches.sort_by(|x, y| {
        x.1.cmp(&y.1).then_with(|| {
            let dx =
                dist(x.0.mid, middle(&area_rects[x.1])) - dist(y.0.mid, middle(&area_rects[y.1]));
            dx.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    for (_, a) in &stretches {
        touched.insert(*a as i64);
    }
    for &i in &fresh {
        if let Some(a) = draft.roads.get(i).and_then(|r| r.area) {
            touched.insert(a as i64);
        }
    }
    for &v in &made_villages {
        touched.insert(v as i64);
    }
    if full {
        for a in 0..areas.len() {
            touched.insert(a as i64);
        }
    }

    // (Each changed area's parking is laid again after.)
    {
        let o = draft.open.as_ref().unwrap();
        let drop: Vec<usize> = (0..o.parking.len())
            .filter(|&i| touched.contains(&(o.parking[i].area as i64)))
            .collect();
        let o2 = open_without_bays(o, drop);
        draft.open = Some(o2);
    }

    // ---- where new things go: the land painted a use, and to be built again ----
    let mask: Vec<u8> = (0..codes.len())
        .map(|k| if dirty[k] != 0 { codes[k] } else { 0 })
        .collect();
    let grid = Grid {
        codes: &mask,
        cols,
        rows,
    };
    let code_at = |x: f64, z: f64| {
        let (ci, cj) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
        if ci >= 0.0 && cj >= 0.0 && ci < cols as f64 && cj < rows as f64 {
            mask[(cj * cols as f64 + ci) as usize]
        } else {
            0
        }
    };
    let roads: Vec<RoadPlan> = draft.roads.clone();
    let behind = |r: usize, p: Pt, n: Pt, kind: UseKind| {
        let half = roads[r].width / 2.0;
        PROBES
            .iter()
            .any(|&b| code_at(p[0] + n[0] * (half + b), p[1] + n[1] * (half + b)) == code(kind))
    };
    let kinds_at = |p: Pt| buildings(code_at(p[0], p[1]));

    // ---- the frontage, area by area ----
    let spec = spec_for(&draft);
    let fronted_roads: Vec<usize> = (0..roads.len()).filter(|&i| fronted(&roads[i])).collect();
    let town_fronts: Vec<usize> = fronted_roads
        .iter()
        .copied()
        .filter(|&r| roads[r].kind != Some(RoadKind::Country))
        .collect();
    let meets: HashMap<usize, Vec<f64>> = meets_of(&roads, town_fronts.iter().copied());
    let off_corners = corners_of(&roads, &town_fronts, CORNER, &meets);
    let lens: HashMap<usize, Vec<f64>> = fronted_roads
        .iter()
        .map(|&r| (r, lengths(&roads[r].points)))
        .collect();
    let corners = |f: &Frontage| {
        let r = f.road as usize;
        if roads[r].kind == Some(RoadKind::Country) {
            straight_around(&roads[r].points, f.s, BEND, BEND_MOST, &lens[&r])
        } else {
            off_corners(f)
        }
    };
    let mut by_area: Vec<Vec<Frontage>> = vec![Vec::new(); areas.len()];
    for f in frontage_of(&roads, Some(&fronted_roads), [0.0, 0.0], &mut || 0.0) {
        let half = roads[f.road as usize].width / 2.0;
        if PROBES
            .iter()
            .any(|&b| code_at(f.p[0] + f.n[0] * (half + b), f.p[1] + f.n[1] * (half + b)) != 0)
        {
            let a = roads[f.road as usize]
                .area
                .map_or_else(|| nearest_area(f.p), |a| a as usize);
            by_area[a].push(f);
        }
    }
    // (The roads with land painted along them, either side.)
    let built_along: BTreeSet<usize> = fronted_roads
        .iter()
        .copied()
        .filter(|&r| {
            let road = &roads[r];
            let ls = lengths(&road.points);
            let mut s = 2.0;
            while s < ls[ls.len() - 1] {
                let pa = point_at(&road.points, s, &ls);
                let nn = left_of(pa.t);
                for side in [1.0, -1.0] {
                    if PROBES.iter().any(|&b| {
                        code_at(
                            pa.p[0] + nn[0] * side * (road.width / 2.0 + b),
                            pa.p[1] + nn[1] * side * (road.width / 2.0 + b),
                        ) != 0
                    }) {
                        return true;
                    }
                }
                s += 4.0;
            }
            false
        })
        .collect();
    for (a, list) in by_area.iter_mut().enumerate() {
        let mut rand = stream(mix(seed, &["frontage", &areas[a].name]));
        let mid = middle(&area_rects[a]);
        for f in list.iter_mut() {
            f.far = dist(f.p, mid) + rand() * 10.0;
        }
        list.sort_by(|x, y| {
            x.far
                .partial_cmp(&y.far)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let heart_of = |a: usize| -> Pt {
        let c = draft
            .open
            .as_ref()
            .unwrap()
            .centre
            .as_ref()
            .and_then(|cs| cs.iter().find(|q| q.area == a as f64 && q.poly.len() >= 3));
        c.map_or_else(|| middle(&area_rects[a]), |c| centroid(&c.poly))
    };
    let wanted = |a: usize| !by_area[a].is_empty() && (full || touched.contains(&(a as i64)));

    // ---- the lots, area by area as the generator lays them ----
    let ground = town_ground(&draft, t, None);
    let mask_ref = &mask;
    let mut pass = DensePass::of_draft(DenseDraft {
        draft: &draft,
        t,
        content,
        ground,
    });
    pass.allow = Some(Box::new(move |r: &Rect, u: BuildingUse| {
        use_of(u)
            .is_some_and(|kind| painted(mask_ref, &poly_cells(&rect_poly(r), cols, rows), kind))
    }));
    let pass_from = pass.count();
    let mut placers: Vec<LotPlacer> = Vec::new();
    let new_slots =
        |placers: &[LotPlacer], current: &[&LotPlacer], pass: &DensePass| -> Vec<PlotSlot> {
            let mut out: Vec<PlotSlot> = placers
                .iter()
                .flat_map(|p| p.slots.iter().cloned())
                .collect();
            for p in current {
                out.extend(p.slots.iter().cloned());
            }
            out.extend(pass.lots.slots[pass_from..].iter().cloned());
            out
        };
    // A park on each green the roads go round that is painted green, changed and has none.
    let mut green_parks: BTreeSet<usize> = BTreeSet::new();
    for (gi, poly) in draft.greens.iter().enumerate() {
        let cells = poly_cells(poly, cols, rows);
        if !cells.iter().any(|&k| dirty[k] != 0) || !painted(&codes, &cells, UseKind::Green) {
            continue;
        }
        let bx = bounds_of(poly);
        let taken = draft
            .slots
            .iter()
            .chain(new_slots(&placers, &[], &pass).iter())
            .any(|s| {
                let r = plot_rect(t, s);
                r.x < bx.x + bx.w && bx.x < r.x + r.w && r.z < bx.z + bx.d && bx.z < r.z + r.d
            });
        if taken {
            continue;
        }
        let c = centroid(poly);
        let area = nearest_area(c);
        let Some(u) = public_lot(t, GREEN_LOTS[0], area) else {
            continue;
        };
        let mut placer = placer_on(content, t, &roads);
        let mut rand = stream(mix(seed, &["green", &num(gi as f64)]));
        lend(&mut pass, &mut placer);
        let left = placer.place(
            &[u],
            &[],
            std::slice::from_ref(poly),
            c,
            Some(area as f64),
            true,
            &mut rand,
        );
        lend(&mut pass, &mut placer);
        if left.is_empty() {
            green_parks.insert(area);
        }
        placers.push(placer);
    }
    // (The cells painted terraces and flats now, to be built, that the proposal had painted otherwise or not at all.)
    let mut fresh_rows = vec![0.0; areas.len()];
    {
        let was = base.map(|b| unpack_uses(&uses_of_draft(&b.plan)));
        for k in 0..mask.len() {
            if mask[k] == code(UseKind::Rows)
                && was.as_ref().is_none_or(|w| w[k] != code(UseKind::Rows))
            {
                fresh_rows[nearest_area(cell_mid(k, cols))] += 1.0;
            }
        }
    }
    // A farm shop by every farm of an area built again that has none within `FARM_SHOP_REACH` m.
    {
        let mut farm_rand = stream(mix(seed, &["farm shops"]));
        let mut placer = placer_on(content, t, &roads);
        let mid_of = |s: &PlotSlot| middle(&plot_rect(t, s));
        let farm_shop = |s: &PlotSlot| {
            s.kind == SlotKind::Shop
                && place_of_template(&s.template) == Some(PlaceWhat::Zone(ZoneKind::Farm))
        };
        for s in &draft.slots {
            let a = s.area.unwrap_or(0.0) as usize;
            if s.lot != Some(LotSize::Farm) || !(full || touched.contains(&(a as i64))) {
                continue;
            }
            let at = mid_of(s);
            let others = new_slots(&placers, &[&placer], &pass);
            if draft
                .slots
                .iter()
                .chain(others.iter())
                .any(|q| farm_shop(q) && dist(mid_of(q), at) <= FARM_SHOP_REACH)
            {
                continue;
            }
            let road = entry_of(&draft, t, s).road;
            if road < 0 {
                continue;
            }
            let near: Vec<Frontage> =
                frontage_of(&roads, Some(&[road as usize]), at, &mut farm_rand)
                    .into_iter()
                    .filter(|f| f.far < FARM_SHOP_REACH)
                    .collect();
            let Ok(mut u) = place_unit(
                t,
                PlaceWhat::Zone(ZoneKind::Farm),
                draft_area_size(&draft, a as f64),
                &mut farm_rand,
                false,
            ) else {
                continue;
            };
            u.area = Some(a as f64);
            u.name = format!("{} Shop", s.name);
            lend(&mut pass, &mut placer);
            place_named(
                &mut placer,
                &mut farm_rand,
                t,
                &roads,
                &[u],
                &near,
                &grid,
                UseKind::Shops,
                false,
            );
            lend(&mut pass, &mut placer);
        }
        placers.push(placer);
    }
    for a in 0..by_area.len() {
        if !wanted(a) {
            continue;
        }
        let fronts = by_area[a].clone();
        let mut rand = stream(mix(seed, &["lots", &areas[a].name]));
        let mut placer = placer_on(content, t, &roads);
        let lots: Vec<Frontage> = fronts.iter().filter(|f| corners(f)).cloned().collect();
        let along = |kind: UseKind, list: &[Frontage]| -> Vec<Frontage> {
            list.iter()
                .filter(|f| behind(f.road as usize, f.p, f.n, kind))
                .cloned()
                .collect()
        };
        let mut named = placer_on(content, t, &roads);
        let mut named_rand = stream(mix(seed, &["named", &areas[a].name]));
        let heart = heart_of(a);
        let near_heart = |list: Vec<Frontage>| {
            let mut l = list;
            l.sort_by(|x, y| {
                dist(x.p, heart)
                    .partial_cmp(&dist(y.p, heart))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            l
        };
        let place_size = draft_area_size(&draft, a as f64);
        let size = if a == 0 {
            SizeSpec {
                lots: 0.0,
                farms: Some([0.0, 0.0]),
                ..spec.town.clone()
            }
        } else {
            SizeSpec {
                box_: spec.hamlet.box_,
                lots: 0.0,
                scale: spec.hamlet.scale,
                extend: None,
                fill: None,
                places: Some(spec.hamlet.places),
                farms: Some([0.0, 0.0]),
                avenue: None,
                oneway: None,
            }
        };
        let mut has: Vec<String> = Vec::new();
        for s in draft
            .slots
            .iter()
            .chain(new_slots(&placers, &[&placer, &named], &pass).iter())
        {
            if s.area.unwrap_or(0.0) == a as f64
                && s.kind != SlotKind::House
                && !has.contains(&s.template)
            {
                has.push(s.template.clone());
            }
        }
        if green_parks.contains(&a) && !has.iter().any(|h| h == GREEN_LOTS[0]) {
            has.push(GREEN_LOTS[0].into());
        }
        let (shops, greens) = (along(UseKind::Shops, &lots), along(UseKind::Green, &lots));
        let mut all: Vec<Unplaced> = cleared
            .iter()
            .filter(|s| {
                s.area == Some(a as f64) && s.kind != SlotKind::House && s.kind != SlotKind::Outdoor
            })
            .filter_map(|s| public_lot(t, &s.template, a))
            .collect();
        let avoid: Vec<String> = if a == 0 {
            Vec::new()
        } else {
            vec!["market".into()]
        };
        all.extend(wanted_lots(
            content,
            t,
            &spec,
            &size,
            &mut rand,
            a == 0,
            &avoid,
        ));
        lend(&mut pass, &mut placer);
        for u in all {
            if u.kind == SlotKind::House || has.contains(&u.template) {
                continue;
            }
            let kind = if u.kind == SlotKind::Shop || u.template == "market" {
                UseKind::Shops
            } else {
                UseKind::Green
            };
            let one = Unplaced {
                area: Some(a as f64),
                ..u.clone()
            };
            if place_painted(
                &mut placer,
                &mut rand,
                t,
                &roads,
                &[one],
                if kind == UseKind::Shops {
                    &shops
                } else {
                    &greens
                },
                &grid,
                kind,
            ) > 0
            {
                has.push(u.template.clone());
            }
        }
        lend(&mut pass, &mut placer);
        // The civic places it lacks, in the generator's order, on the public frontage.
        let public_front = near_heart(along(UseKind::Public, &fronts));
        if !public_front.is_empty() {
            let mut civic_rand = stream(mix(seed, &["civic", &areas[a].name]));
            let mut with = draft.clone();
            with.slots
                .extend(new_slots(&placers, &[&placer, &named], &pass));
            let mut lacking: Vec<_> = civic_choices(&with, a as f64)
                .into_iter()
                .filter(|c| a == 0 || !civic_too_big(&CIVIC[c.index], TownSize::Hamlet))
                .collect();
            lacking.sort_by_key(|c| c.index);
            let civic: Vec<Unplaced> = lacking
                .iter()
                .filter_map(|c| {
                    place_unit(
                        t,
                        PlaceWhat::Civic(c.index),
                        place_size,
                        &mut civic_rand,
                        false,
                    )
                    .ok()
                })
                .map(|u| Unplaced {
                    area: Some(a as f64),
                    ..u
                })
                .collect();
            lend(&mut pass, &mut named);
            place_named(
                &mut named,
                &mut named_rand,
                t,
                &roads,
                &civic,
                &public_front,
                &grid,
                UseKind::Public,
                true,
            );
            lend(&mut pass, &mut named);
        }
        lend(&mut pass, &mut placer);
        // (Shops painted and no shop lot: one, the area's grocer, baker or café.)
        if !shops.is_empty() && !has.iter().any(|id| SHOP_LOTS.contains(&id.as_str())) {
            let pick = SHOP_LOTS[(rand() * SHOP_LOTS.len() as f64).floor() as usize];
            if let Some(u) = public_lot(t, pick, a) {
                place_painted(
                    &mut placer,
                    &mut rand,
                    t,
                    &roads,
                    &[u],
                    &shops,
                    &grid,
                    UseKind::Shops,
                );
            }
        }
        // (Each green stretch painted along a road with room for one more: a park or a playground.)
        for (st, sa) in &stretches {
            if *sa != a || st.kind != UseKind::Green {
                continue;
            }
            let pick = GREEN_LOTS[(rand() * GREEN_LOTS.len() as f64).floor() as usize];
            if let Some(u) = public_lot(t, pick, a) {
                let on: Vec<Frontage> = greens
                    .iter()
                    .filter(|f| {
                        f.road as usize == st.road
                            && f.side == st.side
                            && f.s >= st.s0
                            && f.s <= st.s1
                    })
                    .cloned()
                    .collect();
                place_painted(
                    &mut placer,
                    &mut rand,
                    t,
                    &roads,
                    &[u],
                    &on,
                    &grid,
                    UseKind::Green,
                );
            }
        }
        // Terraces: rows of terraced houses along the land painted terraces and flats (off the centre).
        let row_fronts: Vec<Frontage> = along(UseKind::Rows, &fronts)
            .into_iter()
            .filter(|f| !in_centre(&draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
            .collect();
        let row_spec = if spec.rows[1] >= 2.0 {
            spec.rows
        } else {
            [2.0, 4.0]
        };
        let standing = draft
            .slots
            .iter()
            .filter(|s| s.lot == Some(LotSize::Terrace) && s.area.unwrap_or(0.0) == a as f64)
            .count() as f64;
        let drawn = if a == 0 {
            spec.terraces[0] + (rand() * (spec.terraces[1] - spec.terraces[0] + 1.0)).floor()
        } else {
            0.0
        };
        let gone = cleared
            .iter()
            .filter(|s| s.lot == Some(LotSize::Terrace) && s.area == Some(a as f64))
            .count() as f64;
        let mut left = 0f64.max(drawn - standing).max(gone)
            + js::round((fresh_rows[a] * USE_CELL * USE_CELL * TERRACE_SHARE) / TERRACE_LOT);
        let mut k = 0;
        while k < 400 && left >= 2.0 && !row_fronts.is_empty() {
            let mut n = row_spec[0] + (rand() * (row_spec[1] - row_spec[0] + 1.0)).floor();
            n = n.min(left - if left - n == 1.0 { 1.0 } else { 0.0 });
            let units = terrace_units(t, n.max(2.0) as usize, a, &mut rand);
            if units.len() < 2 {
                break;
            }
            let mut laid: Vec<usize> = Vec::new();
            let mut m = units.len();
            while m >= 2 && laid.is_empty() {
                laid = row_along(&mut placer, t, &roads, &units[..m], &row_fronts, &grid);
                m -= 1;
            }
            if laid.is_empty() {
                break;
            }
            left -= laid.len() as f64;
            k += 1;
        }
        // Houses: one of the place's lot mix at a time while one fits, on the land painted homes.
        let homes: Vec<Frontage> = along(UseKind::Homes, &lots)
            .into_iter()
            .filter(|f| !in_centre(&draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
            .collect();
        let one = SizeSpec {
            lots: 1.0,
            places: Some([0.0, 0.0]),
            farms: Some([0.0, 0.0]),
            ..spec.town.clone()
        };
        let (mut k, mut missed) = (0, 0);
        while k < 600 && missed < HOUSE_MISSES && !homes.is_empty() {
            if missed > 0 && !room_along(&placer, &roads, &homes, &grid) {
                break;
            }
            let u: Vec<Unplaced> = wanted_lots(content, t, &spec, &one, &mut rand, false, &[])
                .into_iter()
                .map(|w| Unplaced {
                    area: Some(a as f64),
                    ..w
                })
                .collect();
            missed = if place_painted(
                &mut placer,
                &mut rand,
                t,
                &roads,
                &u,
                &homes,
                &grid,
                UseKind::Homes,
            ) > 0
            {
                0
            } else {
                missed + 1
            };
            k += 1;
        }
        lend(&mut pass, &mut placer);
        // The town's shops and work along its roads (`dense.ts`), on the land painted shops and work, before its named places.
        for &r in &fronted_roads {
            let ra = roads[r].area.map_or_else(
                || {
                    let ls = lengths(&roads[r].points);
                    nearest_area(
                        point_at(&roads[r].points, ls[roads[r].points.len() - 1] / 2.0, &ls).p,
                    )
                },
                |x| x as usize,
            );
            if !built_along.contains(&r) || ra != a {
                continue;
            }
            let mut rr = stream(mix(seed, &["shop rows", &road_key(&roads[r])]));
            let only = |p: Pt| {
                if code_at(p[0], p[1]) == code(UseKind::Shops) {
                    kinds_at(p)
                } else {
                    None
                }
            };
            pass.rows_along(
                a,
                r,
                &[1, -1],
                &mut rr,
                None,
                &RowLimits {
                    kinds_at: Some(&only),
                    ..Default::default()
                },
            );
        }
        // Its named shops, cafés, restaurants, offices and workshops (`ZONE`), on the shops frontage nearest its heart.
        let shop_front = near_heart(along(UseKind::Shops, &fronts));
        if !shop_front.is_empty() {
            let mut zone_rand = stream(mix(seed, &["zone", &areas[a].name]));
            let zone_of = |s: &PlotSlot| -> Option<ZoneKind> {
                match (s.kind == SlotKind::Shop)
                    .then(|| place_of_template(&s.template))
                    .flatten()
                {
                    Some(PlaceWhat::Zone(z)) => Some(z),
                    _ => None,
                }
            };
            let standing: Vec<Option<ZoneKind>> = draft
                .slots
                .iter()
                .chain(new_slots(&placers, &[&placer, &named], &pass).iter())
                .filter(|s| s.area.unwrap_or(0.0) == a as f64)
                .map(zone_of)
                .collect();
            let mut of = |k: ZoneKind| -> Vec<Unplaced> {
                let [lo, hi] = if a == 0 {
                    zone(k).lots[place_size as usize]
                } else {
                    zone(k).around
                };
                let drawn = lo + (zone_rand() * (hi - lo + 1.0)).floor();
                let gone = cleared
                    .iter()
                    .filter(|s| s.area == Some(a as f64) && zone_of(s) == Some(k))
                    .count() as f64;
                let n =
                    (drawn - standing.iter().filter(|z| **z == Some(k)).count() as f64).max(gone);
                (0..n.max(0.0) as usize)
                    .filter_map(|_| {
                        place_unit(t, PlaceWhat::Zone(k), place_size, &mut zone_rand, a == 0).ok()
                    })
                    .map(|u| Unplaced {
                        area: Some(a as f64),
                        ..u
                    })
                    .collect()
            };
            let restaurants = of(ZoneKind::Restaurant);
            let shop_units = of(ZoneKind::Shop);
            let cafes = of(ZoneKind::Cafe);
            let offices = of(ZoneKind::Office);
            let workshops = of(ZoneKind::Workshop);
            let mut list = restaurants;
            let mixed: Vec<Unplaced> = shop_units.into_iter().chain(cafes).collect();
            list.extend(shuffled(&mixed, &mut zone_rand));
            list.extend(offices);
            list.extend(workshops);
            lend(&mut pass, &mut named);
            place_named(
                &mut named,
                &mut named_rand,
                t,
                &roads,
                &list,
                &shop_front,
                &grid,
                UseKind::Shops,
                false,
            );
            lend(&mut pass, &mut named);
        }
        placers.push(placer);
        placers.push(named);
    }
    // ---- the town's buildings, as the generator lays them (`dense.ts`) ----
    for &r in &fronted_roads {
        if !built_along.contains(&r) {
            continue;
        }
        let road = &roads[r];
        let a = road.area.map_or_else(
            || {
                let ls = lengths(&road.points);
                nearest_area(point_at(&road.points, ls[road.points.len() - 1] / 2.0, &ls).p)
            },
            |x| x as usize,
        );
        let mut rr = stream(mix(seed, &["rows", &road_key(road)]));
        pass.rows_along(
            a,
            r,
            &[1, -1],
            &mut rr,
            None,
            &RowLimits {
                kinds_at: Some(&kinds_at),
                ..Default::default()
            },
        );
    }
    // The blocks filled in.
    let built_cells: Vec<Vec<usize>> = draft
        .slots
        .iter()
        .chain(new_slots(&placers, &[], &pass).iter())
        .map(|s| rect_cells(&plot_rect(t, s), cols, rows))
        .collect();
    let spots = infill_spots(&mask, cols, rows, &built_cells);
    let area_at = |p: Pt| {
        area_rects
            .iter()
            .position(|q| off_rect(q, p) == 0.0)
            .unwrap_or_else(|| nearest_area(p))
    };
    let mut infill_rand = stream(mix(seed, &["infill"]));
    for p in spots {
        let mut done = false;
        for [dx, dz] in INFILL_NUDGE {
            if !pass
                .fill_points(
                    area_at(p),
                    &[[p[0] + dx, p[1] + dz]],
                    &mut infill_rand,
                    &kinds_at,
                )
                .is_empty()
            {
                done = true;
                break;
            }
        }
        if done {
            continue;
        }
        let kinds = shuffled(&kinds_at(p).unwrap_or_default(), &mut infill_rand);
        'kinds: for k in kinds {
            let only = |q: Pt| kinds_at(q).filter(|l| l.contains(&k)).map(|_| vec![k]);
            for [dx, dz] in INFILL_NUDGE {
                if !pass
                    .fill_points(
                        area_at(p),
                        &[[p[0] + dx, p[1] + dz]],
                        &mut infill_rand,
                        &only,
                    )
                    .is_empty()
                {
                    break 'kinds;
                }
            }
        }
    }
    // Each green with no frontage near a town or village with no outdoor spot on it, then each patch of green the lots
    // left with none on it: an outdoor spot, a trail to it from the area's streets.
    let mut land: Option<Cells> = None;
    let mut water: Option<Vec<u8>> = None;
    let mut trails: Vec<RoadPlan> = Vec::new();
    let mut names: Vec<String> = roads
        .iter()
        .map(|r| r.name.clone().unwrap_or_default())
        .collect();
    let reach = road_reach(&draft);
    let outdoor: Vec<&PublicTemplate> = t
        .parks
        .iter()
        .filter(|p| p.kind == Some(PublicKind::Outdoor))
        .collect();
    let mut spot_ids: Vec<String> = Vec::new();
    for id in spec
        .spots
        .iter()
        .cloned()
        .chain(outdoor.iter().map(|p| p.id.clone()))
    {
        if !spot_ids.contains(&id) && outdoor.iter().any(|p| p.id == id) {
            spot_ids.push(id);
        }
    }
    let green_code = code(UseKind::Green);
    let lot_cells = |placers: &[LotPlacer], pass: &DensePass| -> Vec<usize> {
        draft
            .slots
            .iter()
            .chain(new_slots(placers, &[], pass).iter())
            .flat_map(|s| rect_cells(&plot_rect(t, s), cols, rows))
            .collect()
    };
    struct Patch {
        cells: Vec<usize>,
        centre: Pt,
        area: usize,
        far: bool,
    }
    let mut patches: Vec<Patch> = green_spots(&draft)
        .into_iter()
        .map(|g| Patch {
            cells: g.cells,
            centre: g.centre,
            area: g.area,
            far: true,
        })
        .collect();
    {
        let mut taken = lot_cells(&placers, &pass);
        for g in &draft.greens {
            taken.extend(poly_cells(g, cols, rows));
        }
        for cells in green_patches(&mask, cols, rows, &taken) {
            if cells.len() < SPOT_LEAST || !cells.iter().any(|&k| reach[k] as f64 <= SPOT_NEAR) {
                continue;
            }
            let n = cells.len() as f64;
            let centre = cells.iter().fold([0.0, 0.0], |m, &k| {
                let c = cell_mid(k, cols);
                [m[0] + c[0] / n, m[1] + c[1] / n]
            });
            let area = nearest_area(centre);
            patches.push(Patch {
                cells,
                centre,
                area,
                far: false,
            });
        }
    }
    let mut spots_in = vec![0usize; areas.len()];
    for spot in &patches {
        if !spot.cells.iter().any(|&k| mask[k] == green_code) {
            continue;
        }
        let kept = draft
            .slots
            .iter()
            .chain(new_slots(&placers, &[], &pass).iter())
            .any(|s| {
                s.kind == SlotKind::Outdoor
                    && rect_cells(&plot_rect(t, s), cols, rows)
                        .iter()
                        .any(|k| spot.cells.contains(k))
            });
        if kept {
            continue;
        }
        let mut rand = stream(mix(
            seed,
            &[
                "spot",
                &num(js::round(spot.centre[0])),
                &num(js::round(spot.centre[1])),
            ],
        ));
        if water.is_none() {
            water = Some(unrle(&open.water, (w * d) as usize));
        }
        if land.is_none() {
            land = open.land.as_ref().map(cells8);
        }
        let Some(cells8_) = land.as_ref() else { break };
        let water_ref = water.as_ref().unwrap();
        let home = middle(&area_rects[spot.area]);
        let first = spots_in[spot.area];
        spots_in[spot.area] += 1;
        let mut site: Option<(&PublicTemplate, (f64, f64, Facing))> = None;
        for k in 0..spot_ids.len() {
            let id = &spot_ids[(first + k) % spot_ids.len()];
            let place = *outdoor.iter().find(|p| &p.id == id).unwrap();
            if let Some(at) = site_in(
                place,
                &spot.cells,
                home,
                cells8_,
                water_ref,
                &pass.lots.ground,
                t,
                &grid,
                w,
                d,
                spot.far.then_some(reach.as_slice()),
            ) {
                site = Some((place, at));
                break;
            }
        }
        let Some((place, (x, z, facing))) = site else {
            continue;
        };
        let frame = place.lot.unwrap_or(t.plot);
        let mut placer = placer_on(content, t, &roads);
        let area = &areas[spot.area];
        let u = Unplaced {
            kind: SlotKind::Outdoor,
            area: Some(spot.area as f64),
            template: place.id.clone(),
            name: format!("{} {}", area.name, place.name),
            lot: Some(LotSize::Medium),
            w: Some(frame.width),
            d: Some(frame.depth),
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        };
        lend(&mut pass, &mut placer);
        let i = placer.put(
            &u,
            crate::town::At {
                x,
                z,
                facing,
                anchor: None,
            },
            None,
            None,
            &mut rand,
        );
        lend(&mut pass, &mut placer);
        let slot = placer.slots[i].clone();
        let area_roads: Vec<usize> = (0..roads.len())
            .filter(|&i| {
                roads[i].area == Some(spot.area as f64)
                    && !matches!(
                        roads[i].kind,
                        Some(RoadKind::Trail) | Some(RoadKind::Country)
                    )
            })
            .collect();
        let plan_a = AreaPlan {
            name: area.name.clone(),
            rect: area_rect(area),
            centre: home,
            roads: area_roads.clone(),
            greens: Vec::new(),
            spec: spec.town.clone(),
            ports: Vec::new(),
        };
        let mut others: Vec<PlotSlot> = draft.slots.clone();
        others.extend(new_slots(&placers, &[], &pass));
        others.push(slot.clone());
        let all_roads: Vec<RoadPlan> = roads.iter().chain(&trails).cloned().collect();
        let trail = if area_roads.is_empty() {
            None
        } else {
            trail_to(
                &slot, &plan_a, &all_roads, &others, water_ref, cells8_, t, w, d,
            )
        };
        let Some(trail) = trail else { continue };
        let mut name = format!("{} Trail", slot.name);
        if names.contains(&name) {
            name = format!("{} Path", slot.name);
        }
        let mut k = 2;
        while names.contains(&name) {
            name = format!("{} Trail {k}", slot.name);
            k += 1;
        }
        names.push(name.clone());
        for &[px, pz] in &trail.points {
            pass.lots
                .ground
                .take(&rect(px.floor() - 1.0, pz.floor() - 1.0, 3.0, 3.0), 0.0);
        }
        trails.push(RoadPlan {
            name: Some(name),
            area: Some(spot.area as f64),
            ..trail
        });
        placers.push(placer);
    }
    let first_new = draft.slots.len();
    let added: Vec<PlotSlot> = new_slots(&placers, &[], &pass)
        .into_iter()
        .enumerate()
        .map(|(k, s)| PlotSlot {
            index: (first_new + k) as f64,
            ..s
        })
        .collect();
    drop(pass);
    let mut all_roads = roads.clone();
    all_roads.extend(trails);
    let mut pads = draft.open.as_ref().unwrap().pads.clone();
    for s in &added {
        let Some(l) = open.land.as_ref().filter(|_| s.kind == SlotKind::Outdoor) else {
            continue;
        };
        let r = plot_rect(t, s);
        let h = js::round(height_at(l, r.x + r.w / 2.0, r.z + r.d / 2.0) * 10.0) / 10.0;
        pads.insert(s.index as u32, if h == 0.0 || h.is_nan() { 0.0 } else { h });
    }
    let mut next = draft.clone();
    next.roads = all_roads.clone();
    next.slots.extend(added);
    next.open.as_mut().unwrap().pads = pads;
    // (What stands over the new places, the new flats buildings' names, and every new public lot given its place.)
    next = with_buildings(&next, t, content, first_new, mix(seed, &["names"]));
    // ---- parking in each area changed; a village with too few lots goes with the nearest area ----
    let mut villages: Vec<usize> = made_villages.clone();
    villages.extend(
        touched
            .iter()
            .filter(|&&a| a > 0 && !made_villages.contains(&(a as usize)))
            .map(|&a| a as usize),
    );
    villages.sort();
    let touched_u: BTreeSet<usize> = touched
        .iter()
        .filter(|&&a| a >= 0)
        .map(|&a| a as usize)
        .collect();
    next = fold_small_villages(
        &parked_again(&next, t, content, &touched_u, seed),
        &villages,
        t,
    );
    // ---- the houses numbered along every street ----
    let every: Vec<i64> = (0..next.roads.len() as i64).collect();
    renumber(&next, t, &every)
}

/// Where the blocks are filled in (see the TS's `infillSpots`).
fn infill_spots(codes: &[u8], cols: usize, rows: usize, built: &[Vec<usize>]) -> Vec<Pt> {
    let mut taken = vec![0u8; codes.len()];
    for cells in built {
        for &k in cells {
            taken[k] = 1;
        }
    }
    let mut seen = vec![0u8; codes.len()];
    let mut out = Vec::new();
    let apart = INFILL_APART / USE_CELL;
    for k0 in 0..codes.len() {
        let c = codes[k0];
        if seen[k0] != 0 || taken[k0] != 0 || c == 0 || c == code(UseKind::Green) {
            continue;
        }
        let mut cells = Vec::new();
        let mut stack = vec![k0];
        seen[k0] = 1;
        while let Some(k) = stack.pop() {
            cells.push(k);
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let n = b as usize * cols + a as usize;
                if seen[n] != 0 || taken[n] != 0 || codes[n] != c {
                    continue;
                }
                seen[n] = 1;
                stack.push(n);
            }
        }
        let n = cells.len() as f64;
        let mi = cells.iter().fold(0.0, |s, &k| s + (k % cols) as f64) / n;
        let mj = cells.iter().fold(0.0, |s, &k| s + (k / cols) as f64) / n;
        let d = |k: usize| pmath::hypot((k % cols) as f64 - mi, (k / cols) as f64 - mj);
        cells.sort_by(|&x, &y| {
            let dd = d(x) - d(y);
            if dd != 0.0 && !dd.is_nan() {
                dd.partial_cmp(&0.0).unwrap()
            } else {
                x.cmp(&y)
            }
        });
        let mut picked: Vec<(f64, f64)> = Vec::new();
        for k in cells {
            let (i, j) = ((k % cols) as f64, (k / cols) as f64);
            if picked
                .iter()
                .any(|&(pi, pj)| pmath::hypot(pi - i, pj - j) < apart)
            {
                continue;
            }
            picked.push((i, j));
            out.push([(i + 0.5) * USE_CELL, (j + 0.5) * USE_CELL]);
        }
    }
    out
}

/// `draft` with each of `villages` that has fewer than `VILLAGE_LOTS` lots folded into the nearest other area (see the
/// TS's `foldSmallVillages`).
fn fold_small_villages(
    draft: &NeighbourhoodDraft,
    villages: &[usize],
    t: &Templates,
) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    if villages.is_empty() {
        return draft.clone();
    }
    let small: Vec<usize> = villages
        .iter()
        .copied()
        .filter(|&v| {
            v > 0
                && draft
                    .slots
                    .iter()
                    .filter(|s| s.area.unwrap_or(0.0) == v as f64 && s.kind != SlotKind::Outdoor)
                    .count()
                    < VILLAGE_LOTS
        })
        .collect();
    if small.is_empty() {
        return draft.clone();
    }
    let areas = open.areas.clone();
    let keep: Vec<usize> = (0..areas.len()).filter(|i| !small.contains(i)).collect();
    let mid = |i: usize| middle(&area_rect(&areas[i]));
    let into = |a: usize| {
        if keep.contains(&a) {
            a
        } else {
            keep.iter().copied().fold(keep[0], |k, b| {
                if dist(mid(b), mid(a)) < dist(mid(k), mid(a)) {
                    b
                } else {
                    k
                }
            })
        }
    };
    let mut draft = draft.clone();
    // (Its outdoor spots too far from the area it goes with: gone, and their trails.)
    let spots: BTreeSet<usize> = draft
        .slots
        .iter()
        .filter(|s| {
            let a = s.area.unwrap_or(0.0) as usize;
            s.kind == SlotKind::Outdoor
                && small.contains(&a)
                && off_rect(&area_rect(&areas[into(a)]), middle(&plot_rect(t, s)))
                    > crate::proposal::SPOT_REACH
        })
        .map(|s| s.index as usize)
        .collect();
    if !spots.is_empty() {
        let trails: BTreeSet<usize> = spots
            .iter()
            .filter_map(|&i| own_trail(&draft.roads, t, &draft.slots[i]))
            .collect();
        draft = remove_lots(&draft, &spots);
        draft.roads = draft
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !trails.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
    }
    let to = |a: f64| keep.iter().position(|&k| k == into(a as usize)).unwrap() as f64;
    for r in draft.roads.iter_mut() {
        if let Some(a) = r.area {
            r.area = Some(to(a));
        }
    }
    for s in draft.slots.iter_mut() {
        s.area = Some(to(s.area.unwrap_or(0.0)));
    }
    let o = draft.open.as_mut().unwrap();
    o.areas = keep.iter().map(|&a| areas[a].clone()).collect();
    o.places = Some(
        o.places
            .take()
            .unwrap_or_default()
            .into_iter()
            .map(|p| client_base::protocol_town::TownPlace {
                area: to(p.area),
                ..p
            })
            .collect(),
    );
    for p in o.parking.iter_mut() {
        p.area = to(p.area);
    }
    if let Some(parks) = o.car_parks.as_mut() {
        for p in parks.iter_mut() {
            p.area = to(p.area);
        }
    }
    draft
}

/// `draft` with the parking of each area of `areas` laid again as the generator lays it (see the TS's `parkedAgain`).
fn parked_again(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    areas: &BTreeSet<usize>,
    seed: f64,
) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    if areas.is_empty() {
        return draft.clone();
    }
    // (The car parks of the areas laid again go, the others' kept with their bays numbered again.)
    let drop: Vec<usize> = (0..open.parking.len())
        .filter(|&i| areas.contains(&(open.parking[i].area as usize)))
        .collect();
    let left = open_without_bays(open, drop);
    let mut parking = left.parking.clone();
    let mut car_parks: Vec<CarPark> = left.car_parks.clone().unwrap_or_default();
    let mut ground = town_ground(
        &NeighbourhoodDraft {
            open: Some(left),
            ..draft.clone()
        },
        t,
        None,
    );
    let roads = &draft.roads;
    let foot = |def: &str| {
        content
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(x, z)| [x, z])
    };
    let drives = Drives::new(drive_lines(t, &draft.slots, roads, &foot));
    let all_roads: Vec<usize> = (0..roads.len())
        .filter(|&i| roads[i].kind != Some(RoadKind::Trail))
        .collect();
    let meets: HashMap<usize, Vec<f64>> = meets_of(roads, all_roads.iter().copied());
    let off_all = corners_of(roads, &all_roads, CORNER, &meets);
    let put = |laid: CarParkLaid, parking: &mut Vec<ParkingBay>, car_parks: &mut Vec<CarPark>| {
        let k = car_parks.len() as f64;
        parking.extend(
            laid.bays
                .into_iter()
                .map(|b| ParkingBay { park: Some(k), ..b }),
        );
        car_parks.push(laid.park);
    };
    for &a in areas {
        let Some(area) = open.areas.get(a) else {
            continue;
        };
        let own: Vec<usize> = (0..roads.len())
            .filter(|&i| roads[i].area == Some(a as f64) && fronted(&roads[i]))
            .collect();
        if own.is_empty() {
            continue;
        }
        let mut rand = stream(mix(seed, &["parking", &num(a as f64)]));
        let as_ = |also: Also| ParkAs {
            drives: Some(&drives),
            bend: PARK_BEND,
            area: a as f64,
            also,
            index: None,
        };
        // By the square: on the streets nearest it.
        let square = open
            .centre
            .as_ref()
            .and_then(|cs| cs.iter().find(|c| c.area == a as f64))
            .and_then(|c| c.square.clone())
            .or_else(|| {
                if a == 0 {
                    open.squares.as_ref().and_then(|s| s.first().cloned())
                } else {
                    None
                }
            });
        if let Some(sq) = square.filter(|s| !s.is_empty()) {
            let c = centroid(&sq);
            let by = by_square(
                roads,
                &frontage_of(roads, Some(&all_roads), c, &mut rand),
                c,
            );
            if let Some(laid) = park_along(
                roads,
                &mut ground,
                &by,
                SQUARE_BAYS,
                &off_all,
                &as_(Also {
                    serves: None,
                    square: Some(true),
                }),
            ) {
                put(laid, &mut parking, &mut car_parks);
            }
        }
        // By each big place, on its road beside its lot.
        for s in &draft.slots {
            if s.area.unwrap_or(0.0) != a as f64
                || s.kind != SlotKind::Shop
                || !BIG_PLACES.contains(&s.template.as_str())
            {
                continue;
            }
            let spot = entry_of(draft, t, s);
            if spot.road < 0 {
                continue;
            }
            let r = plot_rect(t, s);
            let front = frontage_of(roads, Some(&[spot.road as usize]), middle(&r), &mut rand);
            let by = beside_place(&front, spot.side, &r);
            if let Some(laid) = park_along(
                roads,
                &mut ground,
                &by,
                PLACE_BAYS,
                &off_all,
                &as_(Also {
                    serves: Some(s.index),
                    square: None,
                }),
            ) {
                put(laid, &mut parking, &mut car_parks);
            }
        }
        // (Pairs of bays by the verge, as the generator lays them, its car parks' bays counted.)
        let homes = draft
            .slots
            .iter()
            .filter(|s| s.kind == SlotKind::House && s.area.unwrap_or(0.0) == a as f64)
            .count() as f64;
        let spaces = parking_for(homes, a == 0)
            - parking.iter().filter(|p| p.area == a as f64).count() as f64;
        let mut fr = stream(mix(seed, &["parking", &num(a as f64)]));
        let front = frontage_of(roads, Some(&own), middle(&area_rect(area)), &mut fr);
        for p in verge_parking(
            roads,
            &mut ground,
            &front,
            spaces.max(0.0) as usize,
            a as f64,
            &off_all,
            Some(&drives),
            PARK_BEND,
            None,
        ) {
            put(p, &mut parking, &mut car_parks);
        }
    }
    let mut out = draft.clone();
    let o = out.open.as_mut().unwrap();
    o.parking = parking;
    o.car_parks = Some(car_parks);
    out
}

// ---- the job ----------------------------------------------------------------------------------------

/// The town step 2's layout `plan` builds (see the TS's `buildFromUses`): its draft (no uses), its preview, the houses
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
